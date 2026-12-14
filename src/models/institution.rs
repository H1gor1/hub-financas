use laravel::db::Json;
use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use super::Origin;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum InstitutionKind {
    Bank,
    BrBroker,
    ForeignBroker,
    Exchange,
    Wallet,
    Other,
}

/// Banco, corretora, exchange ou carteira.
#[model]
pub struct Institution {
    pub id: i64,
    pub name: String,
    pub kind: InstitutionKind,
    #[default]
    pub country: String,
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
