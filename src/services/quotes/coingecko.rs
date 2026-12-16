use std::collections::BTreeMap;
use std::time::Duration;

use laravel::cache;
use laravel::db;
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::Timestamp;
use providers::coingecko::{BASE_URL, BATCH_LIMIT, CoinGeckoClient, default_id, known_name};
use providers::{ProviderError, QuoteBar};
use rust_decimal::Decimal;

use super::{Http, SyncReport, held_assets, setting, tracked, write_history, write_intraday};
use crate::audit;
use crate::config::services::CoinGecko;
use crate::jobs::FetchAssetLogo;
use crate::models::{Asset, AssetClass, MarketSource, Origin, Price, PriceSource};
use crate::services::logos;

pub async fn sync() -> laravel::Result<()> {
    tracked("sync_coingecko_quotes", async |_| {
        adopt_known_coins().await?;
        let Some(client) = configured_client() else {
            return Ok(SyncReport::notice("CoinGecko não configurado"));
        };
        let result = cache::lock("patrimonio:sync_coingecko_quotes", 21.minutes())?
            .get(async || batch(&client).await)
            .await?;
        Ok(result.unwrap_or_else(|| SyncReport::notice("Já existe uma atualização do CoinGecko em andamento")))
    })
    .await
}

pub async fn sync_logos() -> laravel::Result<()> {
    tracked("sync_coingecko_logos", async |_| {
        let Some(client) = configured_client() else {
            return Ok(SyncReport::notice("CoinGecko não configurado"));
        };
        let result = cache::lock("patrimonio:sync_coingecko_logos", 10.minutes())?
            .get(async || batch_logos(&client).await)
            .await?;
        Ok(result.unwrap_or_else(|| SyncReport::notice("Já existe uma busca de logos do CoinGecko em andamento")))
    })
    .await
}

/// Cripto de símbolo conhecido cadastrada sem fonte (ex.: "Outra moeda" antes de a moeda entrar no
/// catálogo) passa a ser cotada pela CoinGecko e ganha o nome de exibição. Devolve quantas mudaram.
pub async fn adopt_known_coins() -> laravel::Result<usize> {
    let unpriced = Asset::query()
        .filter(
            Asset::deleted_at.is_null()
                & Asset::class.eq(AssetClass::Crypto)
                & Asset::price_source.eq(PriceSource::None),
        )
        .get()
        .await?;
    let mut adopted = 0;
    for mut asset in unpriced {
        let Some(known) = known_name(&asset.symbol.to_ascii_uppercase()) else {
            continue;
        };
        let name = if asset.name.eq_ignore_ascii_case(&asset.symbol) {
            known.to_owned()
        } else {
            asset.name.clone()
        };
        db::transaction(async |tx| {
            audit::set_actor(tx, "cotacoes", Origin::System).await?;
            update!(asset {
                price_source: PriceSource::Coingecko,
                name,
            })
            .await
        })
        .await?;
        adopted += 1;
    }
    Ok(adopted)
}

fn configured_client() -> Option<CoinGeckoClient<Http>> {
    let app = laravel::config();
    let config = app.section::<CoinGecko>();
    let api_key = config.api_key.as_ref().filter(|key| !key.trim().is_empty())?;
    Some(CoinGeckoClient {
        transport: Http::new(),
        base_url: config.base_url.clone().unwrap_or_else(|| BASE_URL.into()),
        api_key: api_key.trim().to_owned(),
    })
}

async fn batch_logos(client: &CoinGeckoClient<Http>) -> laravel::Result<SyncReport> {
    let now = laravel::now().timestamp();
    let overrides = setting("coingecko_ids").await?.unwrap_or_default();
    let candidates = Asset::query()
        .filter(
            Asset::deleted_at.is_null()
                & Asset::class.eq(AssetClass::Crypto)
                & Asset::price_source.eq(PriceSource::Coingecko),
        )
        .order_by(Asset::symbol)
        .get()
        .await?;

    let mut groups = BTreeMap::<String, Vec<Asset>>::new();
    let mut report = SyncReport::default();

    for asset in candidates {
        if !logos::needs_refresh(&asset, now) || logos::in_cooldown(&logos::asset_cooldown_key(asset.id)).await {
            continue;
        }
        let symbol = asset.symbol.to_ascii_uppercase();
        let id = overrides
            .get(&symbol)
            .and_then(serde_json::Value::as_str)
            .or_else(|| default_id(&symbol));
        let Some(id) = id.filter(|id| valid_id(id)) else {
            continue;
        };
        if logos::in_cooldown(&logos::coingecko_cooldown_key(id)).await {
            continue;
        }
        groups.entry(id.to_owned()).or_default().push(asset);
    }

    let ids = groups.keys().cloned().collect::<Vec<_>>();
    let mut first_call = true;
    for chunk in ids.chunks(BATCH_LIMIT) {
        pace(&mut first_call).await;
        let images = match client.market_images(chunk).await {
            Ok(images) => images,
            Err(error) => {
                for asset in chunk.iter().flat_map(|id| &groups[id]) {
                    report.failed(&asset.symbol, &error);
                }
                if stops_batch(&error) {
                    report.notice = Some(error.to_string());
                    break;
                }
                continue;
            }
        };
        for id in chunk {
            let assets = &groups[id];
            let Some(url) = images.get(id) else {
                logos::mark_cooldown(&logos::coingecko_cooldown_key(id)).await;
                continue;
            };
            for asset in assets {
                FetchAssetLogo {
                    asset_id: asset.id,
                    url: url.clone(),
                    source: "coingecko".into(),
                }
                .dispatch()
                .await?;
                report.saved += 1;
            }
        }
    }
    Ok(report)
}

async fn batch(client: &CoinGeckoClient<Http>) -> laravel::Result<SyncReport> {
    let overrides = setting("coingecko_ids").await?.unwrap_or_default();
    let mut groups = BTreeMap::<String, Vec<Asset>>::new();
    let mut report = SyncReport::default();

    for asset in held_assets(PriceSource::Coingecko)
        .await?
        .into_iter()
        .filter(|asset| asset.class == AssetClass::Crypto)
    {
        let symbol = asset.symbol.to_ascii_uppercase();
        let id = overrides
            .get(&symbol)
            .and_then(serde_json::Value::as_str)
            .or_else(|| default_id(&symbol));
        match id.filter(|id| valid_id(id)) {
            Some(id) => groups.entry(id.to_owned()).or_default().push(asset),
            None => report.failed(&asset.symbol, "ID CoinGecko não configurado"),
        }
    }

    let ids = groups.keys().cloned().collect::<Vec<_>>();
    let mut first_call = true;
    for chunk in ids.chunks(BATCH_LIMIT) {
        pace(&mut first_call).await;
        let prices = match client.current(chunk).await {
            Ok(prices) => prices,
            Err(error) => {
                for asset in chunk.iter().flat_map(|id| &groups[id]) {
                    report.failed(&asset.symbol, &error);
                }
                if stops_batch(&error) {
                    report.notice = Some(error.to_string());
                    break;
                }
                continue;
            }
        };
        let fetched_at = laravel::now().timestamp();
        let mut stop_backfill = false;
        for id in chunk {
            let assets = &groups[id];
            let Some(price) = prices.get(id) else {
                for asset in assets {
                    report.failed(&asset.symbol, ProviderError::NotFound);
                }
                continue;
            };
            let quote = price
                .brl
                .filter(|price| *price > Decimal::ZERO)
                .map(|price| ("BRL", price))
                .or_else(|| {
                    price
                        .usd
                        .filter(|price| *price > Decimal::ZERO)
                        .map(|price| ("USD", price))
                });
            let Some((currency, amount)) = quote else {
                for asset in assets {
                    report.failed(&asset.symbol, "cotação sem valor em reais ou dólares");
                }
                continue;
            };
            let stamp = price
                .last_updated_at
                .and_then(|seconds| Timestamp::from_second(seconds).ok());
            let day = stamp.unwrap_or(fetched_at).in_tz("UTC")?.date();
            for asset in assets {
                db::transaction(async |_| {
                    let updated =
                        write_intraday(asset.id, MarketSource::Coingecko, currency, amount, stamp, fetched_at).await?;
                    if updated {
                        write_history(
                            asset.id,
                            MarketSource::Coingecko,
                            currency,
                            fetched_at,
                            false,
                            [daily(day, amount)],
                        )
                        .await?;
                    }
                    Ok(())
                })
                .await?;
                report.saved += 1;
            }

            // Um ponto do preço atual não prova que o backfill já ocorreu.
            let mut needs_history = Vec::new();
            for asset in assets {
                let has_history = Price::query()
                    .filter(
                        Price::asset_id.eq(asset.id)
                            & Price::source.eq(MarketSource::Coingecko)
                            & Price::historical.eq(true),
                    )
                    .exists()
                    .await?;
                if !has_history {
                    needs_history.push(asset);
                }
            }
            if needs_history.is_empty() || stop_backfill {
                continue;
            }
            pace(&mut first_call).await;
            match client.history(id).await {
                Ok(history) => {
                    for asset in needs_history {
                        let rows = history
                            .iter()
                            .filter(|(on, _)| **on < day)
                            .map(|(on, price)| daily(*on, *price));
                        db::transaction(async |_| {
                            write_history(asset.id, MarketSource::Coingecko, "BRL", fetched_at, true, rows).await
                        })
                        .await?;
                    }
                }
                Err(error) => {
                    for asset in needs_history {
                        report.failed(&asset.symbol, format!("Histórico: {error}"));
                    }
                    if stops_batch(&error) {
                        report.notice = Some(error.to_string());
                        stop_backfill = true;
                    }
                }
            }
        }
        if stop_backfill {
            break;
        }
    }
    Ok(report)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_')
}

fn stops_batch(error: &ProviderError) -> bool {
    matches!(
        error,
        ProviderError::Unauthorized | ProviderError::QuotaExceeded | ProviderError::RateLimited
    )
}

async fn pace(first_call: &mut bool) {
    if !std::mem::take(first_call) {
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

fn daily(on_date: laravel::time::civil::Date, close: Decimal) -> QuoteBar {
    QuoteBar {
        on_date,
        close,
        open: None,
        high: None,
        low: None,
        volume: None,
    }
}
