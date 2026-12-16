pub mod brapi;
pub mod coingecko;
pub mod ptax;

use std::collections::BTreeMap;

use laravel::db::{self, values};
use laravel::http::client;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::{Timestamp, civil::Date};
use providers::http::{Response, Transport, Url};
use providers::{ProviderError, QuoteBar};
use serde::Serialize;
use serde_json::json;

use crate::models::{Asset, JobRun, JobStatus, MarketSource, PriceSource, Setting};

struct Http(client::Client);

impl Http {
    fn new() -> Self {
        Self(client::Client::new().configure_transport(|transport| {
            transport
                .connect_timeout(std::time::Duration::from_secs(10))
                .redirect(client::reqwest::redirect::Policy::none())
        }))
    }
}

impl Transport for Http {
    async fn get(&self, url: Url, headers: &[(&str, &str)]) -> Result<Response<Vec<u8>>, ProviderError> {
        let response = self
            .0
            .get(url.as_str())
            .headers(headers.iter().copied())
            .timeout(20.seconds())
            .await
            .map_err(|_| ProviderError::Transport)?;
        let mut wire = Response::new(response.bytes().to_vec());
        *wire.status_mut() = response.status();
        *wire.headers_mut() = response.headers().clone();
        Ok(wire)
    }
}

#[derive(Default, Serialize)]
struct SyncReport {
    saved: usize,
    failed_symbols: BTreeMap<String, String>,
    notice: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    concurrency_limit: Option<u32>,
}

impl SyncReport {
    fn notice(message: impl Into<String>) -> Self {
        Self {
            notice: Some(message.into()),
            ..Self::default()
        }
    }

    fn failed(&mut self, symbol: &str, error: impl ToString) {
        self.failed_symbols.insert(symbol.to_owned(), error.to_string());
    }
}

async fn tracked(
    name: &'static str,
    work: impl AsyncFnOnce(&mut JobRun) -> laravel::Result<SyncReport>,
) -> laravel::Result<()> {
    let mut run = create!(JobRun { job: name }).await?;
    let (status, error, stats) = match work(&mut run).await {
        Ok(report) => {
            let status = if report.saved == 0 && !report.failed_symbols.is_empty() {
                JobStatus::Failed
            } else {
                JobStatus::Succeeded
            };
            let error = report.notice.clone().or_else(|| {
                (!report.failed_symbols.is_empty()).then(|| "Falha ao atualizar uma ou mais cotações".into())
            });
            (status, error, json!(report))
        }
        Err(error) => {
            update!(run {
                finished_at: laravel::now(),
                status: JobStatus::Failed,
                error: error.to_string(),
            })
            .await?;
            return Err(error);
        }
    };
    update!(run {
        finished_at: laravel::now(),
        status,
        error,
        stats
    })
    .await?;
    Ok(())
}

async fn setting(key: &str) -> laravel::Result<Option<serde_json::Value>> {
    Ok(Setting::query()
        .filter(Setting::key.eq(key))
        .first()
        .await?
        .map(|setting| setting.value))
}

async fn held_assets(source: PriceSource) -> laravel::Result<Vec<Asset>> {
    let today = local_date(laravel::now().timestamp())?;
    let rows = db::query!(
        "SELECT a.id FROM assets a
         JOIN LATERAL (
             SELECT quantity FROM positions_daily
             WHERE asset_id = a.id AND account_id IS NULL AND on_date <= {today}
             ORDER BY on_date DESC LIMIT 1
         ) position ON position.quantity > 0
         WHERE a.deleted_at IS NULL AND a.price_source = {source}"
    )
    .select()
    .await?;
    let ids = rows
        .iter()
        .map(|row| row.try_get::<i64>("id"))
        .collect::<Result<Vec<_>, _>>()?;
    Asset::query()
        .filter(Asset::id.is_in(ids) & Asset::deleted_at.is_null() & Asset::price_source.eq(source))
        .order_by(Asset::symbol)
        .get()
        .await
}

fn decimal(value: rust_decimal::Decimal) -> laravel::Result<Decimal> {
    Ok(value.to_string().parse()?)
}

pub(crate) fn local_date(time: Timestamp) -> laravel::Result<Date> {
    Ok(time.in_tz("America/Sao_Paulo")?.date())
}

async fn write_history(
    asset_id: i64,
    source: MarketSource,
    currency: &str,
    fetched_at: Timestamp,
    historical: bool,
    bars: impl IntoIterator<Item = QuoteBar>,
) -> laravel::Result<()> {
    let bars: BTreeMap<_, _> = bars.into_iter().map(|bar| (bar.on_date, bar)).collect();
    let now = fetched_at;
    for chunk in bars.into_values().collect::<Vec<_>>().chunks(100) {
        let rows = chunk
            .iter()
            .map(|bar| {
                Ok(values! {
                    "asset_id": asset_id, "on_date": bar.on_date, "source": source,
                    "currency": currency, "open": bar.open.map(decimal).transpose()?,
                    "high": bar.high.map(decimal).transpose()?, "low": bar.low.map(decimal).transpose()?,
                    "close": decimal(bar.close)?, "volume": bar.volume, "fetched_at": fetched_at,
                    "historical": historical, "created_at": now, "updated_at": now
                })
            })
            .collect::<laravel::Result<Vec<_>>>()?;
        db::table("prices")
            .upsert(
                rows,
                ["asset_id", "on_date", "source"],
                [
                    "open",
                    "high",
                    "low",
                    "close",
                    "volume",
                    "currency",
                    "fetched_at",
                    "historical",
                    "updated_at",
                ],
            )
            .await?;
    }
    Ok(())
}

async fn write_intraday(
    asset_id: i64,
    source: MarketSource,
    currency: &str,
    price: rust_decimal::Decimal,
    market_time: Option<Timestamp>,
    fetched_at: Timestamp,
) -> laravel::Result<bool> {
    let price = decimal(price)?;
    let result = db::query!(
        "INSERT INTO intraday_quotes
         (asset_id, source, currency, price, market_time, fetched_at, created_at, updated_at)
         VALUES ({asset_id}, {source}, {currency}, {price}, {market_time}, {fetched_at}, {fetched_at}, {fetched_at})
         ON CONFLICT (asset_id) DO UPDATE SET
          source = EXCLUDED.source, currency = EXCLUDED.currency, price = EXCLUDED.price,
          market_time = EXCLUDED.market_time, fetched_at = EXCLUDED.fetched_at, updated_at = EXCLUDED.updated_at
         WHERE COALESCE(intraday_quotes.market_time, intraday_quotes.fetched_at)
            <= COALESCE(EXCLUDED.market_time, EXCLUDED.fetched_at)"
    )
    .statement()
    .await?;
    Ok(result.rows_affected() > 0)
}
