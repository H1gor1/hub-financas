use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MarketSource {
    Manual,
    Cotahist,
    Brapi,
    Coingecko,
}

#[model]
pub struct Price {
    pub id: i64,
    pub asset_id: i64,
    pub on_date: Date,
    pub open: Option<Decimal>,
    pub high: Option<Decimal>,
    pub low: Option<Decimal>,
    pub close: Decimal,
    pub volume: Option<i64>,
    pub currency: String,
    pub source: MarketSource,
    pub fetched_at: Timestamp,
    #[default]
    pub historical: bool,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[model]
pub struct IntradayQuote {
    pub id: i64,
    pub asset_id: i64,
    pub price: Decimal,
    pub currency: String,
    pub source: MarketSource,
    pub market_time: Option<Timestamp>,
    pub fetched_at: Timestamp,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[model(table = "api_quota")]
pub struct ApiQuota {
    pub id: i64,
    pub provider: String,
    pub cycle: String,
    #[default]
    pub used: i64,
    pub limit_total: Option<i64>,
    pub remaining: Option<i64>,
    pub reset_at: Option<Timestamp>,
    pub blocked_until: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[model]
pub struct FxRate {
    pub id: i64,
    pub base: String,
    pub quote: String,
    pub on_date: Date,
    pub rate: Decimal,
    pub source: String,
    pub fetched_at: Timestamp,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}
