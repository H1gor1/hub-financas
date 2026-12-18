//! Passo 2: aplicar a prévia confirmada. Tudo numa transação; recálculo despachado depois do commit.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use serde::Deserialize;

use super::assets;
use super::candidate::Candidate;
use super::classify::{Decision, changed_fields, classify};
use crate::audit;
use crate::jobs::RecalculatePositions;
use crate::models::{
    B3PositionSnapshot, ImportBatch, ImportKind, ImportRow, ImportStatus, Origin, ReviewStatus, SnapshotSheet,
    Transaction,
};

pub async fn confirm(batch: ImportBatch, actor: &str) -> laravel::Result<()> {
    let touched_assets = db::transaction(async |tx| {
        super::lock_imports(tx).await?;
        let mut batch = ImportBatch::find_or_fail(batch.id).await?;
        if batch.status != ImportStatus::Preview {
            return Ok(BTreeSet::new());
        }
        audit::set_actor(tx, actor, Origin::ImportB3).await?;
        let rows = ImportRow::query()
            .filter(ImportRow::import_batch_id.eq(batch.id))
            .get()
            .await?;

        let touched = match batch.kind {
            ImportKind::B3Movement => apply_movements(&mut batch, rows).await?,
            ImportKind::B3Position => {
                save_snapshots(&batch, rows).await?;
                BTreeSet::new()
            }
            ImportKind::Cotahist | ImportKind::BankStatement => BTreeSet::new(),
        };

        update!(batch {
            status: ImportStatus::Confirmed
        })
        .await?;
        Ok(touched)
    })
    .await?;

    for asset_id in touched_assets {
        RecalculatePositions { asset_id }.dispatch().await?;
    }
    Ok(())
}

async fn apply_movements(batch: &mut ImportBatch, rows: Vec<ImportRow>) -> laravel::Result<BTreeSet<i64>> {
    let account_id = batch.account_id.ok_or_else(|| laravel::abort(422))?;
    let mut touched = BTreeSet::new();

    let mut counts = BTreeMap::<_, usize>::new();
    for mut row in rows {
        let key = row.key_hash.as_deref().ok_or_else(|| laravel::abort(422))?;
        let candidate = row
            .parsed
            .clone()
            .map(serde_json::from_value::<Candidate>)
            .transpose()?;
        let existing = super::find_by_key(key).await?;
        let decision = match &candidate {
            Some(candidate) => classify(
                candidate,
                row.content_hash.as_deref().unwrap_or_default(),
                existing.as_ref(),
            ),
            None => Decision::Error(row.message.clone().unwrap_or_default()),
        };
        let decision = super::check_pending_review(key, decision).await?;
        let mut review_status = ReviewStatus::NotNeeded;
        let mut transaction_id = existing.as_ref().map(|entry| entry.id);
        match (&decision, candidate, existing) {
            (Decision::New, Some(candidate), _) => {
                let entry = create_transaction(account_id, &row, &candidate, None).await?;
                touched.extend(entry.asset_id);
                transaction_id = Some(entry.id);
                settle_old_reviews(key, Some(entry.id)).await?;
            }
            (_, Some(candidate), _) if candidate.informational.is_some() => {
                settle_old_reviews(key, None).await?;
            }
            (Decision::Changed { .. } | Decision::ManualConflict { .. }, Some(candidate), Some(entry)) => {
                touched.extend(update_unlocked(entry, &row, &candidate).await?);
            }
            (Decision::Unrecognized(_) | Decision::Error(_), _, _) => {
                review_status = ReviewStatus::Pending;
            }
            _ => {}
        }
        *counts.entry(decision.action()).or_default() += 1;
        update!(row {
            action: decision.action(),
            message: decision.message(),
            review_status,
            transaction_id
        })
        .await?;
    }
    let mut summary = batch.summary.clone();
    summary["counts"] = serde_json::json!(counts);
    update!(batch { summary }).await?;
    Ok(touched)
}

/// Linhas que uma versão anterior do importador mandou para a revisão e que agora são reconhecidas:
/// saem da fila ligadas ao lançamento criado (ou ignoradas, se a linha só informa).
async fn settle_old_reviews(key: &str, transaction_id: Option<i64>) -> laravel::Result<()> {
    let status = match transaction_id {
        Some(_) => "resolved",
        None => "ignored",
    };
    db::query!(
        "UPDATE import_rows SET review_status = {status}, transaction_id = COALESCE({transaction_id}, transaction_id), \
         updated_at = now() WHERE key_hash = {key} AND review_status = 'pending'"
    )
    .update()
    .await?;
    Ok(())
}

/// A fila de revisão pode informar o ativo quando a planilha não traz o código.
pub(super) async fn create_transaction(
    account_id: i64,
    row: &ImportRow,
    candidate: &Candidate,
    asset_override: Option<i64>,
) -> laravel::Result<Transaction> {
    let kind = candidate.kind.ok_or_else(|| laravel::abort(422))?;
    let asset_id = match (asset_override, &candidate.ticker) {
        (Some(id), _) => id,
        (None, Some(ticker)) => assets::find_or_create(ticker).await?.id,
        (None, None) => return Err(laravel::abort(422)),
    };

    create!(Transaction {
        account_id,
        asset_id,
        kind,
        trade_date: candidate.trade_date.parse::<Date>()?,
        quantity: decimal(&candidate.quantity)?,
        unit_price: decimal(&candidate.unit_price)?,
        gross_amount: decimal(&candidate.gross_amount)?,
        origin: Origin::ImportB3,
        import_key_hash: row.key_hash.clone(),
        import_content_hash: row.content_hash.clone(),
    })
    .await
}

/// Atualiza só os campos que mudaram e que o usuário não editou à mão.
async fn update_unlocked(
    mut entry: Transaction,
    row: &ImportRow,
    candidate: &Candidate,
) -> laravel::Result<Option<i64>> {
    let locked = entry.locked_fields.0.clone();
    for field in changed_fields(candidate, &entry) {
        if locked.iter().any(|l| l == field) {
            continue;
        }
        match field {
            "quantity" => {
                update!(entry {
                    quantity: decimal(&candidate.quantity)?
                })
                .await?
            }
            "unit_price" => {
                update!(entry {
                    unit_price: decimal(&candidate.unit_price)?
                })
                .await?
            }
            "gross_amount" => {
                update!(entry {
                    gross_amount: decimal(&candidate.gross_amount)?
                })
                .await?
            }
            _ => {}
        }
    }
    update!(entry {
        import_content_hash: row.content_hash.clone()
    })
    .await?;
    Ok(entry.asset_id)
}

#[derive(Deserialize)]
struct ParsedPosition {
    sheet: SnapshotSheet,
    code: String,
    quantity: String,
    close_price: Option<String>,
    market_value: Option<String>,
}

async fn save_snapshots(batch: &ImportBatch, rows: Vec<ImportRow>) -> laravel::Result<()> {
    let snapshot_on = laravel::now().in_tz("America/Sao_Paulo")?.date();

    for row in rows {
        let Some(parsed) = row
            .parsed
            .and_then(|value| serde_json::from_value::<ParsedPosition>(value).ok())
        else {
            continue;
        };
        create!(B3PositionSnapshot {
            import_batch_id: batch.id,
            snapshot_on,
            sheet: parsed.sheet,
            code: parsed.code,
            quantity: parsed.quantity.parse::<Decimal>()?,
            close_price: decimal(&parsed.close_price)?,
            market_value: decimal(&parsed.market_value)?,
        })
        .await?;
    }
    Ok(())
}

fn decimal(value: &Option<String>) -> laravel::Result<Option<Decimal>> {
    Ok(match value {
        Some(text) => Some(text.parse::<Decimal>()?),
        None => None,
    })
}
