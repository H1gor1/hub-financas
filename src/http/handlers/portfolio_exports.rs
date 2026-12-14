//! Download da carteira em planilha (sub-recurso de `portfolio`).

use laravel::http::Download;

use crate::services::{export, portfolio};

pub async fn csv() -> laravel::Result<Download> {
    let holdings = portfolio::holdings().await?;
    Ok(Download::new("carteira.csv", export::csv(&holdings)).content_type("text/csv; charset=utf-8"))
}

pub async fn xlsx() -> laravel::Result<Download> {
    let holdings = portfolio::holdings().await?;
    Ok(Download::new("carteira.xlsx", export::xlsx(&holdings)?))
}
