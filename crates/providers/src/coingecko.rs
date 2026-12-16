use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::ProviderError;
use crate::http::{self, Transport};

pub const BASE_URL: &str = "https://api.coingecko.com/api/v3";
pub const BATCH_LIMIT: usize = 100;

pub struct CoinGeckoClient<T> {
    pub transport: T,
    pub base_url: String,
    pub api_key: String,
}

#[derive(Debug, Deserialize)]
pub struct CoinPrice {
    #[serde(default, deserialize_with = "http::optional_decimal")]
    pub brl: Option<Decimal>,
    #[serde(default, deserialize_with = "http::optional_decimal")]
    pub usd: Option<Decimal>,
    pub last_updated_at: Option<i64>,
}

/// Moedas que a CoinGecko cota sem configuração: símbolo, id na CoinGecko e nome de exibição.
pub const KNOWN_COINS: [(&str, &str, &str); 6] = [
    ("BTC", "bitcoin", "Bitcoin"),
    ("ETH", "ethereum", "Ethereum"),
    ("USDT", "tether", "Tether"),
    ("USDC", "usd-coin", "USD Coin"),
    ("USDG", "global-dollar", "Global Dollar"),
    ("SOL", "solana", "Solana"),
];

pub fn default_id(symbol: &str) -> Option<&'static str> {
    known(symbol).map(|(_, id, _)| id)
}

pub fn known_name(symbol: &str) -> Option<&'static str> {
    known(symbol).map(|(_, _, name)| name)
}

fn known(symbol: &str) -> Option<(&'static str, &'static str, &'static str)> {
    KNOWN_COINS.into_iter().find(|(known, _, _)| *known == symbol)
}

impl<T: Transport> CoinGeckoClient<T> {
    pub async fn current(&self, ids: &[String]) -> Result<BTreeMap<String, CoinPrice>, ProviderError> {
        let mut url = http::endpoint(&self.base_url, &["simple", "price"])?;
        url.query_pairs_mut()
            .append_pair("ids", &ids.join(","))
            .append_pair("vs_currencies", "brl,usd")
            .append_pair("include_last_updated_at", "true");
        let response = self.transport.get(url, &[("x-cg-demo-api-key", &self.api_key)]).await?;
        http::status(&response)?;
        http::json(&response)
    }

    pub async fn history(&self, id: &str) -> Result<BTreeMap<Date, Decimal>, ProviderError> {
        let mut url = http::endpoint(&self.base_url, &["coins", id, "market_chart"])?;
        url.query_pairs_mut()
            .append_pair("vs_currency", "brl")
            .append_pair("days", "365");
        let response = self.transport.get(url, &[("x-cg-demo-api-key", &self.api_key)]).await?;
        http::status(&response)?;
        let chart: Chart = http::json(&response)?;
        let mut prices = chart.prices;
        prices.sort_by_key(|(millis, _)| *millis);
        Ok(prices
            .into_iter()
            .filter_map(|(millis, http::ExactDecimal(close))| {
                let time = Timestamp::from_millisecond(millis).ok()?;
                (close > Decimal::ZERO).then_some((time.in_tz("UTC").ok()?.date(), close))
            })
            .collect())
    }

    pub async fn market_images(&self, ids: &[String]) -> Result<BTreeMap<String, String>, ProviderError> {
        let mut url = http::endpoint(&self.base_url, &["coins", "markets"])?;
        url.query_pairs_mut()
            .append_pair("vs_currency", "brl")
            .append_pair("ids", &ids.join(","))
            .append_pair("per_page", &ids.len().clamp(1, 250).to_string())
            .append_pair("page", "1");
        let response = self.transport.get(url, &[("x-cg-demo-api-key", &self.api_key)]).await?;
        http::status(&response)?;
        let coins: Vec<CoinMarket> = http::json(&response)?;
        Ok(coins
            .into_iter()
            .filter_map(|coin| {
                let image = coin.image?.trim().to_owned();
                (!image.is_empty()).then_some((coin.id, image))
            })
            .collect())
    }
}

#[derive(Deserialize)]
struct CoinMarket {
    id: String,
    image: Option<String>,
}

#[derive(Deserialize)]
struct Chart {
    prices: Vec<(i64, http::ExactDecimal)>,
}
