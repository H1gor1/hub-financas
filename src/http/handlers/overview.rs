use laravel::inertia::{self, Page, props};

use crate::services::{overview, portfolio};

pub async fn index() -> laravel::Result<Page> {
    let mut holdings = portfolio::holdings().await?;
    let summary = portfolio::summarize(&holdings);
    let (accounts, assets) = overview::choices().await?;
    let balances = overview::cash(&accounts).await?;
    let excluded_investments = overview::excluded_investments(&accounts).await?;
    let invested = (summary.market_value.clone() - excluded_investments.clone()).normalized();
    let total = (invested.clone() + balances.net()).normalized();
    let set_aside = (balances.set_aside.clone() + excluded_investments).normalized();
    let cash = balances.accounts;
    let card_debt = balances.cards;
    holdings.sort_by(|a, b| b.market_value.cmp(&a.market_value));
    holdings.truncate(4);
    let history = overview::history().await?;
    let transactions = overview::transactions(4).await?;
    let today = laravel::now().in_tz("America/Sao_Paulo")?.date();

    Ok(inertia::render(
        "Overview",
        props! {
            total, invested, cash, card_debt, set_aside, holdings, transactions, accounts, assets, today,
            history => history.points, prices => history.prices,
            unpriced_cost => summary.unpriced_cost
        },
    ))
}
