use laravel::inertia::{self, Page, props};

use crate::services::{overview, portfolio};

pub async fn index() -> laravel::Result<Page> {
    let mut holdings = portfolio::holdings().await?;
    let summary = portfolio::summarize(&holdings);
    let (accounts, assets) = overview::choices().await?;
    let cash = overview::cash_total(&accounts).await?;
    let total = (summary.market_value + cash.clone()).normalized();
    holdings.sort_by(|a, b| b.market_value.cmp(&a.market_value));
    holdings.truncate(4);
    let history = overview::history().await?;
    let transactions = overview::transactions(4).await?;
    let today = laravel::now().in_tz("America/Sao_Paulo")?.date();

    Ok(inertia::render(
        "Overview",
        props! {
            total, cash, holdings, transactions, accounts, assets, today,
            history => history.points, prices => history.prices,
            unpriced_cost => summary.unpriced_cost
        },
    ))
}
