//! Passo 3: fila de revisão. O usuário escolhe o tipo (e o ativo, se faltar) ou ignora a linha.

use laravel::db;
use laravel::model::update;

use super::candidate::Candidate;
use super::confirm::create_transaction;
use crate::audit;
use crate::jobs::RecalculatePositions;
use crate::models::{ImportBatch, ImportRow, Origin, ReviewStatus, TransactionKind};

pub enum Resolution {
    Ignore,
    Create {
        kind: TransactionKind,
        asset_id: Option<i64>,
    },
}

pub async fn resolve(row: ImportRow, resolution: Resolution, actor: &str) -> laravel::Result<()> {
    let touched = db::transaction(async |tx| {
        super::lock_imports(tx).await?;
        let mut row = ImportRow::find_or_fail(row.id).await?;
        if row.review_status != ReviewStatus::Pending {
            return Ok(None);
        }

        let Resolution::Create { kind, asset_id } = resolution else {
            audit::set_actor(tx, actor, Origin::Manual).await?;
            update!(row {
                review_status: ReviewStatus::Ignored
            })
            .await?;
            return Ok(None);
        };

        audit::set_actor(tx, actor, Origin::ImportB3).await?;
        let key = row.key_hash.as_deref().ok_or_else(|| laravel::abort(422))?;
        if let Some(existing) = super::find_by_key(key).await? {
            update!(row {
                review_status: ReviewStatus::Resolved,
                transaction_id: existing.id
            })
            .await?;
            return Ok(None);
        }

        let batch = ImportBatch::find_or_fail(row.import_batch_id).await?;
        let account_id = batch.account_id.ok_or_else(|| laravel::abort(422))?;
        let mut candidate: Candidate = row
            .parsed
            .clone()
            .and_then(|value| serde_json::from_value(value).ok())
            .ok_or_else(|| laravel::abort(422))?;
        candidate.kind = Some(kind);
        let entry = create_transaction(account_id, &row, &candidate, asset_id).await?;
        update!(row {
            review_status: ReviewStatus::Resolved,
            transaction_id: entry.id
        })
        .await?;
        Ok(entry.asset_id)
    })
    .await?;

    if let Some(asset_id) = touched {
        RecalculatePositions { asset_id }.dispatch().await?;
    }
    Ok(())
}
