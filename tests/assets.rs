use app::models::{Asset, AssetClass, MarketSource, Price};
use app::testing::via_proxy;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::civil::date;

#[laravel::test]
async fn symbols_are_normalized_before_validation_and_storage(app: Application) {
    let form = json!({
        "symbol": " itsa4 ", "name": "Exemplo", "class": "stock", "currency": "BRL",
        "is_financial": false, "price_source": "brapi"
    });
    via_proxy(app.post("/assets"))
        .json(form.clone())
        .await
        .assert_redirect();
    let asset = Asset::query().first().await.unwrap().unwrap();
    assert_eq!(asset.symbol, "ITSA4");
    via_proxy(app.post("/assets"))
        .json(form)
        .await
        .assert_invalid(&["symbol"]);

    for symbol in [" itsa4 ", " exmp3 "] {
        via_proxy(app.patch(format!("/assets/{}", asset.id)))
            .json(json!({"symbol":symbol}))
            .await
            .assert_redirect();
    }
    let asset = Asset::find(asset.id).await.unwrap().unwrap();
    assert_eq!(asset.symbol, "EXMP3");
    assert_eq!(asset.locked_fields.0, ["symbol"]);
}

#[laravel::test]
async fn assets_index_exposes_latest_price_and_date(app: Application) {
    let priced = create!(Asset {
        symbol: "ITSA4",
        name: "Itaúsa PN",
        class: AssetClass::Stock
    })
    .await
    .unwrap();
    let unpriced = create!(Asset {
        symbol: "SEMC3",
        name: "Sem Cotação ON",
        class: AssetClass::Stock
    })
    .await
    .unwrap();

    create!(Price {
        asset_id: priced.id,
        on_date: date(2026, 12, 10),
        close: "10.50".parse::<Decimal>().unwrap(),
        currency: "BRL",
        source: MarketSource::Brapi,
        fetched_at: laravel::now(),
    })
    .await
    .unwrap();

    let response = via_proxy(app.get("/assets")).await;
    let inertia = response.assert_ok().assert_inertia();
    inertia
        .component("Assets/Index")
        .equals("assets.0.symbol", "ITSA4")
        .equals("assets.0.last_price", "10.5")
        .equals("assets.0.price_on", "2026-12-10")
        .equals("assets.1.symbol", "SEMC3")
        .equals("assets.1.last_price", json!(null))
        .equals("assets.1.price_on", json!(null));
    let _ = unpriced;
}
