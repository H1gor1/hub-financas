use laravel::db::Json;
use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use super::Origin;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    Brokerage,
    Checking,
    Savings,
    Crypto,
    CreditCard,
    Other,
}

/// Uma conta ou cartão dentro de uma instituição (ex.: "Nubank — conta corrente", "Inter — cartão").
#[model]
pub struct Account {
    pub id: i64,
    pub institution_id: i64,
    pub name: String,
    #[default]
    pub currency: String,
    pub kind: AccountKind,
    pub bank_code: Option<String>,
    pub account_number: Option<String>,
    pub pluggy_account_id: Option<String>,
    pub closing_day: Option<i16>,
    pub due_day: Option<i16>,
    pub credit_limit: Option<Decimal>,
    pub notes: Option<String>,
    /// Fica visível, mas fora do patrimônio total, do histórico e do MCP.
    #[default]
    pub excluded_from_net_worth: bool,
    #[default]
    pub origin: Origin,
    #[default]
    pub manually_edited: bool,
    #[default]
    pub locked_fields: Json<Vec<String>>,
    pub deleted_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}
