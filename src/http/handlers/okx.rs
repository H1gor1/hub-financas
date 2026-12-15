//! Integração OKX (somente leitura): status/conciliação e disparo manual da sincronização.

use laravel::config::Section;
use laravel::prelude::*;
use laravel::validation::ValidRequest;
use serde_json::json;

use crate::config::services::Okx;
use crate::http::actor::Actor;
use crate::jobs::SyncOkx;
use crate::models::{Account, JobRun};
use crate::services::okx::sync::{self, OkxSyncError};
use crate::services::okx::types::{OkxError, sanitize_external_text};

const MAX_HTTP_ERROR_LEN: usize = 200;

#[laravel::query]
pub struct OkxIndexQuery {
    pub live: Option<bool>,
    pub account_id: Option<i64>,
}

#[laravel::input]
#[validate(anyone)]
pub struct TriggerOkxSync {
    #[validate(exists(Account::id))]
    pub account_id: Option<i64>,
}

/// Retorna status da integração OKX, última execução de `sync_okx` e conciliação.
/// Com `?live=true`, consulta saldos ao vivo em modo estritamente somente leitura (sem escrever no banco).
pub async fn index(config: Section<Okx>, Query(query): Query<OkxIndexQuery>) -> laravel::Result<Response> {
    if query.live == Some(true) {
        let secrets = [
            config.api_key.as_deref().unwrap_or_default(),
            config.secret_key.as_deref().unwrap_or_default(),
            config.passphrase.as_deref().unwrap_or_default(),
        ];

        return match sync::reconcile_only(&config, query.account_id).await {
            Ok(reconciliation) => Ok(Json(json!({
                "configured": true,
                "reconciliation": reconciliation,
            }))
            .into_response()),
            Err(OkxSyncError::Okx(OkxError::NotConfigured)) => Ok(Json(json!({
                "configured": false,
                "status": "not_configured",
                "message": "OKX não configurada.",
            }))
            .into_response()),
            Err(OkxSyncError::Okx(OkxError::InvalidBaseUrl(reason))) => Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({
                    "configured": true,
                    "status": "invalid_base_url",
                    "error": sanitize_external_text(&reason, MAX_HTTP_ERROR_LEN, &secrets),
                })),
            )
                .into_response()),
            Err(OkxSyncError::Okx(OkxError::UnsafeKeyPermissions(perm))) => {
                let safe_perm = sanitize_external_text(&perm, 64, &secrets);
                let safe_error = sanitize_external_text(
                    &OkxError::UnsafeKeyPermissions(safe_perm.clone()).to_string(),
                    MAX_HTTP_ERROR_LEN,
                    &secrets,
                );
                Ok((
                    StatusCode::FORBIDDEN,
                    Json(json!({
                        "configured": true,
                        "status": "unsafe_permissions",
                        "perm": safe_perm,
                        "error": safe_error,
                    })),
                )
                    .into_response())
            }
            Err(OkxSyncError::Okx(error)) => Ok((
                StatusCode::BAD_GATEWAY,
                Json(json!({
                    "configured": true,
                    "status": "okx_error",
                    "error": sanitize_external_text(&error.to_string(), MAX_HTTP_ERROR_LEN, &secrets),
                })),
            )
                .into_response()),
            Err(OkxSyncError::AccountNotFound(_)) => Err(laravel::abort(404)),
            Err(OkxSyncError::App(error)) => Err(error),
        };
    }

    let last_run = JobRun::query()
        .filter(JobRun::job.eq("sync_okx"))
        .order_by(JobRun::id.desc())
        .first()
        .await?;
    let reconciliation = last_run
        .as_ref()
        .and_then(|run| run.stats.get("reconciliation"))
        .cloned();

    Ok(Json(json!({
        "configured": config.is_configured(),
        "account_id": config.account_id,
        "last_run": last_run,
        "reconciliation": reconciliation,
    }))
    .into_response())
}

/// Enfileira o job `SyncOkx` sob demanda.
pub async fn store(
    config: Section<Okx>,
    input: ValidRequest<TriggerOkxSync>,
) -> laravel::Result<(StatusCode, Json<serde_json::Value>)> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);

    if let Some(account_id) = form.account_id {
        let active = Account::query()
            .filter(Account::id.eq(account_id) & Account::deleted_at.is_null())
            .exists()
            .await?;
        if !active {
            return Err(laravel::abort(404));
        }
    }

    SyncOkx {
        account_id: form.account_id,
        actor: Some(actor),
    }
    .dispatch()
    .await?;

    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "dispatched": true,
            "configured": config.is_configured(),
        })),
    ))
}
