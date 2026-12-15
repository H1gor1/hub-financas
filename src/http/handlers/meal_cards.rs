use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::validation::ValidRequest;

use crate::audit;
use crate::http::actor::Actor;
use crate::models::{MealCard, MealCardKind, Origin};
use crate::services::meal_cards;

#[laravel::input(fills = MealCard)]
#[validate(anyone)]
pub struct CardDetails {
    #[validate(required, max_length(120))]
    pub name: String,
    #[validate(required, max_length(120))]
    pub issuer: String,
    pub kind: MealCardKind,
    #[validate(required, decimal(0, 2), min_value(0.01), max_value(999999999999.99))]
    pub expected_amount: Decimal,
    #[validate(required, min_value(1), max_value(31))]
    pub recharge_day: i16,
    #[validate(required)]
    pub active: bool,
}

pub async fn index() -> laravel::Result<Response> {
    let first = MealCard::query()
        .order_by(MealCard::active.desc())
        .order_by(MealCard::name)
        .order_by(MealCard::id)
        .first()
        .await?;
    if let Some(card) = first {
        return Ok(Redirect::to(format!("/meal-cards/{}", card.id)).into_response());
    }

    Ok(inertia::render(
        "MealCards/Index",
        props! {
            cards => Vec::<MealCard>::new(),
            card => serde_json::Value::Null,
            summary => serde_json::Value::Null,
            entries => serde_json::Value::Null,
            today => meal_cards::today()?
        },
    )
    .into_response())
}

pub async fn show(meal_card: MealCard) -> laravel::Result<Page> {
    let cards = MealCard::query()
        .order_by(MealCard::active.desc())
        .order_by(MealCard::name)
        .order_by(MealCard::id)
        .get()
        .await?;
    let today = meal_cards::today()?;
    let (summary, entries) = meal_cards::statement(&meal_card, today).await?;
    Ok(inertia::render(
        "MealCards/Index",
        props! { cards, card => meal_card, summary, entries, today },
    ))
}

pub async fn store(input: ValidRequest<CardDetails>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    let card = db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        create!(MealCard { ..form }).await
    })
    .await?;

    Ok(Redirect::to(format!("/meal-cards/{}", card.id)))
}

pub async fn update(mut meal_card: MealCard, input: ValidRequest<CardDetails>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(meal_card { ..form }).await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::to(format!("/meal-cards/{}", meal_card.id)))
}
