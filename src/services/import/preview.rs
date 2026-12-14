//! Passo 1: ler a planilha e gravar a prévia. Nenhum lançamento é criado ou alterado aqui.

use std::collections::BTreeMap;

use importers::b3::{PositionSheet, parse_movements, parse_positions};
use importers::{ImportError, RowError};
use laravel::db;
use laravel::model::create;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::candidate::Candidate;
use super::classify::{Decision, classify};
use crate::models::{ImportBatch, ImportKind, ImportRow, ImportStatus, Transaction};

/// Arquivo enviado pelo usuário, já lido em memória.
pub struct Upload<'a> {
    pub file_name: &'a str,
    pub bytes: &'a [u8],
    pub actor: &'a str,
}

pub async fn movements(upload: Upload<'_>, account_id: i64) -> laravel::Result<Result<ImportBatch, ImportError>> {
    let rows = match parse_movements(upload.bytes) {
        Ok(rows) => rows,
        Err(error) => return Ok(Err(error)),
    };

    db::transaction(async |_tx| {
        let batch = new_batch(&upload, ImportKind::B3Movement, Some(account_id), json!({})).await?;
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();

        for row in rows {
            let (decision, parsed) = match &row.result {
                Ok(movement) => {
                    let candidate = Candidate::from_movement(movement);
                    let existing = find_by_key(&row.key_hash).await?;
                    (
                        classify(&candidate, &row.content_hash, existing.as_ref()),
                        Some(json!(candidate)),
                    )
                }
                Err(error) => (Decision::Error(describe(error)), None),
            };
            *counts.entry(action_name(&decision)).or_default() += 1;

            create!(ImportRow {
                import_batch_id: batch.id,
                line: row.line as i32,
                key_hash: row.key_hash.clone(),
                content_hash: row.content_hash.clone(),
                raw: json!(row.raw),
                parsed,
                action: decision.action(),
                message: decision.message(),
            })
            .await?;
        }

        let mut batch = batch;
        laravel::model::update!(batch {
            summary: json!({ "counts": counts, "already_confirmed": already_confirmed(&upload).await? })
        })
        .await?;
        Ok(Ok(batch))
    })
    .await
}

pub async fn positions(upload: Upload<'_>) -> laravel::Result<Result<ImportBatch, ImportError>> {
    let file = match parse_positions(upload.bytes) {
        Ok(file) => file,
        Err(error) => return Ok(Err(error)),
    };

    db::transaction(async |_tx| {
        let summary = json!({
            "skipped_totals": file.skipped_totals,
            "ignored_sheets": file.ignored_sheets,
            "already_confirmed": already_confirmed(&upload).await?,
        });
        let batch = new_batch(&upload, ImportKind::B3Position, None, summary).await?;

        for row in file.rows {
            let (action, parsed, message) = match &row.result {
                Ok(position) => (
                    crate::models::RowAction::New,
                    Some(json!({
                        "sheet": sheet_name(&position.sheet),
                        "code": position.code,
                        "quantity": position.qty.normalize().to_string(),
                        "close_price": position.close_price.map(|v| v.normalize().to_string()),
                        "market_value": position.market_value.map(|v| v.normalize().to_string()),
                    })),
                    None,
                ),
                Err(error) => (crate::models::RowAction::Error, None, Some(describe(error))),
            };

            create!(ImportRow {
                import_batch_id: batch.id,
                line: row.line as i32,
                key_hash: row.key_hash.clone(),
                content_hash: row.content_hash.clone(),
                raw: json!(row.raw),
                parsed,
                action,
                message,
            })
            .await?;
        }
        Ok(Ok(batch))
    })
    .await
}

async fn new_batch(
    upload: &Upload<'_>,
    kind: ImportKind,
    account_id: Option<i64>,
    summary: serde_json::Value,
) -> laravel::Result<ImportBatch> {
    create!(ImportBatch {
        kind,
        account_id,
        file_name: upload.file_name,
        file_sha256: sha256(upload.bytes),
        status: ImportStatus::Preview,
        summary,
        created_by: upload.actor,
    })
    .await
}

/// Inclui lançamentos excluídos: o que o usuário apagou à mão não é recriado.
async fn find_by_key(key_hash: &str) -> laravel::Result<Option<Transaction>> {
    Transaction::query()
        .filter(Transaction::import_key_hash.eq(key_hash))
        .order_by(Transaction::deleted_at.desc())
        .first()
        .await
}

/// Mesmo arquivo já confirmado antes: só um aviso na prévia (as linhas viram duplicadas de qualquer forma).
async fn already_confirmed(upload: &Upload<'_>) -> laravel::Result<bool> {
    ImportBatch::query()
        .filter(ImportBatch::file_sha256.eq(sha256(upload.bytes)) & ImportBatch::status.eq(ImportStatus::Confirmed))
        .exists()
        .await
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn action_name(decision: &Decision) -> String {
    serde_json::to_value(decision.action())
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn sheet_name(sheet: &PositionSheet) -> &'static str {
    match sheet {
        PositionSheet::Stocks => "stocks",
        PositionSheet::Etf => "etf",
        PositionSheet::Funds => "funds",
        PositionSheet::FixedIncome => "fixed_income",
    }
}

fn describe(error: &RowError) -> String {
    error.to_string()
}
