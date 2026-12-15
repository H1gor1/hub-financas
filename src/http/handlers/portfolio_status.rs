use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::JobRun;

async fn latest(job: &'static str) -> laravel::Result<Option<JobRun>> {
    JobRun::query()
        .filter(JobRun::job.eq(job))
        .order_by(JobRun::id.desc())
        .first()
        .await
}

pub async fn show() -> laravel::Result<Json<Value>> {
    let quotes = latest("sync_brapi_quotes").await?;
    let okx = latest("sync_okx").await?;

    // Só contagens públicas. Os relatórios incluem identificadores externos e erros de provedores.
    Ok(Json(json!({
        "quotes": quotes.map(|run| json!({
            "id": run.id,
            "status": run.status,
            "saved": run.stats["saved"].as_u64().unwrap_or_default(),
            "failed": run.stats["failed_symbols"].as_object().map_or(0, |items| items.len()),
            "notice": run.stats["notice"].is_string(),
        })),
        "okx": okx.map(|run| json!({
            "id": run.id,
            "status": run.status,
            "skipped": run.stats["status"] == "not_configured",
            "changed": run.stats["inserted"].as_u64().unwrap_or_default() + run.stats["updated"].as_u64().unwrap_or_default(),
            "pending": run.stats["pending_conversion"].as_array().map_or(0, Vec::len),
        })),
    })))
}
