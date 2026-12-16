//! Passo 2 da importação de extratos/faturas: gravação idempotente de contas, faturas,
//! movimentações, conferências de saldo e pareamento automático de transferências internas.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use importers::statements::{BALLIST_YIELD_CATEGORY, StatementCycle};
use laravel::db;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use serde_json::json;

use super::preview::{BalanceCheckPreview, StatementBatchSummary, StoredMovementCandidate};
use super::transfers::{self, PairingReport};
use super::{
    dedupe_key_for_account, derive_card_cycle_month, find_movement_by_dedupe_key, get_owner_name,
    lock_statement_imports, resolve_or_create_account, save_owner_name, to_framework_date, to_framework_decimal,
    to_rust_decimal,
};
use crate::audit;
use crate::models::{
    Account, AccountKind, BankMovement, CreditCardStatement, ImportBatch, ImportKind, ImportRow, ImportStatus,
    MovementSource, MovementStatus, Origin, RowAction, StatementBalanceCheck,
};
use crate::services::pluggy::matching::{PluggyCandidate, find_cross_source_match, find_unique_date_amount_match};
use crate::services::pluggy::sync::{RESERVE_YIELD_BATCH, reconcile_opening_balance};

#[derive(Debug, Default)]
pub struct ConfirmSummary {
    pub batches_confirmed: usize,
    pub inserted: usize,
    pub updated: usize,
    pub duplicates_skipped: usize,
    pub accounts_touched: BTreeSet<i64>,
    pub pairing: PairingReport,
    pub warnings: Vec<String>,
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

    let pairing = db::transaction(async |tx| {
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
        let mut matched_pluggy_ids: HashSet<i64> = HashSet::new();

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

            // Carrega movimentações pré-existentes do Pluggy nesta conta para cruzamento inverso
            // (quando o usuário importa arquivos DEPOIS da sincronização Pluggy, evita duplicar).
            let opening_key = dedupe_key_for_account(account.id, "opening_balance");
            let pluggy_movements = BankMovement::query()
                .filter(
                    BankMovement::account_id.eq(account.id)
                        & BankMovement::source.eq(MovementSource::Pluggy)
                        & BankMovement::deleted_at.is_null()
                        & BankMovement::dedupe_key.ne(&opening_key),
                )
                .order_by(BankMovement::posted_on)
                .order_by(BankMovement::id)
                .get()
                .await?;
            let statement_cycles: HashMap<i64, String> = CreditCardStatement::query()
                .filter(CreditCardStatement::account_id.eq(account.id) & CreditCardStatement::deleted_at.is_null())
                .get()
                .await?
                .into_iter()
                .map(|s| (s.id, s.cycle_month))
                .collect();

            let rows = ImportRow::query()
                .filter(ImportRow::import_batch_id.eq(batch.id))
                .order_by(ImportRow::line)
                .get()
                .await?;

            // Pré-conta ocorrências por `(posted_on, amount)` no lote para o fallback único arquivo → Pluggy.
            let mut batch_date_amt_counts: HashMap<(Date, rust_decimal::Decimal), usize> = HashMap::new();
            for row in &rows {
                if let Some(parsed_json) = &row.parsed
                    && let Ok(c) = serde_json::from_value::<StoredMovementCandidate>(parsed_json.clone())
                    && let Ok(d) = c.posted_on.parse::<Date>()
                    && let Ok(a) = c.amount.parse::<rust_decimal::Decimal>()
                {
                    *batch_date_amt_counts.entry((d, a.round_dp(2).normalize())).or_default() += 1;
                }
            }

            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            let mut internal_count = 0usize;

            for mut row in rows {
                let Some(parsed_json) = row.parsed.clone() else {
                    *counts.entry("error".into()).or_default() += 1;
                    continue;
                };
                let candidate: StoredMovementCandidate = serde_json::from_value(parsed_json)?;
                let dedupe_key = dedupe_key_for_account(account.id, &candidate.dedupe_seed);
                let posted_on = candidate.posted_on.parse::<Date>()?;

                let (statement_id, resolved_cycle) = if let Some(stmt) = &explicit_statement {
                    (Some(stmt.id), Some(stmt.cycle_month.clone()))
                } else if account.kind == AccountKind::CreditCard {
                    // CSV sem ciclo explícito: deriva de closing_day/due_day da conta quando disponíveis.
                    let cycle_month = candidate
                        .cycle_month
                        .clone()
                        .unwrap_or_else(|| derive_card_cycle_month(posted_on, account.closing_day, account.due_day));
                    let stmt = upsert_simple_statement(account.id, &cycle_month, &account.currency).await?;
                    touched_statements.insert(stmt.id);
                    (Some(stmt.id), Some(cycle_month))
                } else {
                    (None, None)
                };

                let existing = find_movement_by_dedupe_key(&dedupe_key).await?;
                let (action, movement_id, message): (RowAction, Option<i64>, Option<String>) = match existing {
                    None => {
                        let cand_amt = candidate
                            .amount
                            .parse::<rust_decimal::Decimal>()
                            .unwrap_or_default()
                            .round_dp(2)
                            .normalize();
                        let pg_cand = PluggyCandidate {
                            external_id: candidate.external_id.as_deref().unwrap_or(""),
                            provider_id: None,
                            posted_on,
                            amount: cand_amt,
                            kind: candidate.kind,
                            description_original: &candidate.description_original,
                            description_normalized: &candidate.description_normalized,
                            counterparty: candidate.counterparty.as_deref(),
                            installment_number: candidate.installment_number,
                            installment_total: candidate.installment_total,
                            cycle_month: resolved_cycle.as_deref(),
                            is_internal_transfer: candidate.is_internal_transfer,
                        };
                        let same_key_cnt = batch_date_amt_counts.get(&(posted_on, cand_amt)).copied().unwrap_or(0);
                        let matched_pluggy = if pluggy_movements.is_empty() {
                            None
                        } else {
                            find_cross_source_match(&pg_cand, &pluggy_movements, &statement_cycles, &matched_pluggy_ids)
                                .or_else(|| {
                                    find_unique_date_amount_match(
                                        &pg_cand,
                                        same_key_cnt,
                                        &pluggy_movements,
                                        &matched_pluggy_ids,
                                    )
                                })
                        };

                        if let Some((matched, _)) = matched_pluggy {
                            matched_pluggy_ids.insert(matched.id);
                            if matched.category.as_deref() == Some(RESERVE_YIELD_BATCH) {
                                drop_reserve_yield_siblings(matched, &pluggy_movements, &mut matched_pluggy_ids)
                                    .await?;
                            }
                            let old_stmt = matched.statement_id;
                            let matched_id = matched.id;
                            enrich_pluggy_movement_from_file(
                                matched.clone(),
                                statement_id,
                                batch.id,
                                &dedupe_key,
                                &candidate,
                            )
                            .await?;
                            if let Some(sid) = old_stmt {
                                touched_statements.insert(sid);
                            }
                            if let Some(sid) = statement_id {
                                touched_statements.insert(sid);
                            }
                            summary.updated += 1;
                            (
                                RowAction::Changed,
                                Some(matched_id),
                                Some("Conciliado com lançamento já importado do Pluggy.".to_string()),
                            )
                        } else {
                            let created =
                                insert_movement(account.id, statement_id, batch.id, &dedupe_key, &candidate).await?;
                            summary.inserted += 1;
                            if candidate.is_internal_transfer {
                                internal_count += 1;
                            }
                            (RowAction::New, Some(created.id), None)
                        }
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

        // Arquivo chegando depois da Pluggy muda a soma do histórico; o saldo inicial derivado precisa
        // acompanhar, e uma mudança dele é sinal de algo a conferir.
        for &account_id in &summary.accounts_touched {
            if let Some(warning) = refresh_opening_balance(account_id).await? {
                summary.warnings.push(warning);
            }
        }

        if let Some(ref owner) = detected_owner
            && get_owner_name().await?.is_none()
        {
            save_owner_name(owner).await?;
        }

        // Executa pareamento de transferências internas dentro da mesma transação travada.
        let effective_owner = match &detected_owner {
            Some(name) => Some(name.clone()),
            None => get_owner_name().await?,
        };
        let pairing = transfers::pair_all_in_tx(tx, actor, effective_owner.as_deref()).await?;

        Ok(pairing)
    })
    .await?;

    summary.pairing = pairing;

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

/// Enriquece um lançamento que chegou primeiro pelo Pluggy quando o arquivo OFX/CSV/PDF correspondente
/// é importado depois: preserva `pluggy_transaction_id` e `locked_fields`, sem duplicar.
async fn enrich_pluggy_movement_from_file(
    mut entry: BankMovement,
    statement_id: Option<i64>,
    import_batch_id: i64,
    file_dedupe_key: &str,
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
    let pluggy_tx_id = entry.pluggy_transaction_id.clone().or_else(|| {
        (entry.source == MovementSource::Pluggy)
            .then(|| entry.external_id.clone())
            .flatten()
    });
    let next_ext = candidate.external_id.clone().or(entry.external_id.clone());

    // O arquivo é a fonte da verdade: data, valor, tipo e descrição passam a ser os dele, e a linha
    // vira `source = file` para que o próximo sync só a enriqueça.
    update!(entry {
        source: MovementSource::File,
        origin: Origin::ImportStatement,
        statement_id: statement_id.or(entry.statement_id),
        import_batch_id: Some(import_batch_id),
        status: MovementStatus::Posted,
        kind: candidate.kind,
        posted_on: candidate.posted_on.parse::<Date>()?,
        amount: candidate.amount.parse::<Decimal>()?,
        original_amount: parse_opt_decimal(&candidate.original_amount)?,
        original_currency: candidate.original_currency.clone(),
        fx_rate: parse_opt_decimal(&candidate.fx_rate)?,
        description_original: &candidate.description_original,
        external_id: next_ext,
        pluggy_transaction_id: pluggy_tx_id,
        description_normalized,
        category,
        installment_number: candidate.installment_number.or(entry.installment_number),
        installment_total: candidate.installment_total.or(entry.installment_total),
        is_internal_transfer,
        counterparty: candidate.counterparty.clone().or(entry.counterparty.clone()),
        dedupe_key: file_dedupe_key,
        content_hash: Some(candidate.content_hash.clone()),
    })
    .await?;
    Ok(())
}

/// Os outros rendimentos do mesmo lote eram dos cofrinhos: o arquivo mostrou qual era o da conta.
async fn drop_reserve_yield_siblings(
    matched: &BankMovement,
    pluggy_movements: &[BankMovement],
    used: &mut HashSet<i64>,
) -> laravel::Result<()> {
    let siblings: Vec<&BankMovement> = pluggy_movements
        .iter()
        .filter(|m| {
            m.id != matched.id
                && !used.contains(&m.id)
                && m.posted_on == matched.posted_on
                && m.category.as_deref() == Some(RESERVE_YIELD_BATCH)
        })
        .collect();
    for sibling in siblings {
        used.insert(sibling.id);
        let mut row = sibling.clone();
        update!(row {
            deleted_at: laravel::now(),
        })
        .await?;
    }
    Ok(())
}

/// Recalcula o saldo inicial derivado de uma conta já sincronizada com a Pluggy, usando o último
/// saldo informado por ela. Devolve um aviso quando o valor muda.
async fn refresh_opening_balance(account_id: i64) -> laravel::Result<Option<String>> {
    let Some(check) = StatementBalanceCheck::query()
        .filter(
            StatementBalanceCheck::account_id.eq(account_id) & StatementBalanceCheck::source.eq(MovementSource::Pluggy),
        )
        .order_by(StatementBalanceCheck::id.desc())
        .first()
        .await?
    else {
        return Ok(None);
    };
    let account = Account::find_or_fail(account_id).await?;
    let opening_key = dedupe_key_for_account(account_id, "opening_balance");
    let amount_of = |row: Option<BankMovement>| {
        row.filter(|m| m.deleted_at.is_none())
            .map(|m| to_rust_decimal(&m.amount))
            .unwrap_or_default()
    };
    let before = amount_of(find_movement_by_dedupe_key(&opening_key).await?);
    reconcile_opening_balance(&account, to_rust_decimal(&check.reported_balance), check.as_of_date).await?;
    let after = amount_of(find_movement_by_dedupe_key(&opening_key).await?);

    Ok((before != after).then(|| {
        format!(
            "{}: saldo inicial derivado mudou de R$ {:.2} para R$ {:.2} com a importação; confira duplicidades.",
            account.name,
            before.round_dp(2),
            after.round_dp(2)
        )
    }))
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

    // O rendimento do `<BALLIST>` tem uma linha por mês: a exportação mais nova do mês manda no valor.
    let (posted_on, amount) = if candidate.category.as_deref() == Some(BALLIST_YIELD_CATEGORY) {
        (
            candidate.posted_on.parse::<Date>()?,
            candidate.amount.parse::<Decimal>()?,
        )
    } else {
        (entry.posted_on, entry.amount.clone())
    };

    update!(entry {
        statement_id: entry.statement_id.or(statement_id),
        posted_on,
        amount,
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
