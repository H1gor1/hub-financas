//! Notícias dos ativos em carteira e páginas de RI acompanhadas.

use laravel::config::Section;
use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::config::services::Firecrawl;
use crate::models::{Asset, AssetItem, NewsSource};
use crate::services::news;

#[laravel::query]
pub struct NewsFilters {
    pub asset: Option<i64>,
}

pub async fn index(config: Section<Firecrawl>, Query(filters): Query<NewsFilters>) -> laravel::Result<Page> {
    let items = news::latest(filters.asset, 60).await?;
    let sources = NewsSource::query().order_by(NewsSource::label).get().await?;
    let mut mentioned = db::query!("SELECT DISTINCT asset_id FROM news_items WHERE asset_id IS NOT NULL")
        .select()
        .await?
        .iter()
        .map(|row| row.try_get::<i64>("asset_id"))
        .collect::<Result<Vec<_>, _>>()?;
    mentioned.extend(sources.iter().filter_map(|source| source.asset_id));
    let assets: Vec<AssetItem> = Asset::query()
        .filter(Asset::id.is_in(mentioned) & Asset::deleted_at.is_null())
        .order_by(Asset::symbol)
        .get()
        .await?
        .into_iter()
        .map(AssetItem::from)
        .collect();
    let options: Vec<AssetItem> = Asset::query()
        .filter(Asset::deleted_at.is_null())
        .order_by(Asset::symbol)
        .get()
        .await?
        .into_iter()
        .map(AssetItem::from)
        .collect();

    Ok(inertia::render(
        "News/Index",
        props! {
            items,
            assets,
            options,
            sources,
            selected => filters.asset,
            configured => config.url().is_some(),
            last_run => news::last_run().await?,
        },
    ))
}
