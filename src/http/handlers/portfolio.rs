//! Carteira: posição atual de cada ativo e o resultado em relação ao custo.

use laravel::inertia::{self, Page, props};

use crate::services::{news, overview, portfolio, quotes::brapi};

pub async fn index() -> laravel::Result<Page> {
    let holdings = portfolio::holdings().await?;
    let summary = portfolio::summarize(&holdings);
    let prices = overview::sparklines().await?;
    let quote_budget = brapi::budget().await?;
    let sync_status = super::portfolio_status::snapshot().await?;
    let news = news::latest_by_asset(3).await?;

    Ok(inertia::render(
        "Portfolio/Index",
        props! { holdings, summary, prices, quote_budget, sync_status, news },
    ))
}
