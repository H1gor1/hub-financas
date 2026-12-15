//! Recalcula posições e lucros de um ativo a partir dos lançamentos.
//!
//! Lê `transactions`, converte cada uma em `LedgerEvent`, aplica no `Book` do domínio
//! e regrava as tabelas derivadas. Recalcula o histórico inteiro do ativo: é rápido
//! para uma carteira pessoal e evita bugs de recálculo parcial.

use std::collections::BTreeMap;

use domain::ledger::{Book, LedgerEvent};
use laravel::db;
use laravel::model::create;
use laravel::numeric::Decimal;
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
    let entries = Transaction::query()
        .filter(Transaction::asset_id.eq(asset_id) & Transaction::deleted_at.is_null())
        .order_by(Transaction::trade_date)
        .order_by(Transaction::id)
        .get()
        .await?;

    let mut book = Book::default();
    let mut outcome = Outcome::default();
    let mut snapshots: BTreeMap<Date, Book> = BTreeMap::new();
    let mut gains = Vec::new();

    for entry in &entries {
        let event = match to_event(entry) {
            Ok(Some(event)) => event,
            Ok(None) => continue,
            Err(message) => {
                outcome.error = Some(describe(entry, &message));
                break;
            }
        };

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
    }

    save(asset_id, &snapshots, &gains, outcome.error.as_deref()).await?;
    Ok(outcome)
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
            unit_cost: entry.unit_price.as_ref().map(to_rust).unwrap_or_default(),
        },
        TransactionKind::TransferOut => LedgerEvent::TransferOut { qty: qty()? },
        // Rendimentos/taxas pagos em unidades do próprio ativo (ex.: Simple Earn / taxa em cripto)
        // alteram a posição; proventos ou taxas só em dinheiro (`quantity == None`) não alteram.
        TransactionKind::Interest if entry.quantity.is_some() => LedgerEvent::Bonus {
            qty: qty()?,
            unit_cost: entry.unit_price.as_ref().map(to_rust).unwrap_or_default(),
        },
        TransactionKind::Fee if entry.quantity.is_some() => LedgerEvent::TransferOut { qty: qty()? },
        TransactionKind::InitialBalance | TransactionKind::PositionAdjustment => LedgerEvent::SetPosition {
            qty: qty()?,
            avg_price: price()?,
        },
        _ => return Ok(None),
    };
    Ok(Some(event))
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
