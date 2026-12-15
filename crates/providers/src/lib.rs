pub mod brapi;
pub mod coingecko;
pub mod http;
pub mod ptax;

use jiff::{Timestamp, civil::Date};
use rust_decimal::Decimal;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("credencial recusada")]
    Unauthorized,
    #[error("cota esgotada")]
    QuotaExceeded,
    #[error("limite de requisições atingido")]
    RateLimited,
    #[error("recurso não encontrado")]
    NotFound,
    #[error("HTTP {0}")]
    Http(u16),
    #[error("resposta inválida: {0}")]
    Decode(&'static str),
    #[error("falha de comunicação com o provedor")]
    Transport,
    #[error("endereço do provedor inválido")]
    Url,
}

#[derive(Clone, Debug)]
pub struct QuoteBar {
    pub on_date: Date,
    pub open: Option<Decimal>,
    pub high: Option<Decimal>,
    pub low: Option<Decimal>,
    pub close: Decimal,
    pub volume: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct QuotaSnapshot {
    pub limit: Option<i64>,
    pub remaining: Option<i64>,
    pub reset_at: Option<Timestamp>,
}
