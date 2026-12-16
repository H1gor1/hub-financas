//! Páginas públicas de RI/comunicados que o Firecrawl relê de tempos em tempos.

use laravel::model::create;
use laravel::prelude::*;
use laravel::validation::{ValidRequest, invalid};
use providers::firecrawl::public_web_url;

use crate::models::{Asset, NewsSource};

#[laravel::input]
#[validate(anyone)]
pub struct SourceDetails {
    #[validate(required, max_length(120))]
    pub label: String,
    #[validate(required, url("https"), max_length(2000))]
    pub url: String,
    #[validate(exists(Asset::id))]
    pub asset_id: Option<i64>,
    #[validate(min_value(6), max_value(168))]
    pub min_interval_hours: Option<i32>,
}

pub async fn store(input: ValidRequest<SourceDetails>) -> laravel::Result<Redirect> {
    let (form, _) = input.into_parts();
    if !public_web_url(&form.url) {
        invalid!(url => "Use o endereço público do site (sem IP nem rede interna).");
    }
    create!(NewsSource {
        label: form.label.trim(),
        url: form.url.trim(),
        asset_id: form.asset_id,
        min_interval_hours: form.min_interval_hours.unwrap_or(12),
    })
    .await?;
    Ok(Redirect::to("/news"))
}

pub async fn destroy(news_source: NewsSource) -> laravel::Result<Redirect> {
    news_source.delete().await?;
    Ok(Redirect::to("/news"))
}
