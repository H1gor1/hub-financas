use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::civil::Date;
use laravel::validation::{ValidRequest, invalid};
use serde::{Deserialize, Serialize};

use crate::http::actor::Actor;
use crate::models::{MealCard, MealCategory};
use crate::services::meal_cards::{self, Movement};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Recharge,
    Expense,
    Refund,
    Adjustment,
}

#[laravel::input]
#[validate(anyone)]
pub struct NewEntry {
    pub operation: Operation,
    #[validate(decimal(0, 2), min_value(0), max_value(999999999999.99))]
    pub amount: Option<Decimal>,
    pub on_date: Option<Date>,
    #[validate(max_length(120))]
    pub merchant: Option<String>,
    pub category: Option<MealCategory>,
    #[validate(max_length(2000))]
    pub notes: Option<String>,
    pub reverses_id: Option<i64>,
}

pub async fn store(meal_card: MealCard, input: ValidRequest<NewEntry>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    let today = meal_cards::today()?;
    let date = form.on_date.unwrap_or(today);
    if date > today {
        invalid!(on_date => "Informe uma data até hoje.");
    }

    let movement = match form.operation {
        Operation::Recharge => Movement::Recharge(positive_amount(form.amount)?),
        Operation::Expense => {
            let amount = positive_amount(form.amount)?;
            let Some(merchant) = form.merchant.filter(|merchant| !merchant.trim().is_empty()) else {
                invalid!(merchant => "Informe o estabelecimento.");
            };
            let Some(category) = form.category else {
                invalid!(category => "Informe a categoria.");
            };
            Movement::Expense {
                amount,
                merchant,
                category,
            }
        }
        Operation::Refund => {
            let Some(id) = form.reverses_id else {
                invalid!(reverses_id => "Selecione o gasto a estornar.");
            };
            Movement::Refund(id)
        }
        Operation::Adjustment => {
            if date != today {
                invalid!(on_date => "Informe o saldo real de hoje.");
            }
            let Some(amount) = form.amount else {
                invalid!(amount => "Informe o saldo real.");
            };
            Movement::SetBalance(amount)
        }
    };

    meal_cards::record(meal_card.id, movement, date, form.notes, &actor).await?;
    Ok(Redirect::to(format!("/meal-cards/{}", meal_card.id)))
}

fn positive_amount(amount: Option<Decimal>) -> laravel::Result<Decimal> {
    match amount {
        Some(amount) if amount > Decimal::default() => Ok(amount),
        _ => invalid!(amount => "Informe um valor maior que zero."),
    }
}
