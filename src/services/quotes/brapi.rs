use std::time::Duration;

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::{SignedDuration, Timestamp};
use laravel::{cache, db};
use providers::brapi::{BASE_URL, BrapiClient, BrapiRange};
use providers::{ProviderError, QuotaSnapshot};
use serde::Serialize;

use super::{Http, SyncReport, held_assets, setting, tracked, write_history, write_intraday};
use crate::config::services::Brapi;
use crate::jobs::FetchAssetLogo;
use crate::models::{ApiQuota, MarketSource, Price, PriceSource};
use crate::services::logos;

const FREE_LIMIT: i64 = 1_000;
const DEFAULT_RESERVE: i64 = 200;

#[derive(Serialize)]
pub struct Budget {
    pub remaining: i64,
    pub reserve: i64,
}

pub async fn budget() -> laravel::Result<Budget> {
    let now = laravel::now().timestamp();
    let remaining = active_quota(now).await?.as_ref().map_or(FREE_LIMIT, remaining);
    let reserve = setting("brapi_monthly_reserve")
        .await?
        .and_then(|value| value.as_i64())
        .unwrap_or(DEFAULT_RESERVE)
        .clamp(0, FREE_LIMIT);
    Ok(Budget { remaining, reserve })
}

pub async fn sync(force: bool) -> laravel::Result<()> {
    tracked("sync_brapi_quotes", async {
        let app = laravel::config();
        let config = app.section::<Brapi>();
        let Some(token) = config.token.as_ref().filter(|token| !token.trim().is_empty()) else {
            return Ok(SyncReport::notice("brapi não configurado"));
        };
        let client = BrapiClient {
            transport: Http::new(),
            base_url: config.base_url.clone().unwrap_or_else(|| BASE_URL.into()),
            token: token.trim().to_owned(),
        };
        let run = cache::lock("patrimonio:sync_brapi_quotes", 21.minutes())?
            .get(async || batch(&client, force).await)
            .await?;
        Ok(run.unwrap_or_else(|| SyncReport::notice("Já existe uma atualização da brapi em andamento")))
    })
    .await
}

async fn batch(client: &BrapiClient<Http>, force: bool) -> laravel::Result<SyncReport> {
    let assets = held_assets(PriceSource::Brapi).await?;
    if assets.is_empty() {
        return Ok(SyncReport::default());
    }

    let now = laravel::now().timestamp();
    let mut quota = match active_quota(now).await? {
        Some(quota) => quota,
        None => {
            create!(ApiQuota {
                provider: "brapi",
                cycle: now.to_string()[..19].to_owned(),
                limit_total: FREE_LIMIT,
                remaining: FREE_LIMIT,
                reset_at: now.checked_add(SignedDuration::from_hours(31 * 24))?,
            })
            .await?
        }
    };
    let reserve = if force { 0 } else { budget().await?.reserve };
    let mut report = SyncReport::default();

    'assets: for (index, asset) in assets.iter().enumerate() {
        let has_history = Price::query()
            .filter(Price::asset_id.eq(asset.id) & Price::source.eq(MarketSource::Brapi))
            .exists()
            .await?;
        let range = if has_history {
            BrapiRange::Recent
        } else {
            BrapiRange::Initial
        };
        if index > 0 {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        for attempt_index in 0..2 {
            let now = laravel::now().timestamp();
            if quota.blocked_until.is_some_and(|until| until > now) {
                report.notice = Some("brapi pediu espera antes de novas chamadas".into());
                break 'assets;
            }
            let available = remaining(&quota);
            if available <= reserve {
                report.notice = Some(
                    if available == 0 {
                        "Cota mensal esgotada"
                    } else {
                        "Reserva mensal atingida"
                    }
                    .into(),
                );
                break 'assets;
            }
            // Debita antes da chamada para contar tentativas sem resposta e sobreviver a interrupções.
            debit(&mut quota, available).await?;
            let attempt = client.fetch_ticker(&asset.symbol, range, now).await;
            let quote = match attempt {
                Ok(attempt) => {
                    update_quota(&mut quota, attempt.quota, now).await?;
                    report.concurrency_limit = attempt.concurrency_limit.or(report.concurrency_limit);
                    if matches!(attempt.quote, Err(ProviderError::RateLimited)) {
                        let retry_at = attempt
                            .retry_at
                            .unwrap_or(now.checked_add(SignedDuration::from_secs(60))?);
                        let delay = Duration::try_from(retry_at.duration_since(now)).unwrap_or_default();
                        if attempt_index == 0 && delay <= Duration::from_secs(5) && remaining(&quota) > reserve {
                            block(&mut quota, Some(retry_at)).await?;
                            tokio::time::sleep(delay.max(Duration::from_millis(250))).await;
                            block(&mut quota, None).await?;
                            continue;
                        }
                        // Sem nova tentativa imediata, respeita o bloqueio para o restante do lote e outros jobs.
                        block(
                            &mut quota,
                            Some(retry_at.max(now.checked_add(SignedDuration::from_secs(1))?)),
                        )
                        .await?;
                    }
                    attempt.quote
                }
                Err(error) => Err(error),
            };

            match quote {
                Ok(quote) => {
                    if !matches!(quote.currency.as_str(), "BRL" | "USD") {
                        report.failed(&asset.symbol, "moeda da cotação não suportada");
                        break;
                    }
                    let logo_url = quote.logo_url;
                    let fetched_at = laravel::now().timestamp();
                    db::transaction(async |_| {
                        write_history(
                            asset.id,
                            MarketSource::Brapi,
                            &quote.currency,
                            fetched_at,
                            true,
                            quote.history,
                        )
                        .await?;
                        if let Some(price) = quote.market_price {
                            write_intraday(
                                asset.id,
                                MarketSource::Brapi,
                                &quote.currency,
                                price,
                                quote.market_time,
                                fetched_at,
                            )
                            .await?;
                        }
                        Ok(())
                    })
                    .await?;
                    if let Some(url) = logo_url
                        && logos::needs_refresh(asset, fetched_at)
                        && !logos::in_cooldown(&logos::asset_cooldown_key(asset.id)).await
                    {
                        FetchAssetLogo {
                            asset_id: asset.id,
                            url,
                            source: "brapi".into(),
                        }
                        .dispatch()
                        .await?;
                    }
                    report.saved += 1;
                }
                Err(error) => {
                    report.failed(&asset.symbol, &error);
                    match error {
                        ProviderError::QuotaExceeded => {
                            update!(quota { remaining: 0 }).await?;
                            report.notice = Some(error.to_string());
                            break 'assets;
                        }
                        ProviderError::Unauthorized | ProviderError::RateLimited => {
                            report.notice = Some(error.to_string());
                            break 'assets;
                        }
                        _ => {}
                    }
                }
            }
            break;
        }
    }
    Ok(report)
}

async fn active_quota(now: Timestamp) -> laravel::Result<Option<ApiQuota>> {
    Ok(ApiQuota::query()
        .filter(ApiQuota::provider.eq("brapi"))
        .order_by(ApiQuota::id.desc())
        .first()
        .await?
        .filter(|quota| quota.reset_at.is_none_or(|reset| reset > now)))
}

fn remaining(quota: &ApiQuota) -> i64 {
    let limit = quota.limit_total.unwrap_or(FREE_LIMIT).clamp(0, FREE_LIMIT);
    let local = (limit - quota.used.clamp(0, limit)).max(0);
    quota.remaining.unwrap_or(local).clamp(0, local)
}

async fn debit(quota: &mut ApiQuota, available: i64) -> laravel::Result<()> {
    let used = quota.used + 1;
    update!(quota {
        used,
        remaining: available - 1
    })
    .await?;
    Ok(())
}

async fn block(quota: &mut ApiQuota, until: Option<Timestamp>) -> laravel::Result<()> {
    update!(quota { blocked_until: until }).await?;
    Ok(())
}

async fn update_quota(quota: &mut ApiQuota, snapshot: QuotaSnapshot, now: Timestamp) -> laravel::Result<()> {
    let limit = snapshot
        .limit
        .or(quota.limit_total)
        .unwrap_or(FREE_LIMIT)
        .clamp(0, FREE_LIMIT);
    let remaining = snapshot
        .remaining
        .unwrap_or_else(|| remaining(quota))
        .clamp(0, (limit - quota.used).max(0));
    let reset_at = snapshot.reset_at.filter(|time| *time > now).or(quota.reset_at);
    update!(quota {
        limit_total: limit,
        remaining,
        reset_at
    })
    .await?;
    Ok(())
}
