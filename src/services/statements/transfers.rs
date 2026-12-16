//! Detecção e pareamento de transferências internas entre contas próprias e cartões:
//! - Pix para o próprio titular / Pix espelhado entre duas contas próprias (±1 dia);
//! - Pagamento de fatura na conta corrente ↔ "Pagamento recebido" / "Pagamento da fatura" no cartão (±3 dias);
//! - Aplicação/Resgate RDB, CDB Porquinho e "Dinheiro reservado" (cofrinho/reserva).

use std::collections::{HashMap, HashSet};

use importers::normalize::fold;
use importers::statements::classify::has_word;
use laravel::db;
use laravel::model::update;
use laravel::str;
use serde::Serialize;

use super::{lock_statement_imports, names_match, to_rust_decimal};
use crate::audit;
use crate::models::{Account, AccountKind, BankMovement, BankMovementKind, MovementStatus, Origin};

#[derive(Debug, Default, Clone, Serialize)]
pub struct PairingReport {
    pub bill_pairs: usize,
    pub pix_pairs: usize,
    pub reserve_marked: usize,
    pub owner_pix_marked: usize,
}

/// Varre as movimentações bancárias/cartão ativas e pareia transferências internas dentro
/// de transação protegida pelo advisory lock de importações.
pub async fn pair_all(actor: &str, owner_name: Option<&str>) -> laravel::Result<PairingReport> {
    db::transaction(async |tx| {
        lock_statement_imports(tx).await?;
        pair_all_in_tx(tx, actor, owner_name).await
    })
    .await
}

/// Versão executada dentro de uma transação já protegida por `lock_statement_imports`.
pub(crate) async fn pair_all_in_tx(
    tx: &mut db::Transaction<'_>,
    actor: &str,
    owner_name: Option<&str>,
) -> laravel::Result<PairingReport> {
    audit::set_actor(tx, actor, Origin::System).await?;

    let accounts: HashMap<i64, Account> = Account::query()
        .filter(Account::deleted_at.is_null())
        .get()
        .await?
        .into_iter()
        .map(|a| (a.id, a))
        .collect();

    let movements = BankMovement::query()
        .filter(BankMovement::deleted_at.is_null() & BankMovement::status.eq(MovementStatus::Posted))
        .order_by(BankMovement::posted_on)
        .order_by(BankMovement::id)
        .get()
        .await?;

    let mut report = PairingReport::default();

    // 1. Garante marcação de reservas/caixinhas e Pix para o próprio titular mesmo quando
    //    apenas um lado da transferência foi importado.
    for m in &movements {
        if is_locked(m, "is_internal_transfer") {
            continue;
        }
        let f = fold(&m.description_original);

        if is_reserve_description(&f) {
            if !m.is_internal_transfer {
                let mut row = m.clone();
                let kind = if to_rust_decimal(&m.amount).is_sign_negative() {
                    BankMovementKind::TransferOut
                } else {
                    BankMovementKind::TransferIn
                };
                update!(row {
                    is_internal_transfer: true,
                    kind,
                })
                .await?;
                report.reserve_marked += 1;
            }
            continue;
        }

        if has_word(&f, "pix")
            && let Some(owner) = owner_name
            && let Some(cp) = m.counterparty.as_deref()
            && names_match(cp, owner)
            && !m.is_internal_transfer
        {
            let mut row = m.clone();
            let kind = if to_rust_decimal(&m.amount).is_sign_negative() {
                BankMovementKind::TransferOut
            } else {
                BankMovementKind::TransferIn
            };
            let category = if is_locked(m, "category") {
                m.category.clone()
            } else {
                Some("internal_transfer".to_string())
            };
            update!(row {
                is_internal_transfer: true,
                kind,
                category,
            })
            .await?;
            report.owner_pix_marked += 1;
        }
    }

    let mut used: HashSet<i64> = movements
        .iter()
        .filter(|m| m.transfer_group_id.is_some())
        .map(|m| m.id)
        .collect();

    // 2. Pareamento: Pagamento de fatura (conta corrente, valor < 0) ↔ Pagamento no cartão (valor > 0)
    let bill_outs: Vec<&BankMovement> = movements
        .iter()
        .filter(|m| {
            !used.contains(&m.id)
                && !is_locked(m, "is_internal_transfer")
                && to_rust_decimal(&m.amount).is_sign_negative()
                && accounts
                    .get(&m.account_id)
                    .is_some_and(|a| a.kind != AccountKind::CreditCard)
                && is_bill_payment_out(m)
        })
        .collect();

    let card_ins: Vec<&BankMovement> = movements
        .iter()
        .filter(|m| {
            !used.contains(&m.id)
                && !is_locked(m, "is_internal_transfer")
                && to_rust_decimal(&m.amount).is_sign_positive()
                && accounts
                    .get(&m.account_id)
                    .is_some_and(|a| a.kind == AccountKind::CreditCard)
                && m.kind == BankMovementKind::CardPayment
        })
        .collect();

    for out in bill_outs {
        if used.contains(&out.id) {
            continue;
        }
        let out_abs = to_rust_decimal(&out.amount).abs();
        let out_inst = accounts.get(&out.account_id).map(|a| a.institution_id);

        let best = card_ins
            .iter()
            .filter(|inc| !used.contains(&inc.id) && to_rust_decimal(&inc.amount).abs() == out_abs)
            .filter_map(|inc| {
                let diff_days = days_between(out.posted_on, inc.posted_on);
                (diff_days <= 3).then(|| {
                    let same_inst = accounts.get(&inc.account_id).map(|a| a.institution_id) == out_inst;
                    let score = (if same_inst { 0 } else { 1 }, diff_days);
                    (score, *inc)
                })
            })
            .min_by_key(|(score, _)| *score);

        if let Some((_, inc)) = best {
            let group_id = str::uuid();
            let mut out_row = out.clone();
            let mut inc_row = inc.clone();

            update!(out_row {
                is_internal_transfer: true,
                transfer_group_id: Some(group_id),
            })
            .await?;
            update!(inc_row {
                is_internal_transfer: true,
                transfer_group_id: Some(group_id),
            })
            .await?;

            used.insert(out.id);
            used.insert(inc.id);
            report.bill_pairs += 1;
        }
    }

    // 3. Pareamento: Pix entre contas próprias (conta A saída < 0 ↔ conta B entrada > 0, ±1 dia)
    let pix_outs: Vec<&BankMovement> = movements
        .iter()
        .filter(|m| {
            !used.contains(&m.id)
                && !is_locked(m, "is_internal_transfer")
                && to_rust_decimal(&m.amount).is_sign_negative()
                && accounts
                    .get(&m.account_id)
                    .is_some_and(|a| a.kind != AccountKind::CreditCard)
                && has_word(&fold(&m.description_original), "pix")
        })
        .collect();

    let pix_ins: Vec<&BankMovement> = movements
        .iter()
        .filter(|m| {
            !used.contains(&m.id)
                && !is_locked(m, "is_internal_transfer")
                && to_rust_decimal(&m.amount).is_sign_positive()
                && accounts
                    .get(&m.account_id)
                    .is_some_and(|a| a.kind != AccountKind::CreditCard)
                && has_word(&fold(&m.description_original), "pix")
        })
        .collect();

    for out in pix_outs {
        if used.contains(&out.id) {
            continue;
        }
        let out_abs = to_rust_decimal(&out.amount).abs();

        let best = pix_ins
            .iter()
            .filter(|inc| {
                !used.contains(&inc.id)
                    && inc.account_id != out.account_id
                    && to_rust_decimal(&inc.amount).abs() == out_abs
                    && pix_sides_match_owner(out, inc, owner_name)
            })
            .filter_map(|inc| {
                let diff_days = days_between(out.posted_on, inc.posted_on);
                (diff_days <= 1).then_some((diff_days, *inc))
            })
            .min_by_key(|(days, _)| *days);

        if let Some((_, inc)) = best {
            let group_id = str::uuid();
            let mut out_row = out.clone();
            let mut inc_row = inc.clone();

            let out_cat = if is_locked(out, "category") {
                out.category.clone()
            } else {
                Some("internal_transfer".to_string())
            };
            let inc_cat = if is_locked(inc, "category") {
                inc.category.clone()
            } else {
                Some("internal_transfer".to_string())
            };

            update!(out_row {
                kind: BankMovementKind::TransferOut,
                is_internal_transfer: true,
                transfer_group_id: Some(group_id),
                category: out_cat,
            })
            .await?;
            update!(inc_row {
                kind: BankMovementKind::TransferIn,
                is_internal_transfer: true,
                transfer_group_id: Some(group_id),
                category: inc_cat,
            })
            .await?;

            used.insert(out.id);
            used.insert(inc.id);
            report.pix_pairs += 1;
        }
    }

    Ok(report)
}

fn is_locked(m: &BankMovement, field: &str) -> bool {
    m.locked_fields.0.iter().any(|l| l == field)
}

fn is_reserve_description(folded: &str) -> bool {
    folded.starts_with("aplicacao rdb")
        || folded.starts_with("resgate rdb")
        || folded.starts_with("dinheiro reservado")
        || folded.starts_with("dinheiro retirado")
        || folded.starts_with("aplicacao:")
        || folded.starts_with("resgate:")
        || folded.contains("cdb porquinho")
}

fn is_bill_payment_out(m: &BankMovement) -> bool {
    let f = fold(&m.description_original);
    m.category.as_deref() == Some("bill_payment")
        || f.contains("pagamento de fatura")
        || f.contains("pagamento fatura")
        || f.contains("fatura cartao")
        || f.contains("debito automatico fatura")
        || f.starts_with("pagto fatura")
}

fn pix_sides_match_owner(out: &BankMovement, inc: &BankMovement, owner_name: Option<&str>) -> bool {
    // Só pareia Pix entre contas próprias quando `owner_name` está configurado e pelo menos uma
    // ponta identifica o próprio titular (sem contraparte de terceiro conflitante na outra ponta).
    let Some(owner) = owner_name.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let out_is_owner = out.counterparty.as_deref().is_some_and(|c| names_match(c, owner));
    let inc_is_owner = inc.counterparty.as_deref().is_some_and(|c| names_match(c, owner));
    let out_conflict = out.counterparty.as_deref().is_some() && !out_is_owner;
    let inc_conflict = inc.counterparty.as_deref().is_some() && !inc_is_owner;
    (out_is_owner || inc_is_owner) && !out_conflict && !inc_conflict
}

fn days_between(a: laravel::time::civil::Date, b: laravel::time::civil::Date) -> i64 {
    a.until(b)
        .map(|span| i64::from(span.get_days()).abs())
        .unwrap_or(i64::MAX)
}
