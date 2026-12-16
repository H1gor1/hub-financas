//! Lotes de importação, suas linhas e as fotos da Posição B3.

use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ImportKind {
    B3Position,
    B3Movement,
    Cotahist,
    BankStatement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ImportStatus {
    Preview,
    Confirmed,
    Discarded,
}

#[model]
pub struct ImportBatch {
    pub id: i64,
    pub kind: ImportKind,
    pub account_id: Option<i64>,
    pub file_name: String,
    pub file_sha256: String,
    #[default]
    pub status: ImportStatus,
    #[default]
    pub summary: serde_json::Value,
    pub created_by: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

/// O que a importação decidiu para uma linha da planilha.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum RowAction {
    New,
    Changed,
    Duplicate,
    Unrecognized,
    Error,
    ManualConflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    NotNeeded,
    Pending,
    Resolved,
    Ignored,
}

#[model]
pub struct ImportRow {
    pub id: i64,
    pub import_batch_id: i64,
    pub line: i32,
    pub key_hash: Option<String>,
    pub content_hash: Option<String>,
    pub raw: serde_json::Value,
    pub parsed: Option<serde_json::Value>,
    pub action: RowAction,
    pub transaction_id: Option<i64>,
    pub bank_movement_id: Option<i64>,
    #[default]
    pub review_status: ReviewStatus,
    pub message: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotSheet {
    Stocks,
    Etf,
    Funds,
    FixedIncome,
}

#[model]
pub struct B3PositionSnapshot {
    pub id: i64,
    pub import_batch_id: i64,
    pub snapshot_on: Date,
    pub sheet: SnapshotSheet,
    pub code: String,
    pub quantity: Decimal,
    pub close_price: Option<Decimal>,
    pub market_value: Option<Decimal>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}
