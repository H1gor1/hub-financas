//! Disparo manual da sincronização Pluggy (botão "Atualizar" na tela Conexões).

use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::time::SignedDuration;
use laravel::validation::{ValidRequest, invalid};

use crate::http::actor::Actor;
use crate::jobs::SyncPluggy;
use crate::models::{JobRun, JobStatus, PluggyItem};

#[laravel::input]
#[validate(anyone)]
pub struct TriggerPluggySync {
    #[validate(uuid, exists(PluggyItem::item_id))]
    pub item_id: Option<String>,
}

pub async fn store(input: ValidRequest<TriggerPluggySync>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();

    let recent = laravel::now().timestamp().checked_sub(SignedDuration::from_secs(60))?;
    let running = JobRun::query()
        .filter(JobRun::job.eq("sync_pluggy") & JobRun::status.eq(JobStatus::Running) & JobRun::started_at.gt(recent))
        .exists()
        .await?;
    let key = "patrimonio:dispatch_pluggy_sync";
    if running || rate_limit::attempt(key, Limit::per_minute(2)).await?.is_err() {
        invalid!(sync => "Já existe uma sincronização Pluggy em andamento. Tente novamente em instantes.");
    }

    let Actor(actor) = Actor::from_request(&request);
    let result = SyncPluggy {
        item_id: form.item_id,
        actor: Some(actor),
    }
    .dispatch()
    .await;
    if let Err(error) = result {
        rate_limit::clear(key).await?;
        return Err(error);
    }

    Ok(Redirect::to("/connections"))
}
