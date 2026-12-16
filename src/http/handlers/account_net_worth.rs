//! "Contar no patrimônio" (sub-recurso de `accounts`). Fica fora do PATCH da conta para não
//! marcar a conta como editada à mão: o vínculo e os nomes vindos do Pluggy seguem intactos.

use laravel::db;
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::ValidRequest;

use crate::audit;
use crate::http::actor::Actor;
use crate::models::{Account, Origin};

#[laravel::input]
#[validate(anyone)]
pub struct NetWorthChoice {
    pub excluded_from_net_worth: bool,
}

pub async fn update(mut account: Account, input: ValidRequest<NetWorthChoice>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    if account.deleted_at.is_some() {
        return Err(laravel::abort(404));
    }

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(account {
            excluded_from_net_worth: form.excluded_from_net_worth
        })
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}
