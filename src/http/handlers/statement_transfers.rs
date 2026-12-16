//! Dispara o pareamento automático de transferências internas (e opcionalmente atualiza o nome do titular).

use laravel::prelude::*;
use laravel::validation::ValidRequest;

use crate::http::actor::Actor;
use crate::services::statements::{get_owner_name, save_owner_name, transfers};

#[laravel::input]
#[validate(anyone)]
pub struct PairTransfers {
    #[validate(max_length(160))]
    pub owner_name: Option<String>,
}

pub async fn store(input: ValidRequest<PairTransfers>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);

    if let Some(ref name) = form.owner_name
        && !name.trim().is_empty()
    {
        save_owner_name(name).await?;
    }

    let effective_owner = match form.owner_name.filter(|s| !s.trim().is_empty()) {
        Some(name) => Some(name),
        None => get_owner_name().await?,
    };

    transfers::pair_all(&actor, effective_owner.as_deref()).await?;

    Ok(Redirect::back())
}
