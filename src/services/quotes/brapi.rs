use std::time::Duration;

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::{SignedDuration, Timestamp};
use laravel::{cache, db};
use providers::ProviderError;
use providers::brapi::{BASE_URL, BrapiClient, BrapiRange};
use serde::Serialize;
use serde_json::json;

use super::{Http, SyncReport, held_assets, local_date, setting, tracked, write_history, write_intraday};
use crate::config::services::Brapi;
use crate::jobs::FetchAssetLogo;
use crate::models::{ApiQuota, JobRun, JobStatus, MarketSource, Price, PriceSource};
use crate::services::logos;

const FREE_LIMIT: i64 = 1_000;
const DEFAULT_RESERVE: i64 = 200;
const JOB_NAME: &str = "sync_brapi_quotes";
const MAX_WINDOW_WAIT: Duration = Duration::from_secs(60);

#[derive(Serialize)]
pub struct Budget {
    pub remaining: i64,
    pub reserve: i64,
}

pub async fn budget() -> laravel::Result<Budget> {
    let now = laravel::now().timestamp();
    let (cycle, _) = monthly_cycle(now)?;
    let remaining = match monthly_quota(&cycle).await? {
        Some(quota) => remaining(&quota),
        None => FREE_LIMIT - legacy_usage(&cycle).await?,
    };
    let reserve = setting("brapi_monthly_reserve")
        .await?
        .and_then(|value| value.as_i64())
        .unwrap_or(DEFAULT_RESERVE)
        .clamp(0, FREE_LIMIT);
    Ok(Budget { remaining, reserve })
}

pub async fn sync(force: bool) -> laravel::Result<()> {
    let lock = cache::lock("patrimonio:sync_brapi_quotes", 21.minutes())?;
    let result = lock
        .get(async || {
            tracked(JOB_NAME, async |run| {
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
                batch(&client, force, run).await
            })
            .await
        })
        .await?;
    if result.is_none()
        && !JobRun::query()
            .filter(JobRun::job.eq(JOB_NAME) & JobRun::status.eq(JobStatus::Running))
            .exists()
            .await?
    {
        tracked(JOB_NAME, async |_| {
            Ok(SyncReport::notice("Já existe uma atualização da brapi em andamento"))
        })
        .await?;
    }
    Ok(())
}

async fn batch(client: &BrapiClient<Http>, force: bool, run: &mut JobRun) -> laravel::Result<SyncReport> {
    let assets = held_assets(PriceSource::Brapi).await?;
    if assets.is_empty() {
        return Ok(SyncReport::default());
    }

    let mut quota = load_monthly_quota(laravel::now().timestamp()).await?;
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
            if !wait_for_window(&mut quota).await? {
                report.notice = Some("brapi pediu espera antes de novas chamadas".into());
                break 'assets;
            }
            let now = laravel::now().timestamp();
            if quota.reset_at.is_some_and(|reset| reset <= now) {
                quota = load_monthly_quota(now).await?;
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
            if attempt_index == 0 {
                update!(run {
                    stats: json!({
                        "progress": {
                            "current": index + 1,
                            "total": assets.len(),
                            "asset": asset.name,
                        },
                    }),
                })
                .await?;
            }
            // Debita antes da chamada para contar tentativas sem resposta e sobreviver a interrupções.
            debit(&mut quota, available).await?;
            let attempt = client
                .fetch_ticker(&asset.symbol, range, || laravel::now().timestamp())
                .await;
            let quote = match attempt {
                Ok(attempt) => {
                    let now = laravel::now().timestamp();
                    report.concurrency_limit = attempt.concurrency_limit.or(report.concurrency_limit);
                    let window_reset = attempt.window.reset_at.filter(|reset| {
                        attempt.window.remaining == Some(0)
                            && attempt.concurrency_limit.is_none()
                            && Duration::try_from(reset.duration_since(now))
                                .is_ok_and(|delay| !delay.is_zero() && delay <= MAX_WINDOW_WAIT)
                    });
                    if matches!(attempt.quote, Err(ProviderError::RateLimited)) {
                        let retry_at = attempt
                            .retry_at
                            .into_iter()
                            .chain(window_reset)
                            .max()
                            .unwrap_or(now.checked_add(SignedDuration::from_secs(60))?);
                        let retry_at = retry_at.max(now.checked_add(SignedDuration::from_millis(250))?);
                        block(&mut quota, Some(retry_at)).await?;
                        if attempt_index == 0 && remaining(&quota) > reserve && wait_for_window(&mut quota).await? {
                            continue;
                        }
                    } else if let Some(reset) = window_reset {
                        block(&mut quota, Some(reset)).await?;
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

fn monthly_cycle(now: Timestamp) -> laravel::Result<(String, Timestamp)> {
    let day = local_date(now)?;
    let cycle = format!("{:04}-{:02}", day.year(), day.month());
    let reset_at = day
        .last_of_month()
        .tomorrow()?
        .at(0, 0, 0, 0)
        .in_tz("America/Sao_Paulo")?
        .timestamp();
    Ok((cycle, reset_at))
}

async fn monthly_quota(cycle: &str) -> laravel::Result<Option<ApiQuota>> {
    ApiQuota::query()
        .filter(ApiQuota::provider.eq("brapi") & ApiQuota::cycle.eq(cycle))
        .first()
        .await
}

async fn legacy_usage(cycle: &str) -> laravel::Result<i64> {
    // Os ciclos antigos misturavam o limite HTTP com a cota, mas used já contava as tentativas locais.
    let prefix = format!("{cycle}-%");
    let row = db::query!(
        "SELECT COALESCE(SUM(used), 0)::bigint AS used FROM api_quota
         WHERE provider = 'brapi' AND cycle LIKE {prefix}"
    )
    .select()
    .await?;
    Ok(row[0].try_get::<i64>("used")?.clamp(0, FREE_LIMIT))
}

async fn load_monthly_quota(now: Timestamp) -> laravel::Result<ApiQuota> {
    let (cycle, reset_at) = monthly_cycle(now)?;
    if let Some(quota) = monthly_quota(&cycle).await? {
        return Ok(quota);
    }
    let used = legacy_usage(&cycle).await?;
    create!(ApiQuota {
        provider: "brapi",
        cycle,
        used,
        limit_total: FREE_LIMIT,
        remaining: FREE_LIMIT - used,
        reset_at,
    })
    .await
}

fn remaining(quota: &ApiQuota) -> i64 {
    let local = FREE_LIMIT - quota.used.clamp(0, FREE_LIMIT);
    quota.remaining.unwrap_or(local).clamp(0, local)
}

async fn wait_for_window(quota: &mut ApiQuota) -> laravel::Result<bool> {
    let Some(until) = quota.blocked_until else {
        return Ok(true);
    };
    let delay = Duration::try_from(until.duration_since(laravel::now().timestamp())).unwrap_or_default();
    if delay > MAX_WINDOW_WAIT {
        return Ok(false);
    }
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
    block(quota, None).await?;
    Ok(true)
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
