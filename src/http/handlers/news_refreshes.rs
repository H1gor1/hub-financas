//! Botão "Atualizar notícias": enfileira uma rodada, no máximo uma por minuto.

use laravel::config::Section;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::time::SignedDuration;
use laravel::validation::invalid;

use crate::config::services::Firecrawl;
use crate::jobs::SyncNews;
use crate::models::{JobRun, JobStatus};
use crate::services::news::JOB_NAME;

pub async fn store(config: Section<Firecrawl>) -> laravel::Result<Redirect> {
    if config.url().is_none() {
        invalid!(news => "O Firecrawl não está configurado (FIRECRAWL_URL).");
    }
    let recent = laravel::now().timestamp().checked_sub(SignedDuration::from_mins(45))?;
    let running = JobRun::query()
        .filter(JobRun::job.eq(JOB_NAME) & JobRun::status.eq(JobStatus::Running) & JobRun::started_at.gt(recent))
        .exists()
        .await?;
    let key = "patrimonio:dispatch_news_sync";
    if running || rate_limit::attempt(key, Limit::per_minute(1)).await?.is_err() {
        invalid!(news => "Já existe uma atualização de notícias em andamento.");
    }
    if let Err(error) = SyncNews.dispatch().await {
        rate_limit::clear(key).await?;
        return Err(error);
    }
    Ok(Redirect::to("/news"))
}
