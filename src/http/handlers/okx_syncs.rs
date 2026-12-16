use laravel::config::Section;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::time::SignedDuration;
use laravel::validation::{ValidRequest, invalid};
use serde_json::{Value, json};

use crate::config::services::Okx;
use crate::http::actor::Actor;
use crate::jobs::SyncOkx;
use crate::models::{Account, JobRun, JobStatus};

#[laravel::input]
#[validate(anyone)]
pub struct TriggerOkxSync {
    #[validate(exists(Account::id))]
    pub account_id: Option<i64>,
}

pub async fn store(input: ValidRequest<TriggerOkxSync>) -> laravel::Result<Redirect> {
    if !dispatch(input).await? {
        invalid!(sync => "Já existe uma sincronização solicitada. Tente novamente em instantes.");
    }
    Ok(Redirect::to("/portfolio"))
}

pub async fn store_json(
    config: Section<Okx>,
    input: ValidRequest<TriggerOkxSync>,
) -> laravel::Result<(StatusCode, Json<Value>)> {
    if !dispatch(input).await? {
        return Err(laravel::abort(429));
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "dispatched": true,
            "configured": config.is_configured(),
        })),
    ))
}

async fn dispatch(input: ValidRequest<TriggerOkxSync>) -> laravel::Result<bool> {
    let (form, request) = input.into_parts();
    if let Some(account_id) = form.account_id {
        let active = Account::query()
            .filter(Account::id.eq(account_id) & Account::deleted_at.is_null())
            .exists()
            .await?;
        if !active {
            return Err(laravel::abort(404));
        }
    }

    let recent = laravel::now().timestamp().checked_sub(SignedDuration::from_secs(60))?;
    let running = JobRun::query()
        .filter(JobRun::job.eq("sync_okx") & JobRun::status.eq(JobStatus::Running) & JobRun::started_at.gt(recent))
        .exists()
        .await?;
    let key = "patrimonio:dispatch_okx_sync";
    if running || rate_limit::attempt(key, Limit::per_minute(1)).await?.is_err() {
        return Ok(false);
    }

    let Actor(actor) = Actor::from_request(&request);
    let result = SyncOkx {
        account_id: form.account_id,
        actor: Some(actor),
    }
    .dispatch()
    .await;
    if let Err(error) = result {
        rate_limit::clear(key).await?;
        return Err(error);
    }
    Ok(true)
}
