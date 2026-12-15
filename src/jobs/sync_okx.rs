use laravel::config::Section;
use laravel::model::{create, update};
use laravel::queue::{Queueable, job};
use serde_json::json;

use crate::config::services::Okx;
use crate::models::{JobRun, JobStatus};
use crate::services::okx::sync::{self, OkxSyncError};
use crate::services::okx::types::OkxError;

/// Sincroniza histórico da OKX (somente leitura) e gera relatório de conciliação.
#[derive(Clone, Debug, Default, Queueable)]
pub struct SyncOkx {
    #[serde(default)]
    pub account_id: Option<i64>,
    #[serde(default)]
    pub actor: Option<String>,
}

#[job(name = "okx.sync")]
impl SyncOkx {
    async fn handle(self, config: Section<Okx>) -> laravel::Result<()> {
        let mut run = create!(JobRun { job: "sync_okx" }).await?;

        if !config.is_configured() {
            update!(run {
                status: JobStatus::Succeeded,
                finished_at: laravel::now(),
                stats: json!({
                    "status": "not_configured",
                    "message": "não configurado: defina OKX_API_KEY, OKX_SECRET_KEY e OKX_PASSPHRASE."
                }),
            })
            .await?;
            return Ok(());
        }

        let actor = self.actor.as_deref().unwrap_or("sync_okx");
        match sync::run(&config, self.account_id, actor).await {
            Ok(report) => {
                update!(run {
                    status: JobStatus::Succeeded,
                    finished_at: laravel::now(),
                    stats: serde_json::to_value(report)?,
                })
                .await?;
            }
            Err(OkxSyncError::Okx(okx_error)) => {
                let (status_tag, detail) = classify_okx_error(&okx_error);
                tracing::warn!(status = status_tag, error = %okx_error, "Sincronização OKX encerrada sem importar");
                update!(run {
                    status: JobStatus::Failed,
                    finished_at: laravel::now(),
                    error: okx_error.to_string(),
                    stats: json!({ "status": status_tag, "detail": detail }),
                })
                .await?;
            }
            Err(OkxSyncError::AccountNotFound(account_id)) => {
                let message = format!("conta #{account_id} não encontrada ou excluída");
                update!(run {
                    status: JobStatus::Failed,
                    finished_at: laravel::now(),
                    error: message,
                    stats: json!({ "status": "account_not_found", "account_id": account_id }),
                })
                .await?;
            }
            Err(OkxSyncError::App(failure)) => {
                update!(run {
                    status: JobStatus::Failed,
                    finished_at: laravel::now(),
                    error: failure.to_string(),
                })
                .await?;
                return Err(failure);
            }
        }

        Ok(())
    }
}

fn classify_okx_error(error: &OkxError) -> (&'static str, serde_json::Value) {
    match error {
        OkxError::NotConfigured => ("not_configured", json!(null)),
        OkxError::UnsafeKeyPermissions(perm) => ("unsafe_permissions", json!({ "perm": perm })),
        OkxError::RateLimited { code, .. } => ("rate_limited", json!({ "code": code })),
        OkxError::Blocked { status, code, .. } => ("blocked", json!({ "http_status": status, "code": code })),
        OkxError::ApiError { code, .. } => ("api_error", json!({ "code": code })),
        OkxError::Http(_) => ("http_error", json!(null)),
        OkxError::Decode(_) => ("decode_error", json!(null)),
    }
}
