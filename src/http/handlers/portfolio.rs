//! Carteira: posição atual de cada ativo e o resultado em relação ao custo.

use laravel::inertia::{self, Page, props};

use crate::services::{portfolio, quotes::brapi};

pub async fn index() -> laravel::Result<Page> {
    let holdings = portfolio::holdings().await?;
    let summary = portfolio::summarize(&holdings);

    let quote_budget = brapi::budget().await?;

    Ok(inertia::render(
        "Portfolio/Index",
        props! { holdings, summary, quote_budget },
    ))
}
