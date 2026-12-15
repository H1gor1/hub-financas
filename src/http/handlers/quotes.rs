use laravel::inertia;
use laravel::prelude::*;
use laravel::validation::{Valid, invalid};

use crate::jobs::SyncBrapiQuotes;
use crate::services::quotes::brapi;

#[laravel::input]
#[validate(anyone)]
pub struct Refresh {
    pub use_reserve: Option<bool>,
}

pub async fn store(Valid(input): Valid<Refresh>) -> laravel::Result<Redirect> {
    let budget = brapi::budget().await?;
    if budget.remaining == 0 {
        invalid!(use_reserve => "A cota da brapi está esgotada.");
    }
    let force = input.use_reserve.unwrap_or(false);
    if budget.remaining <= budget.reserve && !force {
        invalid!(use_reserve => "Confirme o uso da reserva de cota para continuar.");
    }

    SyncBrapiQuotes { force }.dispatch().await?;
    let remaining = brapi::budget().await?.remaining;
    inertia::flash(
        "quotes_refresh",
        format!("Atualização solicitada. Cota restante: {remaining}."),
    )?;
    Ok(Redirect::to("/portfolio"))
}
