use jiff::{SignedDuration, Timestamp};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::http::{self, HeaderMap, Transport};
use crate::{ProviderError, QuoteBar};

pub const BASE_URL: &str = "https://brapi.dev/api";

pub struct BrapiClient<T> {
    pub transport: T,
    pub base_url: String,
    pub token: String,
}

#[derive(Clone, Copy)]
pub enum BrapiRange {
    Recent,
    Initial,
}

#[derive(Debug)]
pub struct BrapiQuote {
    pub currency: String,
    pub market_price: Option<Decimal>,
    pub market_time: Option<Timestamp>,
    pub history: Vec<QuoteBar>,
    pub logo_url: Option<String>,
}

pub struct Attempt {
    pub quote: Result<BrapiQuote, ProviderError>,
    pub window: RateLimitWindow,
    pub retry_at: Option<Timestamp>,
    pub concurrency_limit: Option<u32>,
}

#[derive(Debug)]
pub struct RateLimitWindow {
    pub remaining: Option<i64>,
    pub reset_at: Option<Timestamp>,
}

impl<T: Transport> BrapiClient<T> {
    pub async fn fetch_ticker(
        &self,
        symbol: &str,
        range: BrapiRange,
        now: impl FnOnce() -> Timestamp,
    ) -> Result<Attempt, ProviderError> {
        let mut url = http::endpoint(&self.base_url, &["quote", symbol])?;
        let range = match range {
            BrapiRange::Recent => "5d",
            BrapiRange::Initial => "3mo",
        };
        url.query_pairs_mut()
            .append_pair("range", range)
            .append_pair("interval", "1d");
        let bearer = format!("Bearer {}", self.token);
        let response = self.transport.get(url, &[("authorization", &bearer)]).await?;
        let now = now();
        let window = rate_limit_window(response.headers(), now);
        let retry_at = http::retry_at(response.headers(), now);
        let concurrency_limit =
            http::header(response.headers(), "x-brapi-concurrency-limit").and_then(|value| value.parse().ok());
        let quote = http::status(&response).and_then(|()| decode(&response, symbol));
        Ok(Attempt {
            quote,
            window,
            retry_at,
            concurrency_limit,
        })
    }
}

#[derive(Deserialize)]
struct Payload {
    #[serde(default)]
    results: Vec<RawQuote>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawQuote {
    symbol: String,
    currency: Option<String>,
    #[serde(default, deserialize_with = "http::optional_decimal")]
    regular_market_price: Option<Decimal>,
    regular_market_time: Option<Timestamp>,
    historical_data_price: Option<Vec<RawBar>>,
    #[serde(default, alias = "logourl")]
    logo_url: Option<String>,
}

#[derive(Deserialize)]
struct RawBar {
    date: i64,
    #[serde(default, deserialize_with = "http::optional_decimal")]
    open: Option<Decimal>,
    #[serde(default, deserialize_with = "http::optional_decimal")]
    high: Option<Decimal>,
    #[serde(default, deserialize_with = "http::optional_decimal")]
    low: Option<Decimal>,
    #[serde(default, deserialize_with = "http::optional_decimal")]
    close: Option<Decimal>,
    volume: Option<i64>,
}

fn decode(response: &http::Response<Vec<u8>>, symbol: &str) -> Result<BrapiQuote, ProviderError> {
    let raw = http::json::<Payload>(response)?
        .results
        .into_iter()
        .find(|quote| quote.symbol.eq_ignore_ascii_case(symbol))
        .ok_or(ProviderError::NotFound)?;
    let history = raw
        .historical_data_price
        .unwrap_or_default()
        .into_iter()
        .filter_map(|bar| {
            let close = bar.close.filter(|price| price.is_sign_positive() && !price.is_zero())?;
            let stamp = Timestamp::from_second(bar.date).ok()?;
            Some(QuoteBar {
                on_date: stamp.in_tz("UTC").ok()?.date(),
                open: bar.open,
                high: bar.high,
                low: bar.low,
                close,
                volume: bar.volume,
            })
        })
        .collect::<Vec<_>>();
    let market_price = raw.regular_market_price.filter(|price| *price > Decimal::ZERO);
    if market_price.is_none() && history.is_empty() {
        return Err(ProviderError::Decode("cotação sem preço"));
    }

    let logo_url = raw
        .logo_url
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty());

    Ok(BrapiQuote {
        currency: raw.currency.unwrap_or_else(|| "BRL".into()),
        market_price,
        market_time: raw.regular_market_time,
        history,
        logo_url,
    })
}

fn rate_limit_window(headers: &HeaderMap, now: Timestamp) -> RateLimitWindow {
    let value = |name| http::header(headers, name)?.parse::<i64>().ok().filter(|n| *n >= 0);
    let reset_at = value("ratelimit-reset").and_then(|reset| {
        if reset >= 1_000_000_000 {
            Timestamp::from_second(reset).ok()
        } else {
            now.checked_add(SignedDuration::from_secs(reset)).ok()
        }
    });
    RateLimitWindow {
        remaining: value("ratelimit-remaining"),
        reset_at,
    }
}
