use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

use super::Origin;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MealCardKind {
    Food,
    Meal,
    MultiBenefit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MealEntryKind {
    Recharge,
    Expense,
    Refund,
    Adjustment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MealCategory {
    Grocery,
    Restaurant,
    Bakery,
    Delivery,
    Other,
}

#[model]
pub struct MealCard {
    pub id: i64,
    pub name: String,
    pub issuer: String,
    pub kind: MealCardKind,
    pub expected_amount: Decimal,
    pub recharge_day: i16,
    #[default]
    pub active: bool,
    #[default]
    pub origin: Origin,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[model]
pub struct MealCardEntry {
    pub id: i64,
    pub meal_card_id: i64,
    pub kind: MealEntryKind,
    pub on_date: Date,
    pub delta: Decimal,
    pub merchant: Option<String>,
    pub category: Option<MealCategory>,
    pub notes: Option<String>,
    pub reverses_id: Option<i64>,
    #[default]
    pub origin: Origin,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}
