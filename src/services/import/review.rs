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

pub async fn resolve(mut row: ImportRow, resolution: Resolution, actor: &str) -> laravel::Result<()> {
    if row.review_status != ReviewStatus::Pending {
        return Ok(());
    }

    let (kind, asset_id) = match resolution {
        Resolution::Ignore => {
            db::transaction(async |tx| {
                audit::set_actor(tx, actor, Origin::Manual).await?;
                update!(row {
                    review_status: ReviewStatus::Ignored
                })
                .await?;
                Ok(())
            })
            .await?;
            return Ok(());
        }
        Resolution::Create { kind, asset_id } => (kind, asset_id),
    };

    let batch = ImportBatch::find_or_fail(row.import_batch_id).await?;
    let account_id = batch.account_id.ok_or_else(|| laravel::abort(422))?;
    let mut candidate: Candidate = row
        .parsed
        .clone()
        .and_then(|value| serde_json::from_value(value).ok())
        .ok_or_else(|| laravel::abort(422))?;
    candidate.kind = Some(kind);

    let entry = db::transaction(async |tx| {
        audit::set_actor(tx, actor, Origin::ImportB3).await?;
        let entry = create_transaction(account_id, &row, &candidate, asset_id).await?;
        update!(row {
            review_status: ReviewStatus::Resolved,
            transaction_id: entry.id
        })
        .await?;
        Ok(entry)
    })
    .await?;

    if let Some(asset_id) = entry.asset_id {
        RecalculatePositions { asset_id }.dispatch().await?;
    }
    Ok(())
}
