//! Ativos (ações, FIIs, ETFs, renda fixa, cripto...).

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::civil::Date;
use laravel::validation::{Sometimes, ValidRequest};
use serde::Serialize;

use crate::actions::manual_edit;
use crate::audit;
use crate::http::actor::Actor;
use crate::models::{Asset, AssetClass, AssetItem, Origin, PriceSource};
use crate::services::portfolio;

#[derive(Serialize)]
struct AssetRow {
    #[serde(flatten)]
    item: AssetItem,
    last_price: Option<Decimal>,
    price_on: Option<Date>,
}

#[laravel::input(fills = Asset)]
#[validate(anyone)]
pub struct NewAsset {
    #[validate(required, max_length(40), unique(Asset::symbol))]
    #[transform(uppercase)]
    pub symbol: String,
    #[validate(required, max_length(160))]
    pub name: String,
    pub class: AssetClass,
    #[validate(required, min_length(3), max_length(3))]
    pub currency: String,
    #[validate(max_length(120))]
    pub sector: Option<String>,
    pub is_financial: bool,
    pub price_source: PriceSource,
}

#[laravel::input(fills = Asset)]
#[validate(anyone)]
pub struct EditAsset {
    #[validate(required, max_length(40), unique(Asset::symbol, ignore = route("asset")))]
    #[transform(uppercase)]
    pub symbol: Sometimes<String>,
    #[validate(required, max_length(160))]
    pub name: Sometimes<String>,
    pub class: Sometimes<AssetClass>,
    #[validate(required, min_length(3), max_length(3))]
    pub currency: Sometimes<String>,
    #[validate(max_length(120))]
    pub sector: Sometimes<Option<String>>,
    pub is_financial: Sometimes<bool>,
    pub price_source: Sometimes<PriceSource>,
}

impl EditAsset {
    fn sent_fields(&self) -> Vec<&'static str> {
        [
            ("symbol", self.symbol.is_missing()),
            ("name", self.name.is_missing()),
            ("class", self.class.is_missing()),
            ("currency", self.currency.is_missing()),
            ("sector", self.sector.is_missing()),
            ("is_financial", self.is_financial.is_missing()),
            ("price_source", self.price_source.is_missing()),
        ]
        .into_iter()
        .filter_map(|(field, missing)| (!missing).then_some(field))
        .collect()
    }
}

pub async fn index() -> laravel::Result<Page> {
    let mut prices = portfolio::latest_prices().await?;
    let assets: Vec<AssetRow> = Asset::query()
        .filter(Asset::deleted_at.is_null())
        .order_by(Asset::symbol)
        .get()
        .await?
        .into_iter()
        .map(|asset| {
            let (last_price, price_on) = prices
                .remove(&asset.id)
                .map_or((None, None), |(price, on_date)| (Some(price), Some(on_date)));
            AssetRow {
                item: AssetItem::from(asset),
                last_price,
                price_on,
            }
        })
        .collect();

    Ok(inertia::render("Assets/Index", props! { assets }))
}

pub async fn store(input: ValidRequest<NewAsset>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        create!(Asset {
            origin: Origin::Manual,
            ..form
        })
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}

pub async fn update(mut asset: Asset, input: ValidRequest<EditAsset>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    if asset.deleted_at.is_some() {
        return Err(laravel::abort(404));
    }
    let symbol_changed = matches!(&form.symbol, Sometimes::Present(next) if next != &asset.symbol);
    let old_logo_path = symbol_changed.then(|| asset.logo_path.clone()).flatten();
    let locked_fields = manual_edit::lock(&asset.locked_fields, &form.sent_fields());

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        if symbol_changed {
            update!(asset {
                manually_edited: true,
                locked_fields,
                logo_path: None,
                logo_source: None,
                logo_fetched_at: None,
                ..form
            })
            .await?;
        } else {
            update!(asset {
                manually_edited: true,
                locked_fields,
                ..form
            })
            .await?;
        }
        Ok(())
    })
    .await?;

    if let Some(path) = old_logo_path
        && let Ok(disk) = laravel::storage::disk(crate::services::logos::LOGO_DISK)
    {
        let _ = disk.delete(&path).await;
    }

    Ok(Redirect::back())
}

pub async fn destroy(mut asset: Asset, request: Request) -> laravel::Result<Redirect> {
    let Actor(actor) = Actor::from_request(&request);

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(asset {
            deleted_at: laravel::now()
        })
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}
