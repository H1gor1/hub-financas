//! Recalcula posições e lucros de um ativo a partir dos lançamentos.
//!
//! Lê `transactions`, converte cada uma em `LedgerEvent`, aplica no `Book` do domínio
//! e regrava as tabelas derivadas. Recalcula o histórico inteiro do ativo: é rápido
//! para uma carteira pessoal e evita bugs de recálculo parcial.

mod inherited;

use std::collections::{BTreeMap, HashMap, HashSet};

use domain::ledger::{Book, LedgerEvent};
use laravel::db;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::str::Uuid;
use laravel::time::civil::Date;

use crate::audit;
use crate::models::{Origin, PositionDaily, RealizedGain, Transaction, TransactionKind};

/// O que o recálculo encontrou.
#[derive(Debug, Default)]
pub struct Outcome {
    pub applied: usize,
    /// Primeiro lançamento que não pôde ser aplicado (ex.: venda maior que a posição).
    pub error: Option<String>,
}

pub async fn recalculate(asset_id: i64) -> laravel::Result<Outcome> {
    let outcome = recalculate_one(asset_id).await?;
    // Quem herda custo deste ativo (ex.: ON/PN vindas da fração da unit) muda junto.
    for dependent in inherited::dependents(asset_id).await? {
        recalculate_one(dependent).await?;
    }
    Ok(outcome)
}

async fn recalculate_one(asset_id: i64) -> laravel::Result<Outcome> {
    let entries = inherited::entries_of(asset_id).await?;
    let costs = inherited::costs(&entries, 0).await?;
    let replay = replay(&entries, &costs, None);
    save(
        asset_id,
        &replay.snapshots,
        &replay.gains,
        replay.outcome.error.as_deref(),
    )
    .await?;
    Ok(replay.outcome)
}

/// Resultado de aplicar os lançamentos em ordem. Função pura: o recálculo grava, o custo herdado só lê.
struct Replay {
    outcome: Outcome,
    snapshots: BTreeMap<Date, Book>,
    gains: Vec<(i64, Date, domain::ledger::RealizedGain)>,
    /// Custo que o lançamento `stop_at` tirou da posição.
    removed_cost: Option<rust_decimal::Decimal>,
}

fn replay(entries: &[Transaction], inherited: &inherited::Costs, stop_at: Option<i64>) -> Replay {
    let mut book = Book::default();
    let mut outcome = Outcome::default();
    let mut snapshots: BTreeMap<Date, Book> = BTreeMap::new();
    let mut gains = Vec::new();
    let mut removed_cost = None;
    let internal_transfers = group_internal_transfers(entries);
    let mut applied_groups = HashSet::new();

    for entry in entries {
        if let Some(group_id) = entry.transfer_group_id
            && matches!(entry.kind, TransactionKind::TransferIn | TransactionKind::TransferOut)
        {
            match internal_transfers.get(&group_id) {
                Some(Ok(transfer)) => {
                    if entry.id == transfer.out_id {
                        match book.transfer(transfer.from_account, transfer.to_account, transfer.qty) {
                            Ok(()) => {
                                applied_groups.insert(group_id);
                                outcome.applied += 1;
                                snapshots.insert(entry.trade_date, book.clone());
                            }
                            Err(error) => {
                                outcome.error = Some(describe(entry, &error.to_string()));
                                break;
                            }
                        }
                    } else {
                        outcome.applied += 1;
                        if applied_groups.contains(&group_id) {
                            snapshots.insert(entry.trade_date, book.clone());
                        }
                    }
                }
                Some(Err(message)) => {
                    outcome.error = Some(describe(entry, message));
                    break;
                }
                None => {}
            }
            continue;
        }

        let event = match inherited.get(&entry.id) {
            Some(Ok(total_cost)) => required(entry.quantity.as_ref(), "quantidade").map(|qty| {
                Some(LedgerEvent::InheritedIn {
                    qty,
                    total_cost: *total_cost,
                })
            }),
            Some(Err(message)) => Err(message.clone()),
            None => to_event(entry),
        };
        let event = match event {
            Ok(Some(event)) => event,
            Ok(None) => continue,
            Err(message) => {
                outcome.error = Some(describe(entry, &message));
                break;
            }
        };

        let cost_before = book.position().total_cost;
        match book.apply(entry.account_id, &event) {
            Ok(gain) => {
                outcome.applied += 1;
                if let Some(gain) = gain {
                    gains.push((entry.id, entry.trade_date, gain));
                }
                snapshots.insert(entry.trade_date, book.clone());
            }
            Err(error) => {
                outcome.error = Some(describe(entry, &error.to_string()));
                break;
            }
        }
        if stop_at == Some(entry.id) {
            removed_cost = Some(cost_before - book.position().total_cost);
            break;
        }
    }

    Replay {
        outcome,
        snapshots,
        gains,
        removed_cost,
    }
}

/// Converte um lançamento em evento do livro. `Ok(None)` = tipo que não mexe na posição (provento, taxa...).
fn to_event(entry: &Transaction) -> Result<Option<LedgerEvent>, String> {
    let qty = || required(entry.quantity.as_ref(), "quantidade");
    let price = || required(entry.unit_price.as_ref(), "preço");
    let fees = to_rust(&entry.fees);

    let event = match entry.kind {
        TransactionKind::Buy => LedgerEvent::Buy {
            qty: qty()?,
            unit_price: price()?,
            fees,
        },
        TransactionKind::Sell => LedgerEvent::Sell {
            qty: qty()?,
            unit_price: price()?,
            fees,
        },
        // Desdobramento importado da B3 traz as ações novas, não o fator: entram a custo zero,
        // o que dá a mesma quantidade e o mesmo custo total...
        TransactionKind::Split => match (&entry.ratio, &entry.quantity) {
            (None, Some(quantity)) => LedgerEvent::Bonus {
                qty: to_rust(quantity),
                unit_cost: rust_decimal::Decimal::ZERO,
            },
            _ => LedgerEvent::Split {
                factor: required(entry.ratio.as_ref(), "fator")?,
            },
        },
        TransactionKind::ReverseSplit => LedgerEvent::ReverseSplit {
            factor: required(entry.ratio.as_ref(), "fator")?,
        },
        TransactionKind::Bonus => LedgerEvent::Bonus {
            qty: qty()?,
            unit_cost: entry.unit_price.as_ref().map(to_rust).unwrap_or_default(),
        },
        TransactionKind::TransferIn => LedgerEvent::TransferIn {
            qty: qty()?,
            unit_cost: entry.unit_price.as_ref().map(to_rust),
        },
        TransactionKind::TransferOut => LedgerEvent::TransferOut { qty: qty()? },
        TransactionKind::InitialBalance | TransactionKind::PositionAdjustment => LedgerEvent::SetPosition {
            qty: qty()?,
            avg_price: price()?,
        },
        _ => return Ok(None),
    };
    Ok(Some(event))
}

struct InternalTransfer {
    out_id: i64,
    from_account: i64,
    to_account: i64,
    qty: rust_decimal::Decimal,
}

fn group_internal_transfers(entries: &[Transaction]) -> HashMap<Uuid, Result<InternalTransfer, String>> {
    let mut by_group: HashMap<Uuid, Vec<&Transaction>> = HashMap::new();
    for entry in entries {
        if let Some(group_id) = entry.transfer_group_id
            && matches!(entry.kind, TransactionKind::TransferIn | TransactionKind::TransferOut)
        {
            by_group.entry(group_id).or_default().push(entry);
        }
    }

    by_group
        .into_iter()
        .map(|(group_id, legs)| (group_id, pair_internal_transfer(&legs)))
        .collect()
}

fn pair_internal_transfer(legs: &[&Transaction]) -> Result<InternalTransfer, String> {
    if legs.len() == 1 {
        let missing = match legs[0].kind {
            TransactionKind::TransferOut => "entrada",
            TransactionKind::TransferIn => "saída",
            _ => "contraparte",
        };
        return Err(format!(
            "transferência interna incompleta: falta a {missing} correspondente no grupo"
        ));
    }
    if legs.len() != 2 {
        return Err(
            "transferência interna inválida: o grupo precisa ter exatamente uma saída e uma entrada".to_string(),
        );
    }

    let (out_leg, in_leg) = match (legs[0].kind, legs[1].kind) {
        (TransactionKind::TransferOut, TransactionKind::TransferIn) => (legs[0], legs[1]),
        (TransactionKind::TransferIn, TransactionKind::TransferOut) => (legs[1], legs[0]),
        _ => {
            return Err("transferência interna inválida: o grupo precisa ter uma saída e uma entrada".to_string());
        }
    };

    if out_leg.account_id == in_leg.account_id {
        return Err("transferência interna precisa envolver contas diferentes".to_string());
    }

    let out_qty = required(out_leg.quantity.as_ref(), "quantidade")?;
    let in_qty = required(in_leg.quantity.as_ref(), "quantidade")?;
    if out_qty != in_qty {
        return Err(format!(
            "transferência interna inválida: saída de {out_qty} difere da entrada de {in_qty}"
        ));
    }

    Ok(InternalTransfer {
        out_id: out_leg.id,
        from_account: out_leg.account_id,
        to_account: in_leg.account_id,
        qty: out_qty,
    })
}

async fn save(
    asset_id: i64,
    snapshots: &BTreeMap<Date, Book>,
    gains: &[(i64, Date, domain::ledger::RealizedGain)],
    error: Option<&str>,
) -> laravel::Result<()> {
    db::transaction(async |tx| {
        audit::set_actor(tx, "recalculo", Origin::System).await?;

        db::query!(tx, "DELETE FROM positions_daily WHERE asset_id = {asset_id}")
            .statement()
            .await?;
        db::query!(tx, "DELETE FROM realized_gains WHERE asset_id = {asset_id}")
            .statement()
            .await?;

        for (on_date, book) in snapshots {
            let position = book.position();
            let avg_price = to_framework(position.avg_price().round_dp(8));
            create!(PositionDaily {
                asset_id,
                on_date: *on_date,
                quantity: to_framework(position.qty),
                total_cost: to_framework(position.total_cost.round_dp(8)),
                avg_price: avg_price.clone(),
            })
            .await?;

            for (account_id, qty) in book.accounts() {
                create!(PositionDaily {
                    asset_id,
                    account_id,
                    on_date: *on_date,
                    quantity: to_framework(qty),
                    total_cost: to_framework((qty * position.avg_price()).round_dp(8)),
                    avg_price: avg_price.clone(),
                })
                .await?;
            }
        }

        for (transaction_id, sold_on, gain) in gains {
            create!(RealizedGain {
                transaction_id: *transaction_id,
                asset_id,
                sold_on: *sold_on,
                quantity: to_framework(gain.qty),
                net_proceeds: to_framework(gain.net_proceeds.round_dp(8)),
                cost: to_framework(gain.cost.round_dp(8)),
                result: to_framework(gain.result.round_dp(8)),
            })
            .await?;
        }

        let ledger_error = error.map(str::to_string);
        db::query!(
            tx,
            "UPDATE assets SET ledger_error = {ledger_error} WHERE id = {asset_id}"
        )
        .statement()
        .await?;
        Ok(())
    })
    .await
}

fn describe(entry: &Transaction, message: &str) -> String {
    format!("Lançamento #{} de {}: {message}", entry.id, entry.trade_date)
}

fn required(value: Option<&Decimal>, name: &str) -> Result<rust_decimal::Decimal, String> {
    value.map(to_rust).ok_or_else(|| format!("{name} não informado(a)"))
}

// O framework usa `BigDecimal`; o domínio usa `rust_decimal`. A ponte é texto, sem perder dígitos...
fn to_rust(value: &Decimal) -> rust_decimal::Decimal {
    value
        .to_string()
        .parse::<rust_decimal::Decimal>()
        .expect("numeric do Postgres cabe em rust_decimal")
        .normalize()
}

fn to_framework(value: rust_decimal::Decimal) -> Decimal {
    value
        .normalize()
        .to_string()
        .parse()
        .expect("rust_decimal é um decimal válido")
}
