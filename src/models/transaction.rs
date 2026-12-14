use laravel::db::Json;
use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

use super::Origin;

/// Tipo de lançamento. Os nomes no banco são os `snake_case` abaixo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum TransactionKind {
    Buy,
    Sell,
    Dividend,
    Jcp,
    FiiIncome,
    Contribution,
    Withdrawal,
    TransferOut,
    TransferIn,
    Fee,
    Split,
    ReverseSplit,
    Bonus,
    BalanceAdjustment,
    Interest,
    InitialBalance,
    PositionAdjustment,
}

/// Uma linha do livro-razão (tabela `transactions`). Posições e lucros são derivados daqui.
#[model]
pub struct Transaction {
    pub id: i64,
    pub account_id: i64,
    pub asset_id: Option<i64>,
    pub kind: TransactionKind,
    pub trade_date: Date,
    pub settlement_date: Option<Date>,
    pub quantity: Option<Decimal>,
    pub unit_price: Option<Decimal>,
    pub gross_amount: Option<Decimal>,
    #[default]
    pub fees: Decimal,
    #[default]
    pub taxes_withheld: Decimal,
    #[default]
    pub currency: String,
    pub fx_rate: Option<Decimal>,
    pub transfer_group_id: Option<Uuid>,
    pub ratio: Option<Decimal>,
    pub import_key_hash: Option<String>,
    pub import_content_hash: Option<String>,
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
