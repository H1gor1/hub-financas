//! Passo 2 da importação de extratos/faturas: gravação idempotente de contas, faturas,
//! movimentações, conferências de saldo e pareamento automático de transferências internas.

use std::collections::{BTreeMap, BTreeSet};

use importers::statements::StatementCycle;
use laravel::db;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use serde_json::json;

use super::preview::{BalanceCheckPreview, StatementBatchSummary, StoredMovementCandidate};
use super::transfers::{self, PairingReport};
use super::{
    dedupe_key_for_account, find_movement_by_dedupe_key, get_owner_name, lock_statement_imports,
    resolve_or_create_account, save_owner_name, to_framework_date, to_framework_decimal, to_rust_decimal,
};
use crate::audit;
use crate::models::{
    AccountKind, BankMovement, CreditCardStatement, ImportBatch, ImportKind, ImportRow, ImportStatus, MovementSource,
    Origin, RowAction, StatementBalanceCheck,
};

#[derive(Debug, Default)]
pub struct ConfirmSummary {
    pub batches_confirmed: usize,
    pub inserted: usize,
    pub updated: usize,
    pub duplicates_skipped: usize,
    pub accounts_touched: BTreeSet<i64>,
    pub pairing: PairingReport,
}

/// Confirma um ou mais lotes de extratos em ordem cronológica e executa o pareamento de transferências.
pub async fn confirm_batches(
    batch_ids: &[i64],
    actor: &str,
    owner_override: Option<&str>,
) -> laravel::Result<ConfirmSummary> {
    let mut summary = ConfirmSummary::default();
    let mut detected_owner = owner_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let touched_statements = db::transaction(async |tx| {
        lock_statement_imports(tx).await?;
        audit::set_actor(tx, actor, Origin::ImportStatement).await?;

        let mut loaded = Vec::new();
        for &id in batch_ids {
            let batch = ImportBatch::find_or_fail(id).await?;
            if batch.kind == ImportKind::BankStatement && batch.status == ImportStatus::Preview {
                let parsed_summary: StatementBatchSummary = serde_json::from_value(batch.summary.clone())?;
                if detected_owner.is_none() && parsed_summary.owner_hint.is_some() {
                    detected_owner = parsed_summary.owner_hint.clone();
                }
                loaded.push((batch, parsed_summary));
            }
        }

        // Ordena por período para que os cheques de saldo sigam a linha do tempo.
        loaded.sort_by(|(_, a), (_, b)| {
            a.period_start
                .cmp(&b.period_start)
                .then_with(|| a.period_end.cmp(&b.period_end))
        });

        let mut touched_statements: BTreeSet<i64> = BTreeSet::new();
        let mut checks_to_record: Vec<(i64, i64, StatementBatchSummary)> = Vec::new();

        for (mut batch, mut batch_summary) in loaded {
            let account = resolve_or_create_account(&batch_summary.suggested_account, batch.account_id).await?;
            summary.accounts_touched.insert(account.id);

            let explicit_statement = if account.kind == AccountKind::CreditCard
                && let Some(cycle) = &batch_summary.statement_cycle
            {
                let stmt = upsert_statement(account.id, cycle, &account.currency).await?;
                touched_statements.insert(stmt.id);
                Some(stmt)
            } else {
                None
            };

            let rows = ImportRow::query()
                .filter(ImportRow::import_batch_id.eq(batch.id))
                .order_by(ImportRow::line)
                .get()
                .await?;

            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            let mut internal_count = 0usize;

            for mut row in rows {
                let Some(parsed_json) = row.parsed.clone() else {
                    *counts.entry("error".into()).or_default() += 1;
                    continue;
                };
                let candidate: StoredMovementCandidate = serde_json::from_value(parsed_json)?;
                let dedupe_key = dedupe_key_for_account(account.id, &candidate.dedupe_seed);

                let statement_id = if let Some(stmt) = &explicit_statement {
                    Some(stmt.id)
                } else if account.kind == AccountKind::CreditCard {
                    // CSV do cartão Inter não traz ciclo explícito: agrupa por mês do lançamento.
                    let cycle_month = candidate
                        .cycle_month
                        .clone()
                        .unwrap_or_else(|| candidate.posted_on.chars().take(7).collect());
                    let stmt = upsert_simple_statement(account.id, &cycle_month, &account.currency).await?;
                    touched_statements.insert(stmt.id);
                    Some(stmt.id)
                } else {
                    None
                };

                let existing = find_movement_by_dedupe_key(&dedupe_key).await?;
                let (action, movement_id, message): (RowAction, Option<i64>, Option<String>) = match existing {
                    None => {
                        let created =
                            insert_movement(account.id, statement_id, batch.id, &dedupe_key, &candidate).await?;
                        summary.inserted += 1;
                        if candidate.is_internal_transfer {
                            internal_count += 1;
                        }
                        (RowAction::New, Some(created.id), None)
                    }
                    Some(entry) if entry.deleted_at.is_some() => {
                        summary.duplicates_skipped += 1;
                        (
                            RowAction::Duplicate,
                            Some(entry.id),
                            Some("Excluído à mão; mantido fora.".to_string()),
                        )
                    }
                    Some(entry) if entry.content_hash.as_deref() == Some(candidate.content_hash.as_str()) => {
                        summary.duplicates_skipped += 1;
                        (RowAction::Duplicate, Some(entry.id), None)
                    }
                    Some(entry) => {
                        let id = entry.id;
                        update_unlocked_movement(entry, statement_id, &candidate).await?;
                        summary.updated += 1;
                        (RowAction::Changed, Some(id), Some("Metadados atualizados.".to_string()))
                    }
                };

                *counts.entry(action_key(action).to_string()).or_default() += 1;

                update!(row {
                    key_hash: Some(dedupe_key),
                    action,
                    bank_movement_id: movement_id,
                    message,
                })
                .await?;
            }

            batch_summary.counts = counts;
            batch_summary.internal_transfers = internal_count;

            update!(batch {
                account_id: Some(account.id),
                status: ImportStatus::Confirmed,
                summary: json!(&batch_summary),
            })
            .await?;

            summary.batches_confirmed += 1;
            checks_to_record.push((account.id, batch.id, batch_summary));
        }

        // Recalcula `computed_total` das faturas tocadas
        for stmt_id in &touched_statements {
            recompute_statement_total(*stmt_id).await?;
        }

        // Registra conferências de saldo após todas as movimentações do grupo estarem inseridas,
        // garantindo que o saldo calculado reflita todo o histórico importado até aquele ponto.
        for (account_id, batch_id, mut batch_summary) in checks_to_record {
            if let Some(bal) = &batch_summary.balance_info {
                let as_of = to_framework_date(bal.as_of_date)?;
                let computed = match &batch_summary.statement_cycle {
                    // Em cartão de crédito, parcelas futuras carregam a data original da compra (`posted_on`
                    // anterior ao fechamento), então o saldo da fatura soma ciclos `<= cycle_month`.
                    Some(cycle) => card_balance_until_cycle(account_id, &cycle.cycle_month).await?,
                    None => account_balance_until(account_id, as_of).await?,
                };
                let reported = to_framework_decimal(bal.reported_balance);
                let diff = (computed.clone() - reported.clone()).normalized();
                let opening = bal.opening_balance.map(to_framework_decimal);
                let period_start = batch_summary
                    .period_start
                    .as_deref()
                    .and_then(|s| s.parse::<Date>().ok());
                let period_end = batch_summary.period_end.as_deref().and_then(|s| s.parse::<Date>().ok());

                let notes = if !diff.is_zero() {
                    Some(format!(
                        "Diferença de {diff} entre saldo calculado ({computed}) e saldo do arquivo ({reported})."
                    ))
                } else {
                    None
                };

                create!(StatementBalanceCheck {
                    account_id,
                    import_batch_id: Some(batch_id),
                    source: MovementSource::File,
                    period_start,
                    period_end,
                    as_of_date: as_of,
                    opening_balance: opening,
                    reported_balance: reported.clone(),
                    computed_balance: computed.clone(),
                    difference: diff.clone(),
                    notes,
                })
                .await?;

                batch_summary.balance_check = Some(BalanceCheckPreview {
                    as_of_date: as_of.to_string(),
                    opening_balance: bal.opening_balance.map(|v| v.normalize().to_string()),
                    reported_balance: reported.normalized().to_string(),
                    file_net_sum: batch_summary
                        .balance_check
                        .as_ref()
                        .map(|c| c.file_net_sum.clone())
                        .unwrap_or_default(),
                    computed_balance: computed.normalized().to_string(),
                    difference: diff.normalized().to_string(),
                });

                let mut batch = ImportBatch::find_or_fail(batch_id).await?;
                update!(batch {
                    summary: json!(batch_summary)
                })
                .await?;
            }
        }

        if let Some(ref owner) = detected_owner
            && get_owner_name().await?.is_none()
        {
            save_owner_name(owner).await?;
        }

        Ok(touched_statements)
    })
    .await?;

    let _ = touched_statements;

    // Executa pareamento de transferências internas (Pix próprio, fatura ↔ pagamento, RDB/reserva).
    let effective_owner = match detected_owner {
        Some(name) => Some(name),
        None => get_owner_name().await?,
    };
    summary.pairing = transfers::pair_all(actor, effective_owner.as_deref()).await?;

    Ok(summary)
}

async fn upsert_statement(
    account_id: i64,
    cycle: &StatementCycle,
    currency: &str,
) -> laravel::Result<CreditCardStatement> {
    let existing = CreditCardStatement::query()
        .filter(
            CreditCardStatement::account_id.eq(account_id)
                & CreditCardStatement::cycle_month.eq(&cycle.cycle_month)
                & CreditCardStatement::deleted_at.is_null(),
        )
        .first()
        .await?;

    let period_start = cycle.period_start.map(to_framework_date).transpose()?;
    let period_end = cycle.period_end.map(to_framework_date).transpose()?;
    let due_date = cycle.due_date.map(to_framework_date).transpose()?;
    let issued_on = cycle.issued_on.map(to_framework_date).transpose()?;
    let reported_total = cycle.reported_total.map(to_framework_decimal);

    match existing {
        Some(mut stmt) => {
            update!(stmt {
                period_start: period_start.or(stmt.period_start),
                period_end: period_end.or(stmt.period_end),
                due_date: due_date.or(stmt.due_date),
                issued_on: issued_on.or(stmt.issued_on),
                reported_total: reported_total.or(stmt.reported_total.clone()),
            })
            .await?;
            Ok(stmt)
        }
        None => {
            create!(CreditCardStatement {
                account_id,
                cycle_month: &cycle.cycle_month,
                period_start,
                period_end,
                due_date,
                issued_on,
                reported_total,
                currency,
                origin: Origin::ImportStatement,
            })
            .await
        }
    }
}

async fn upsert_simple_statement(
    account_id: i64,
    cycle_month: &str,
    currency: &str,
) -> laravel::Result<CreditCardStatement> {
    let existing = CreditCardStatement::query()
        .filter(
            CreditCardStatement::account_id.eq(account_id)
                & CreditCardStatement::cycle_month.eq(cycle_month)
                & CreditCardStatement::deleted_at.is_null(),
        )
        .first()
        .await?;

    match existing {
        Some(stmt) => Ok(stmt),
        None => {
            create!(CreditCardStatement {
                account_id,
                cycle_month,
                currency,
                origin: Origin::ImportStatement,
            })
            .await
        }
    }
}

async fn insert_movement(
    account_id: i64,
    statement_id: Option<i64>,
    import_batch_id: i64,
    dedupe_key: &str,
    candidate: &StoredMovementCandidate,
) -> laravel::Result<BankMovement> {
    create!(BankMovement {
        account_id,
        statement_id,
        import_batch_id: Some(import_batch_id),
        source: MovementSource::File,
        kind: candidate.kind,
        posted_on: candidate.posted_on.parse::<Date>()?,
        amount: candidate.amount.parse::<Decimal>()?,
        currency: &candidate.currency,
        original_amount: parse_opt_decimal(&candidate.original_amount)?,
        original_currency: candidate.original_currency.clone(),
        fx_rate: parse_opt_decimal(&candidate.fx_rate)?,
        external_id: candidate.external_id.clone(),
        description_original: &candidate.description_original,
        description_normalized: &candidate.description_normalized,
        category: candidate.category.clone(),
        installment_number: candidate.installment_number,
        installment_total: candidate.installment_total,
        is_internal_transfer: candidate.is_internal_transfer,
        counterparty: candidate.counterparty.clone(),
        dedupe_key,
        content_hash: Some(candidate.content_hash.clone()),
        origin: Origin::ImportStatement,
    })
    .await
}

async fn update_unlocked_movement(
    mut entry: BankMovement,
    statement_id: Option<i64>,
    candidate: &StoredMovementCandidate,
) -> laravel::Result<()> {
    let locked = entry.locked_fields.0.clone();
    let is_locked = |field: &str| locked.iter().any(|l| l == field);

    let description_normalized = if is_locked("description_normalized") {
        entry.description_normalized.clone()
    } else {
        candidate.description_normalized.clone()
    };
    let category = if is_locked("category") {
        entry.category.clone()
    } else {
        candidate.category.clone().or(entry.category.clone())
    };
    let is_internal_transfer = if is_locked("is_internal_transfer") {
        entry.is_internal_transfer
    } else {
        entry.is_internal_transfer || candidate.is_internal_transfer
    };

    update!(entry {
        statement_id: entry.statement_id.or(statement_id),
        description_normalized,
        category,
        is_internal_transfer,
        content_hash: Some(candidate.content_hash.clone()),
    })
    .await?;
    Ok(())
}

pub(crate) async fn recompute_statement_total(statement_id: i64) -> laravel::Result<()> {
    let rows = db::query!(
        "SELECT COALESCE(SUM(amount), 0) AS total \
         FROM bank_movements \
         WHERE statement_id = {statement_id} AND deleted_at IS NULL AND status = 'posted'"
    )
    .select()
    .await?;

    let total: Decimal = rows
        .first()
        .map(|r| r.try_get("total"))
        .transpose()?
        .unwrap_or_default();

    let mut stmt = CreditCardStatement::find_or_fail(statement_id).await?;
    update!(stmt {
        computed_total: total.normalized()
    })
    .await?;
    Ok(())
}

pub(crate) async fn account_balance_until(account_id: i64, as_of: Date) -> laravel::Result<Decimal> {
    let rows = db::query!(
        "SELECT COALESCE(SUM(amount), 0) AS balance \
         FROM bank_movements \
         WHERE account_id = {account_id} AND deleted_at IS NULL AND status = 'posted' AND posted_on <= {as_of}"
    )
    .select()
    .await?;

    let balance: Decimal = rows
        .first()
        .map(|r| r.try_get("balance"))
        .transpose()?
        .unwrap_or_default();

    Ok(to_framework_decimal(to_rust_decimal(&balance)))
}

pub(crate) async fn card_balance_until_cycle(account_id: i64, cycle_month: &str) -> laravel::Result<Decimal> {
    let rows = db::query!(
        "SELECT COALESCE(SUM(m.amount), 0) AS balance \
         FROM bank_movements m \
         JOIN credit_card_statements s ON s.id = m.statement_id \
         WHERE m.account_id = {account_id} AND m.deleted_at IS NULL AND m.status = 'posted' \
           AND s.deleted_at IS NULL AND s.cycle_month <= {cycle_month}"
    )
    .select()
    .await?;

    let balance: Decimal = rows
        .first()
        .map(|r| r.try_get("balance"))
        .transpose()?
        .unwrap_or_default();

    Ok(to_framework_decimal(to_rust_decimal(&balance)))
}

fn parse_opt_decimal(raw: &Option<String>) -> laravel::Result<Option<Decimal>> {
    match raw {
        Some(text) => Ok(Some(text.parse::<Decimal>()?)),
        None => Ok(None),
    }
}

fn action_key(action: RowAction) -> &'static str {
    match action {
        RowAction::New => "new",
        RowAction::Changed => "changed",
        RowAction::Duplicate => "duplicate",
        RowAction::Unrecognized => "unrecognized",
        RowAction::Error => "error",
        RowAction::ManualConflict => "manual_conflict",
    }
}
