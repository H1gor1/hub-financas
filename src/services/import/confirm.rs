//! Passo 2: aplicar a prévia confirmada. Tudo numa transação; recálculo despachado depois do commit.

use std::collections::BTreeSet;

use laravel::db;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use serde::Deserialize;

use super::assets;
use super::candidate::Candidate;
use super::classify::changed_fields;
use crate::audit;
use crate::jobs::RecalculatePositions;
use crate::models::{
    B3PositionSnapshot, ImportBatch, ImportKind, ImportRow, ImportStatus, Origin, ReviewStatus, RowAction,
    SnapshotSheet, Transaction,
};

pub async fn confirm(mut batch: ImportBatch, actor: &str) -> laravel::Result<()> {
    if batch.status != ImportStatus::Preview {
        return Ok(());
    }

    let touched_assets = db::transaction(async |tx| {
        audit::set_actor(tx, actor, Origin::ImportB3).await?;
        let rows = ImportRow::query()
            .filter(ImportRow::import_batch_id.eq(batch.id))
            .get()
            .await?;

        let touched = match batch.kind {
            ImportKind::B3Movement => apply_movements(&batch, rows).await?,
            ImportKind::B3Position => {
                save_snapshots(&batch, rows).await?;
                BTreeSet::new()
            }
            ImportKind::Cotahist => BTreeSet::new(),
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

async fn apply_movements(batch: &ImportBatch, rows: Vec<ImportRow>) -> laravel::Result<BTreeSet<i64>> {
    let account_id = batch.account_id.ok_or_else(|| laravel::abort(422))?;
    let mut touched = BTreeSet::new();

    for mut row in rows {
        let candidate: Option<Candidate> = row.parsed.clone().and_then(|value| serde_json::from_value(value).ok());

        match (row.action, candidate) {
            (RowAction::New, Some(candidate)) => {
                let entry = create_transaction(account_id, &row, &candidate, None).await?;
                touched.extend(entry.asset_id);
                update!(row {
                    transaction_id: entry.id
                })
                .await?;
            }
            (RowAction::Changed | RowAction::ManualConflict, Some(candidate)) => {
                if let Some(asset_id) = update_unlocked(&row, &candidate).await? {
                    touched.insert(asset_id);
                }
            }
            (RowAction::Unrecognized | RowAction::Error, _) => {
                update!(row {
                    review_status: ReviewStatus::Pending
                })
                .await?;
            }
            _ => {}
        }
    }
    Ok(touched)
}

/// Cria o lançamento de uma linha. `kind_override` vem da fila de revisão.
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
async fn update_unlocked(row: &ImportRow, candidate: &Candidate) -> laravel::Result<Option<i64>> {
    let Some(key_hash) = &row.key_hash else { return Ok(None) };
    let Some(mut entry) = Transaction::query()
        .filter(Transaction::import_key_hash.eq(key_hash) & Transaction::deleted_at.is_null())
        .first()
        .await?
    else {
        return Ok(None);
    };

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
