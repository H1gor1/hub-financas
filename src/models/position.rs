//! Tabelas derivadas do livro-razão: recalculadas pelo job, nunca editadas.

use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::time::Timestamp;
use laravel::time::civil::Date;

/// Posição após uma data com evento. `account_id` nulo = consolidado no CPF.
#[model(table = "positions_daily")]
pub struct PositionDaily {
    pub id: i64,
    pub asset_id: i64,
    pub account_id: Option<i64>,
    pub on_date: Date,
    pub quantity: Decimal,
    pub total_cost: Decimal,
    pub avg_price: Decimal,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

/// Resultado de uma venda (base do IR).
#[model]
pub struct RealizedGain {
    pub id: i64,
    pub transaction_id: i64,
    pub asset_id: i64,
    pub sold_on: Date,
    pub quantity: Decimal,
    pub net_proceeds: Decimal,
    pub cost: Decimal,
    pub result: Decimal,
    pub tax_category: Option<String>,
    #[default]
    pub is_day_trade: bool,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}
