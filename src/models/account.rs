use laravel::db::Json;
use laravel::model::model;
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
    Other,
}

/// Uma conta dentro de uma instituição (ex.: "Inter — investimentos").
#[model]
pub struct Account {
    pub id: i64,
    pub institution_id: i64,
    pub name: String,
    #[default]
    pub currency: String,
    pub kind: AccountKind,
    pub notes: Option<String>,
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
