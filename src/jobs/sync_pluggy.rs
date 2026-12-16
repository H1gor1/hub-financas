use laravel::config::Section;
use laravel::model::{create, update};
use laravel::queue::{Queueable, job};
use serde_json::json;

use crate::config::services::Pluggy;
use crate::models::{JobRun, JobStatus};
use crate::services::okx::types::sanitize_external_text;
use crate::services::pluggy::sync::{self, PluggySyncError};

const MAX_JOB_ERROR_LEN: usize = 240;

/// Sincroniza contas, faturas e transações dos itens Pluggy cadastrados para o modelo de extratos.
#[derive(Clone, Debug, Default, Queueable)]
pub struct SyncPluggy {
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub actor: Option<String>,
}

#[job(name = "pluggy.sync")]
impl SyncPluggy {
    async fn handle(self, config: Section<Pluggy>) -> laravel::Result<()> {
        let mut run = create!(JobRun { job: "sync_pluggy" }).await?;

        if !config.is_configured() {
            update!(run {
                status: JobStatus::Succeeded,
                finished_at: laravel::now(),
                stats: json!({
                    "status": "not_configured",
                    "message": "não configurado: defina PLUGGY_CLIENT_ID e PLUGGY_CLIENT_SECRET."
                }),
            })
            .await?;
            return Ok(());
        }

        let actor = self.actor.as_deref().unwrap_or("sync_pluggy");

        match sync::run(&config, self.item_id.as_deref(), actor).await {
            Ok(report) => {
                update!(run {
                    status: JobStatus::Succeeded,
                    finished_at: laravel::now(),
                    stats: serde_json::to_value(report)?,
                })
                .await?;
            }
            Err(PluggySyncError::NotConfigured) => {
                update!(run {
                    status: JobStatus::Succeeded,
                    finished_at: laravel::now(),
                    stats: json!({ "status": "not_configured" }),
                })
                .await?;
            }
            Err(PluggySyncError::ItemNotFound(item_id)) => {
                let message = format!("item Pluggy não encontrado: {item_id}");
                update!(run {
                    status: JobStatus::Failed,
                    finished_at: laravel::now(),
                    error: message,
                    stats: json!({ "status": "item_not_found", "item_id": item_id }),
                })
                .await?;
            }
            Err(PluggySyncError::Provider(err)) => {
                let safe = sanitize_external_text(&err.to_string(), MAX_JOB_ERROR_LEN, &[]);
                tracing::warn!(error = %safe, "Sincronização Pluggy falhou na API externa");
                update!(run {
                    status: JobStatus::Failed,
                    finished_at: laravel::now(),
                    error: safe,
                    stats: json!({ "status": "provider_error" }),
                })
                .await?;
            }
            Err(PluggySyncError::App(failure)) => {
                let safe = sanitize_external_text(&failure.to_string(), MAX_JOB_ERROR_LEN, &[]);
                update!(run {
                    status: JobStatus::Failed,
                    finished_at: laravel::now(),
                    error: safe,
                })
                .await?;
                return Err(failure);
            }
        }

        Ok(())
    }
}
