use laravel::db::{self, values};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::civil::Date;
use providers::ptax::{BASE_URL, PtaxClient};

use super::{Http, SyncReport, decimal, local_date, tracked};
use crate::config::services::Ptax;
use crate::models::FxRate;

pub async fn sync() -> laravel::Result<()> {
    tracked("sync_ptax_rates", async |_| {
        let app = laravel::config();
        let config = app.section::<Ptax>();
        let client = PtaxClient {
            transport: Http::new(),
            base_url: config.base_url.clone().unwrap_or_else(|| BASE_URL.into()),
        };
        let now = laravel::now().timestamp();
        let today = local_date(now)?;
        let latest = FxRate::query()
            .filter(FxRate::base.eq("USD") & FxRate::quote.eq("BRL") & FxRate::on_date.le(today))
            .order_by(FxRate::on_date.desc())
            .first()
            .await?;
        let oldest = today.checked_sub(365.days())?;
        let start = match latest {
            Some(rate) => rate.on_date.checked_sub(7.days())?.max(oldest),
            None => oldest,
        };
        let rates = match client.usd_brl(start, today).await {
            Ok(rates) if !rates.is_empty() => rates,
            other => {
                let mut report = SyncReport::default();
                report.failed(
                    "USD/BRL",
                    other
                        .err()
                        .map_or_else(|| "Nenhum boletim PTAX no período".into(), |error| error.to_string()),
                );
                return Ok(report);
            }
        };
        let rows = rates
            .into_iter()
            .map(|(day, rate)| {
                Ok(values! {
                    "base": "USD", "quote": "BRL", "source": "ptax", "on_date": day, "rate": decimal(rate)?,
                    "fetched_at": now, "created_at": now, "updated_at": now
                })
            })
            .collect::<laravel::Result<Vec<_>>>()?;
        let saved = rows.len();
        db::table("fx_rates")
            .upsert(
                rows,
                ["base", "quote", "on_date", "source"],
                ["rate", "fetched_at", "updated_at"],
            )
            .await?;
        Ok(SyncReport {
            saved,
            ..SyncReport::default()
        })
    })
    .await
}

/// PTAX de venda da data indicada ou do último dia com boletim.
pub async fn usd_brl_on(on_date: Date) -> laravel::Result<Option<Decimal>> {
    Ok(FxRate::query()
        .filter(
            FxRate::base.eq("USD")
                & FxRate::quote.eq("BRL")
                & FxRate::source.eq("ptax")
                & FxRate::on_date.le(on_date)
                & FxRate::rate.gt(Decimal::default()),
        )
        .order_by(FxRate::on_date.desc())
        .first()
        .await?
        .map(|rate| rate.rate))
}
