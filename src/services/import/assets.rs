//! Acha o ativo pelo código de negociação; se não existir, cadastra com a classe mais provável.

use laravel::db;
use laravel::model::{create, update};

use crate::models::{Asset, AssetClass, Origin, PriceSource};

pub async fn find_or_create(ticker: &str) -> laravel::Result<Asset> {
    let ticker = ticker.trim().to_uppercase();
    if let Some(mut asset) = Asset::query()
        .filter(db::raw!("upper(symbol) = {ticker}"))
        .first()
        .await?
    {
        if asset.deleted_at.is_some() {
            update!(asset { deleted_at: None }).await?;
        }
        return Ok(asset);
    }

    create!(Asset {
        symbol: &ticker,
        name: &ticker,
        class: guess_class(&ticker),
        price_source: PriceSource::Brapi,
        origin: Origin::ImportB3,
    })
    .await
}

/// Palpite pelo final do código (o usuário corrige na tela de ativos, e a correção fica travada).
fn guess_class(ticker: &str) -> AssetClass {
    let digits: String = ticker.chars().skip_while(|c| c.is_ascii_alphabetic()).collect();
    match digits.as_str() {
        "11" => AssetClass::Fii,
        "32" | "33" | "34" | "35" | "39" => AssetClass::Bdr,
        "3" | "4" | "5" | "6" | "7" | "8" => AssetClass::Stock,
        _ => AssetClass::Other,
    }
}
