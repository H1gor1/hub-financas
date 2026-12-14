//! Lançamentos via HTTP + recálculo de preço médio (o job roda na hora: QUEUE_CONNECTION=sync nos testes).

use app::models::{
    Account, AccountKind, Asset, AssetClass, AuditLog, Institution, InstitutionKind, JobRun, PositionDaily, Transaction,
};
use app::testing::via_proxy;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;

#[laravel::test]
async fn editing_past_buy_recalculates_avg(app: Application) {
    let (account, asset) = account_and_asset("A").await;
    post_buy(&app, account.id, asset.id, "2026-01-05", "100", "10", "5").await;
    post_buy(&app, account.id, asset.id, "2026-02-02", "50", "12", "2.5").await;

    // 100 × 10 + 5 = 1005 e 50 × 12 + 2,50 = 602,50 → 150 ações, custo 1607,50, PM 10,7166...
    assert_position(asset.id, "150", "1607.5", "10.71666667").await;

    let first = first_transaction(asset.id).await;
    via_proxy(app.patch(format!("/transactions/{}", first.id)))
        .json(json!({ "unit_price": "11" }))
        .await
        .assert_redirect();

    // A compra antiga agora custa 1105: total 1105 + 602,50 = 1707,50 → PM 11,383333...
    assert_position(asset.id, "150", "1707.5", "11.38333333").await;
}

#[laravel::test]
async fn avg_price_spans_accounts(app: Application) {
    let (account_a, asset) = account_and_asset("A").await;
    let account_b = create!(Account {
        institution_id: account_a.institution_id,
        name: "B",
        kind: AccountKind::Brokerage
    })
    .await
    .unwrap();

    post_buy(&app, account_a.id, asset.id, "2026-01-05", "100", "10", "0").await;
    post_buy(&app, account_b.id, asset.id, "2026-01-06", "100", "20", "0").await;

    assert_position(asset.id, "200", "3000", "15").await;
}

#[laravel::test]
async fn sell_exceeding_sets_ledger_error_and_job_succeeds_partially(app: Application) {
    let (account, asset) = account_and_asset("A").await;
    post_buy(&app, account.id, asset.id, "2026-01-05", "10", "10", "0").await;

    via_proxy(app.post("/transactions"))
        .json(json!({
            "account_id": account.id, "asset_id": asset.id, "kind": "sell",
            "trade_date": "2026-01-10", "quantity": "50", "unit_price": "12",
        }))
        .await
        .assert_redirect();

    let asset = Asset::find(asset.id).await.unwrap().unwrap();
    let error = asset.ledger_error.expect("erro visível no ativo");
    assert!(error.contains("venda de 50 maior que a posição de 10"), "{error}");

    // A posição antes da venda inválida continua gravada...
    assert_position(asset.id, "10", "100", "10").await;

    let last_run = JobRun::query()
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(last_run.status, app::models::JobStatus::Succeeded);
    assert!(last_run.error.is_some());
}

#[laravel::test]
async fn edit_from_grid_sets_locked_field_and_audit(app: Application) {
    let (account, asset) = account_and_asset("A").await;
    post_buy(&app, account.id, asset.id, "2026-01-05", "100", "10", "0").await;
    let entry = first_transaction(asset.id).await;

    via_proxy(app.patch(format!("/transactions/{}", entry.id)))
        .json(json!({ "quantity": "120" }))
        .await
        .assert_redirect();

    let entry = Transaction::find(entry.id).await.unwrap().unwrap();
    assert!(entry.manually_edited);
    assert_eq!(entry.locked_fields.0, ["quantity"]);

    let audited = AuditLog::query()
        .filter(AuditLog::table_name.eq("transactions") & AuditLog::field.eq("quantity"))
        .count()
        .await
        .unwrap();
    assert_eq!(audited, 1);
}

async fn account_and_asset(name: &str) -> (Account, Asset) {
    let broker = create!(Institution {
        name: "Corretora",
        kind: InstitutionKind::BrBroker
    })
    .await
    .unwrap();
    let account = create!(Account {
        institution_id: broker.id,
        name,
        kind: AccountKind::Brokerage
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
    (account, asset)
}

async fn post_buy(app: &Application, account_id: i64, asset_id: i64, date: &str, qty: &str, price: &str, fees: &str) {
    via_proxy(app.post("/transactions"))
        .json(json!({
            "account_id": account_id, "asset_id": asset_id, "kind": "buy",
            "trade_date": date, "quantity": qty, "unit_price": price, "fees": fees,
        }))
        .await
        .assert_redirect();
}

async fn first_transaction(asset_id: i64) -> Transaction {
    Transaction::query()
        .filter(Transaction::asset_id.eq(asset_id))
        .order_by(Transaction::id)
        .first()
        .await
        .unwrap()
        .unwrap()
}

/// Confere a última posição consolidada (conta nula = CPF).
async fn assert_position(asset_id: i64, qty: &str, total_cost: &str, avg_price: &str) {
    let position = PositionDaily::query()
        .filter(PositionDaily::asset_id.eq(asset_id) & PositionDaily::account_id.is_null())
        .order_by(PositionDaily::on_date.desc())
        .first()
        .await
        .unwrap()
        .expect("posição calculada");

    // Compara o valor, não a escala (numeric(20,8) volta como 1607.50000000)...
    let value = |v: &Decimal| v.to_string().parse::<rust_decimal::Decimal>().unwrap();
    let expected = |v: &str| v.parse::<rust_decimal::Decimal>().unwrap();
    assert_eq!(value(&position.quantity), expected(qty));
    assert_eq!(value(&position.total_cost), expected(total_cost));
    assert_eq!(value(&position.avg_price), expected(avg_price));
}

#[laravel::test]
async fn negative_quantities_prices_and_fees_are_invalid_on_create_and_edit(app: Application) {
    let (account, asset) = account_and_asset("A").await;
    post_buy(&app, account.id, asset.id, "2026-01-05", "10", "10", "0").await;
    let entry = first_transaction(asset.id).await;
    for (kind, field) in [
        ("initial_balance", "quantity"),
        ("position_adjustment", "unit_price"),
        ("bonus", "unit_price"),
        ("buy", "fees"),
        ("sell", "fees"),
    ] {
        let mut form = json!({
            "account_id":account.id, "asset_id":asset.id, "kind":kind, "trade_date":"2026-01-06",
            "quantity":"1", "unit_price":"10", "fees":"0"
        });
        form[field] = json!("-0.01");
        via_proxy(app.post("/transactions"))
            .json(form)
            .await
            .assert_invalid(&[field]);
        via_proxy(app.patch(format!("/transactions/{}", entry.id)))
            .json(json!({(field):"-0.01"}))
            .await
            .assert_invalid(&[field]);
    }
    assert_position(asset.id, "10", "100", "10").await;
}
