//! Saúde das integrações: últimas execuções dos jobs, cotas de API e o Firecrawl do notebook.

use laravel::config::Section;
use laravel::inertia::{self, Page, props};
use serde_json::json;

use crate::config::services::Firecrawl;
use crate::models::{ApiQuota, JobRun};
use crate::services::{news, quotes::brapi};

pub async fn index(config: Section<Firecrawl>) -> laravel::Result<Page> {
    let runs: Vec<_> = JobRun::query()
        .order_by(JobRun::id.desc())
        .limit(30)
        .get()
        .await?
        .into_iter()
        // `stats` traz detalhes de provedor (IDs externos); a tela só precisa do essencial.
        .map(|run| {
            json!({
                "id": run.id,
                "job": run.job,
                "status": run.status,
                "started_at": run.started_at,
                "finished_at": run.finished_at,
                "error": run.error,
            })
        })
        .collect();

    let mut quotas: Vec<ApiQuota> = Vec::new();
    for quota in ApiQuota::query().order_by(ApiQuota::id.desc()).limit(50).get().await? {
        if !quotas.iter().any(|seen| seen.provider == quota.provider) {
            quotas.push(quota);
        }
    }
    quotas.sort_by(|a, b| a.provider.cmp(&b.provider));

    Ok(inertia::render(
        "Status/Index",
        props! {
            runs,
            quotas,
            brapi => brapi::budget().await?,
            firecrawl => json!({
                "configured": config.url().is_some(),
                "last_run": news::last_run().await?,
            }),
        },
    ))
}
