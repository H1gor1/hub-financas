use app::models::{
    Account, AccountKind, Asset, AssetClass, B3PositionSnapshot, ImportBatch, ImportKind, Institution, InstitutionKind,
    SnapshotSheet,
};
use app::testing::via_proxy;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::civil::date;

#[laravel::test]
async fn empty_overview_does_not_invent_history(app: Application) {
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Overview")
        .equals("total", "0")
        .equals("history", json!([]))
        .equals("transactions", json!([]));
}

#[laravel::test]
async fn overview_uses_only_prices_known_by_each_day_and_lists_four_latest_entries(app: Application) {
    let bank = create!(Institution {
        name: "Exemplo",
        kind: InstitutionKind::Bank
    })
    .await
    .unwrap();
    let account = create!(Account {
        name: "Conta",
        institution_id: bank.id,
        kind: AccountKind::Checking
    })
    .await
    .unwrap();
    let asset = create!(Asset {
        symbol: "EXMP3",
        name: "Exemplo",
        class: AssetClass::Stock
    })
    .await
    .unwrap();
    via_proxy(app.post("/transactions")).json(json!({
        "kind":"buy", "account_id":account.id, "asset_id":asset.id, "quantity":"10", "unit_price":"5","trade_date":"2026-01-01"
    })).await.assert_redirect();
    for (day, kind, amount) in [
        ("02", "contribution", "100"),
        ("04", "withdrawal", "10"),
        ("05", "balance_adjustment", "-5"),
        ("06", "contribution", "1"),
    ] {
        via_proxy(app.post("/transactions"))
            .json(json!({
                "account_id":account.id,"kind":kind,"gross_amount":amount,"trade_date":format!("2026-01-{day}")
            }))
            .await
            .assert_redirect();
    }
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("total", "86")
        .equals("history.4.value", "136")
        .equals("history.4.estimated", true);
    let batch = create!(ImportBatch {
        kind: ImportKind::B3Position,
        file_name: "exemplo.xlsx",
        file_sha256: "teste",
        created_by: "alice"
    })
    .await
    .unwrap();
    for (day, price) in [(3, 7), (5, 8)] {
        create!(B3PositionSnapshot {
            import_batch_id: batch.id,
            sheet: SnapshotSheet::Stocks,
            code: "EXMP3",
            quantity: Decimal::from(10),
            snapshot_on: date(2026, 1, day),
            close_price: Decimal::from(price)
        })
        .await
        .unwrap();
    }
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Overview")
        .equals("cash", "86")
        .equals("total", "166")
        .equals("history.0.value", "50")
        .equals("history.0.estimated", true)
        .equals("history.1.value", "150")
        .equals("history.2.value", "170")
        .equals("history.3.value", "160")
        .equals("history.4.value", "165")
        .equals("history.5.estimated", false)
        .equals("history.5.value", "166")
        .equals("transactions.0.trade_date", "2026-01-06")
        .equals("transactions.3.trade_date", "2026-01-02")
        .missing("transactions.4");
}
