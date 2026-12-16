//! Confirmação de um ou mais lotes de extratos/faturas em prévia.

use laravel::prelude::*;

use crate::http::actor::Actor;
use crate::models::{ImportBatch, ImportKind, ImportStatus};
use crate::services::statements::confirm;

pub async fn store(import_batch: ImportBatch, request: Request) -> laravel::Result<Redirect> {
    if import_batch.kind != ImportKind::BankStatement {
        return Err(laravel::abort(404));
    }
    let Actor(actor) = Actor::from_request(&request);
    let primary_id = import_batch.id;

    let group_id = import_batch
        .summary
        .get("upload_group_id")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let batch_ids: Vec<i64> = if let Some(ref gid) = group_id {
        let pending = ImportBatch::query()
            .filter(ImportBatch::kind.eq(ImportKind::BankStatement) & ImportBatch::status.eq(ImportStatus::Preview))
            .order_by(ImportBatch::id)
            .get()
            .await?;
        let ids: Vec<i64> = pending
            .into_iter()
            .filter(|b| b.summary.get("upload_group_id").and_then(|v| v.as_str()) == Some(gid.as_str()))
            .map(|b| b.id)
            .collect();
        if ids.is_empty() { vec![primary_id] } else { ids }
    } else {
        vec![primary_id]
    };

    confirm::confirm_batches(&batch_ids, &actor, None).await?;

    match group_id {
        Some(gid) if batch_ids.len() > 1 => Ok(Redirect::to(format!("/statements/imports/{primary_id}?group={gid}"))),
        _ => Ok(Redirect::to(format!("/statements/imports/{primary_id}"))),
    }
}
