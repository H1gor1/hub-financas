use app::models::Asset;
use app::testing::via_proxy;
use laravel::testing::prelude::*;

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
