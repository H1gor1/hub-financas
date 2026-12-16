//! Movimentações bancárias, faturas de cartão de crédito e conferência de saldo.

use laravel::db::Json;
use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

use super::Origin;

/// Canal de origem da movimentação bancária ou de cartão.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MovementSource {
    File,
    Pluggy,
    Manual,
}

/// Natureza da movimentação bancária ou de cartão de crédito.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum BankMovementKind {
    Income,
    Expense,
    TransferIn,
    TransferOut,
    CardPurchase,
    CardPayment,
    CardRefund,
    Iof,
    Fee,
    Interest,
    Adjustment,
}

/// Situação de liquidação da movimentação (Pluggy distingue `PENDING` de `POSTED`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MovementStatus {
    Posted,
    Pending,
}

/// Um ciclo/fatura mensal de cartão de crédito (ligado a uma `Account` com `kind = credit_card`).
#[model]
pub struct CreditCardStatement {
    pub id: i64,
    pub account_id: i64,
    pub cycle_month: String,
    pub external_id: Option<String>,
    pub period_start: Option<Date>,
    pub period_end: Option<Date>,
    pub due_date: Option<Date>,
    pub issued_on: Option<Date>,
    pub reported_total: Option<Decimal>,
    #[default]
    pub computed_total: Decimal,
    #[default]
    pub currency: String,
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

/// Movimentação bancária ou de cartão (extrato OFX/CSV/PDF ou Pluggy).
#[model]
pub struct BankMovement {
    pub id: i64,
    pub account_id: i64,
    pub statement_id: Option<i64>,
    pub import_batch_id: Option<i64>,
    #[default]
    pub source: MovementSource,
    #[default]
    pub status: MovementStatus,
    pub kind: BankMovementKind,
    pub posted_on: Date,
    pub amount: Decimal,
    #[default]
    pub currency: String,
    pub original_amount: Option<Decimal>,
    pub original_currency: Option<String>,
    pub fx_rate: Option<Decimal>,
    pub external_id: Option<String>,
    pub pluggy_transaction_id: Option<String>,
    pub description_original: String,
    pub description_normalized: String,
    pub category: Option<String>,
    pub installment_number: Option<i16>,
    pub installment_total: Option<i16>,
    #[default]
    pub is_internal_transfer: bool,
    pub transfer_group_id: Option<Uuid>,
    pub counterparty: Option<String>,
    pub dedupe_key: String,
    pub content_hash: Option<String>,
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

/// Registro de conferência de saldo (saldo reportado no arquivo/Pluggy × saldo calculado).
#[model]
pub struct StatementBalanceCheck {
    pub id: i64,
    pub account_id: i64,
    pub import_batch_id: Option<i64>,
    #[default]
    pub source: MovementSource,
    pub period_start: Option<Date>,
    pub period_end: Option<Date>,
    pub as_of_date: Date,
    pub opening_balance: Option<Decimal>,
    pub reported_balance: Decimal,
    pub computed_balance: Decimal,
    pub difference: Decimal,
    pub notes: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}
