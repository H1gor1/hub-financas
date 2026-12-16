//! Passo 1 da importação de extratos/faturas: parsing com detecção automática e gravação
//! da prévia em `import_batches` / `import_rows` sem alterar contas nem movimentações.

use std::collections::{BTreeMap, HashMap, HashSet};

use importers::statements::{BalanceInfo, ParsedMovement, StatementCycle, StatementFormat, detect_and_parse};
use laravel::db;
use laravel::model::{create, update};
use laravel::str;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    SuggestedAccount, dedupe_key_for_account, find_matching_account, find_movement_by_dedupe_key, get_owner_name,
    is_definitely_internal, map_movement_kind, sha256_hex, to_framework_date,
};
use crate::models::{
    BankMovement, BankMovementKind, CreditCardStatement, ImportBatch, ImportKind, ImportRow, ImportStatus,
    MovementSource, RowAction,
};
use crate::services::pluggy::matching::{PluggyCandidate, find_cross_source_match};

pub struct StatementUpload<'a> {
    pub file_name: &'a str,
    pub bytes: &'a [u8],
}

#[derive(Default)]
pub struct PreviewOptions {
    pub account_id: Option<i64>,
    pub owner_name: Option<String>,
    pub actor: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredMovementCandidate {
    pub posted_on: String,
    pub amount: String,
    pub currency: String,
    pub original_amount: Option<String>,
    pub original_currency: Option<String>,
    pub fx_rate: Option<String>,
    pub kind: BankMovementKind,
    pub external_id: Option<String>,
    pub description_original: String,
    pub description_normalized: String,
    pub category: Option<String>,
    pub installment_number: Option<i16>,
    pub installment_total: Option<i16>,
    pub counterparty: Option<String>,
    pub is_internal_transfer: bool,
    pub dedupe_seed: String,
    pub content_hash: String,
    pub cycle_month: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatementBatchSummary {
    pub upload_group_id: String,
    pub format: StatementFormat,
    pub format_label: String,
    pub suggested_account: SuggestedAccount,
    pub period_start: Option<String>,
    pub period_end: Option<String>,
    pub statement_cycle: Option<StatementCycle>,
    pub balance_info: Option<BalanceInfo>,
    pub owner_hint: Option<String>,
    pub counts: BTreeMap<String, usize>,
    pub internal_transfers: usize,
    pub already_confirmed: bool,
    pub warnings: Vec<String>,
    pub balance_check: Option<BalanceCheckPreview>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BalanceCheckPreview {
    pub as_of_date: String,
    pub opening_balance: Option<String>,
    pub reported_balance: String,
    pub file_net_sum: String,
    pub computed_balance: String,
    pub difference: String,
}

pub struct PreviewFileOutcome {
    pub batch: ImportBatch,
    pub error: Option<String>,
}

pub struct PreviewGroupResult {
    pub upload_group_id: String,
    pub batches: Vec<ImportBatch>,
    pub failed_files: Vec<(String, String)>,
}

/// Faz a prévia de um ou mais arquivos enviados juntos (ex.: todas as faturas de um ano).
pub async fn preview_files(
    uploads: &[StatementUpload<'_>],
    options: PreviewOptions,
) -> laravel::Result<PreviewGroupResult> {
    let upload_group_id = str::uuid().to_string();

    // Se algum arquivo trouxer o nome do titular (ex.: PDF da fatura) e o usuário não informou,
    // usamos como dica para sinalizar transferências próprias na prévia.
    let mut parsed_files = Vec::new();
    let mut failed_files = Vec::new();
    let mut detected_owner = options.owner_name.clone().filter(|s| !s.trim().is_empty());
    if detected_owner.is_none() {
        detected_owner = get_owner_name().await?;
    }

    for upload in uploads {
        let fname = upload.file_name.to_string();
        let bytes = upload.bytes.to_vec();
        // Parsing (incluindo `pdf-extract`) roda em `spawn_blocking` para não travar o executor assíncrono.
        let parsed_res = tokio::task::spawn_blocking(move || detect_and_parse(&fname, &bytes))
            .await
            .map_err(|e| laravel::Error::msg(format!("Falha interna ao analisar arquivo: {e}")))?;

        match parsed_res {
            Ok(parsed) => {
                if detected_owner.is_none() && parsed.owner_hint.is_some() {
                    detected_owner = parsed.owner_hint.clone();
                }
                parsed_files.push((upload, parsed));
            }
            Err(err) => {
                failed_files.push((upload.file_name.to_string(), err.to_string()));
            }
        }
    }

    // Ordena cronologicamente para que sobreposições marquem o segundo arquivo como duplicado de forma estável.
    parsed_files.sort_by(|(_, a), (_, b)| {
        a.period_start
            .cmp(&b.period_start)
            .then_with(|| a.period_end.cmp(&b.period_end))
            .then_with(|| a.file_name.cmp(&b.file_name))
    });

    let mut seen_in_group: HashSet<String> = HashSet::new();
    let mut matched_pluggy_in_group: HashSet<i64> = HashSet::new();
    let mut batches = Vec::new();

    db::transaction(async |_tx| {
        for (upload, parsed) in &parsed_files {
            let suggested = SuggestedAccount::from_parsed(parsed);
            let matched_account = match find_matching_account(&suggested, options.account_id).await {
                Ok(acc) => acc,
                Err(err) => {
                    failed_files.push((upload.file_name.to_string(), err.to_string()));
                    continue;
                }
            };
            let account_id = matched_account.as_ref().map(|a| a.id);
            let scope = account_id
                .map(|id| id.to_string())
                .unwrap_or_else(|| suggested.scope_key());

            let (pluggy_movements, statement_cycles): (Vec<BankMovement>, HashMap<i64, String>) =
                if let Some(acc_id) = account_id {
                    let opening_key = dedupe_key_for_account(acc_id, "opening_balance");
                    let pmovs = BankMovement::query()
                        .filter(
                            BankMovement::account_id.eq(acc_id)
                                & BankMovement::source.eq(MovementSource::Pluggy)
                                & BankMovement::deleted_at.is_null()
                                & BankMovement::dedupe_key.ne(&opening_key),
                        )
                        .order_by(BankMovement::posted_on)
                        .order_by(BankMovement::id)
                        .get()
                        .await?;
                    let cycles = CreditCardStatement::query()
                        .filter(CreditCardStatement::account_id.eq(acc_id) & CreditCardStatement::deleted_at.is_null())
                        .get()
                        .await?
                        .into_iter()
                        .map(|s| (s.id, s.cycle_month))
                        .collect();
                    (pmovs, cycles)
                } else {
                    (Vec::new(), HashMap::new())
                };

            let file_sha = sha256_hex(upload.bytes);
            let already_confirmed = ImportBatch::query()
                .filter(
                    ImportBatch::file_sha256.eq(&file_sha)
                        & ImportBatch::kind.eq(ImportKind::BankStatement)
                        & ImportBatch::status.eq(ImportStatus::Confirmed),
                )
                .exists()
                .await?;

            let mut batch = create!(ImportBatch {
                kind: ImportKind::BankStatement,
                account_id,
                file_name: upload.file_name,
                file_sha256: &file_sha,
                status: ImportStatus::Preview,
                summary: json!({}),
                created_by: &options.actor,
            })
            .await?;

            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            let mut internal_transfers = 0usize;
            let mut file_net_sum = rust_decimal::Decimal::ZERO;

            for entry in &parsed.entries {
                file_net_sum += entry.amount;
                let group_key = sha256_hex(format!("{scope}:{}", entry.dedupe_seed).as_bytes());
                let db_key = account_id.map(|id| dedupe_key_for_account(id, &entry.dedupe_seed));

                let is_internal = is_definitely_internal(
                    entry.transfer_candidate,
                    entry.counterparty.as_deref(),
                    detected_owner.as_deref(),
                );

                let candidate = to_candidate(entry, is_internal, parsed.statement_cycle.as_ref());

                let (action, message, existing_id): (RowAction, Option<String>, Option<i64>) =
                    if !seen_in_group.insert(group_key.clone()) {
                        (
                            RowAction::Duplicate,
                            Some("Duplicado de outro arquivo neste envio (período sobreposto).".to_string()),
                            None,
                        )
                    } else if let Some(ref key) = db_key
                        && let Some(existing) = find_movement_by_dedupe_key(key).await?
                    {
                        if existing.deleted_at.is_some() {
                            (
                                RowAction::Duplicate,
                                Some("Excluído anteriormente à mão; não será recriado.".to_string()),
                                Some(existing.id),
                            )
                        } else if existing.content_hash.as_deref() == Some(entry.content_hash.as_str()) {
                            (RowAction::Duplicate, None, Some(existing.id))
                        } else {
                            (
                                RowAction::Changed,
                                Some("Movimentação existente com metadados atualizados.".to_string()),
                                Some(existing.id),
                            )
                        }
                    } else if !pluggy_movements.is_empty()
                        && let Ok(posted_on) = to_framework_date(entry.posted_on)
                        && let Some((matched_pg, _)) = find_cross_source_match(
                            &PluggyCandidate {
                                external_id: entry.external_id.as_deref().unwrap_or(""),
                                provider_id: None,
                                posted_on,
                                amount: entry.amount.normalize(),
                                kind: candidate.kind,
                                description_original: &candidate.description_original,
                                description_normalized: &candidate.description_normalized,
                                counterparty: candidate.counterparty.as_deref(),
                                installment_number: candidate.installment_number,
                                installment_total: candidate.installment_total,
                                cycle_month: candidate.cycle_month.as_deref(),
                                is_internal_transfer: candidate.is_internal_transfer,
                            },
                            &pluggy_movements,
                            &statement_cycles,
                            &matched_pluggy_in_group,
                        )
                    {
                        matched_pluggy_in_group.insert(matched_pg.id);
                        (
                            RowAction::Changed,
                            Some("Concilia com lançamento já importado do Pluggy (sem duplicar).".to_string()),
                            Some(matched_pg.id),
                        )
                    } else {
                        (RowAction::New, None, None)
                    };

                if is_internal && action == RowAction::New {
                    internal_transfers += 1;
                }
                *counts.entry(action_key(action).to_string()).or_default() += 1;

                create!(ImportRow {
                    import_batch_id: batch.id,
                    line: entry.line as i32,
                    key_hash: db_key.or(Some(group_key)),
                    content_hash: Some(entry.content_hash.clone()),
                    raw: json!(entry.raw),
                    parsed: Some(json!(candidate)),
                    action,
                    bank_movement_id: existing_id,
                    message,
                })
                .await?;
            }

            let balance_check = parsed.balance_info.as_ref().map(|bal| {
                let expected_base = bal.opening_balance.unwrap_or_default();
                let computed = (expected_base + file_net_sum).normalize();
                let diff = (computed - bal.reported_balance).normalize();
                BalanceCheckPreview {
                    as_of_date: bal.as_of_date.to_string(),
                    opening_balance: bal.opening_balance.map(|v| v.normalize().to_string()),
                    reported_balance: bal.reported_balance.normalize().to_string(),
                    file_net_sum: file_net_sum.normalize().to_string(),
                    computed_balance: computed.to_string(),
                    difference: diff.to_string(),
                }
            });

            let summary = StatementBatchSummary {
                upload_group_id: upload_group_id.clone(),
                format: parsed.format,
                format_label: parsed.format.label().to_string(),
                suggested_account: suggested,
                period_start: parsed.period_start.map(|d| d.to_string()),
                period_end: parsed.period_end.map(|d| d.to_string()),
                statement_cycle: parsed.statement_cycle.clone(),
                balance_info: parsed.balance_info.clone(),
                owner_hint: detected_owner.clone(),
                counts,
                internal_transfers,
                already_confirmed,
                warnings: parsed.warnings.clone(),
                balance_check,
            };

            update!(batch {
                summary: json!(summary)
            })
            .await?;

            batches.push(batch);
        }

        Ok(())
    })
    .await?;

    Ok(PreviewGroupResult {
        upload_group_id,
        batches,
        failed_files,
    })
}

fn to_candidate(entry: &ParsedMovement, is_internal: bool, cycle: Option<&StatementCycle>) -> StoredMovementCandidate {
    let mut kind = map_movement_kind(entry.kind);
    if is_internal && matches!(kind, BankMovementKind::Income | BankMovementKind::Expense) {
        kind = if entry.amount.is_sign_negative() {
            BankMovementKind::TransferOut
        } else {
            BankMovementKind::TransferIn
        };
    }

    let cycle_month = cycle.map(|c| c.cycle_month.clone());

    StoredMovementCandidate {
        posted_on: entry.posted_on.to_string(),
        amount: entry.amount.normalize().to_string(),
        currency: entry.currency.clone(),
        original_amount: entry.original_amount.map(|v| v.normalize().to_string()),
        original_currency: entry.original_currency.clone(),
        fx_rate: entry.fx_rate.map(|v| v.normalize().to_string()),
        kind,
        external_id: entry.external_id.clone(),
        description_original: entry.description_original.clone(),
        description_normalized: entry.description_normalized.clone(),
        category: entry.category.clone(),
        installment_number: entry.installment_number,
        installment_total: entry.installment_total,
        counterparty: entry.counterparty.clone(),
        is_internal_transfer: is_internal,
        dedupe_seed: entry.dedupe_seed.clone(),
        content_hash: entry.content_hash.clone(),
        cycle_month,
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
