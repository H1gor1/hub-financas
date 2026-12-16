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
    Ok(Json(snapshot().await?))
}

pub(super) async fn snapshot() -> laravel::Result<Value> {
    let quotes = latest("sync_brapi_quotes").await?;
    let okx = latest("sync_okx").await?;

    // Os relatórios incluem identificadores externos e erros de provedores.
    Ok(json!({
        "quotes": quotes.map(|run| json!({
            "id": run.id,
            "status": run.status,
            "progress": run.stats["progress"]["asset"].as_str().and_then(|asset| Some(json!({
                "current": run.stats["progress"]["current"].as_u64()?,
                "total": run.stats["progress"]["total"].as_u64()?,
                "asset": asset,
            }))),
            "saved": run.stats["saved"].as_u64().unwrap_or_default(),
            "failed": run.stats["failed_symbols"].as_object().map_or(0, |items| items.len()),
            "notice": match run.stats["notice"].as_str() {
                Some("brapi não configurado") => Some("brapi não configurada"),
                Some("Cota mensal esgotada") => Some("Cota mensal esgotada"),
                Some("Reserva mensal atingida") => Some("Reserva mensal atingida"),
                Some("Já existe uma atualização da brapi em andamento") => Some("Outra atualização já está em andamento"),
                Some(_) => Some("O provedor interrompeu a atualização"),
                None => None,
            },
        })),
        "okx": okx.map(|run| json!({
            "id": run.id,
            "status": run.status,
            "skipped": run.stats["status"] == "not_configured",
            "changed": run.stats["inserted"].as_u64().unwrap_or_default() + run.stats["updated"].as_u64().unwrap_or_default(),
            "pending": run.stats["pending_conversion"].as_array().map_or(0, Vec::len),
        })),
    }))
}
