//! Lançamentos via HTTP + recálculo de preço médio (o job roda na hora: QUEUE_CONNECTION=sync nos testes).

use app::models::{
    Account, AccountKind, Asset, AssetClass, AuditLog, Institution, InstitutionKind, JobRun, Origin, PositionDaily,
    Transaction, TransactionKind,
};
use app::services::ledger;
use app::testing::via_proxy;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::time::civil::date;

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

#[laravel::test]
async fn interest_and_fee_with_quantity_do_not_change_position_or_avg_price(app: Application) {
    let (account, asset) = account_and_asset("A").await;
    post_buy(&app, account.id, asset.id, "2026-01-05", "100", "10", "0").await;

    // Lançamentos manuais e de revisão B3 com `quantity` preenchida em `interest` e `fee`
    // (inclusive `quantity = 0`) não podem alterar posição nem gerar `ledger_error`.
    for (origin, kind, qty) in [
        (Origin::Manual, TransactionKind::Interest, "100"),
        (Origin::ImportB3, TransactionKind::Interest, "100"),
        (Origin::Manual, TransactionKind::Fee, "100"),
        (Origin::ImportB3, TransactionKind::Fee, "0"),
    ] {
        create!(Transaction {
            account_id: account.id,
            asset_id: asset.id,
            kind,
            trade_date: date(2026, 1, 10),
            quantity: qty.parse::<Decimal>().unwrap(),
            unit_price: "0.5".parse::<Decimal>().unwrap(),
            gross_amount: "50".parse::<Decimal>().unwrap(),
            origin,
        })
        .await
        .unwrap();
    }

    let outcome = ledger::recalculate(asset.id).await.unwrap();
    assert!(outcome.error.is_none(), "erro inesperado: {:?}", outcome.error);
    let reloaded = Asset::find(asset.id).await.unwrap().unwrap();
    assert!(reloaded.ledger_error.is_none());
    assert_position(asset.id, "100", "1000", "10").await;
}

#[laravel::test]
async fn internal_transfer_preserves_cpf_avg_and_incomplete_group_sets_ledger_error(app: Application) {
    let (account_a, asset) = account_and_asset("A").await;
    let account_b = create!(Account {
        institution_id: account_a.institution_id,
        name: "B",
        kind: AccountKind::Brokerage
    })
    .await
    .unwrap();

    post_buy(&app, account_a.id, asset.id, "2026-01-05", "100", "30", "0").await;
    post_buy(&app, account_b.id, asset.id, "2026-01-06", "100", "50", "0").await;
    assert_position(asset.id, "200", "8000", "40").await;

    // Transferência interna pareada (mesmo transfer_group_id): move de A para B mantendo PM = 40.
    let group_id = Uuid::from_u128(1);
    create!(Transaction {
        account_id: account_a.id,
        asset_id: asset.id,
        kind: TransactionKind::TransferOut,
        trade_date: date(2026, 1, 10),
        quantity: "100".parse::<Decimal>().unwrap(),
        transfer_group_id: group_id,
        origin: Origin::Manual,
    })
    .await
    .unwrap();
    create!(Transaction {
        account_id: account_b.id,
        asset_id: asset.id,
        kind: TransactionKind::TransferIn,
        trade_date: date(2026, 1, 10),
        quantity: "100".parse::<Decimal>().unwrap(),
        transfer_group_id: group_id,
        origin: Origin::Manual,
    })
    .await
    .unwrap();

    let outcome = ledger::recalculate(asset.id).await.unwrap();
    assert!(outcome.error.is_none(), "erro inesperado: {:?}", outcome.error);
    assert_position(asset.id, "200", "8000", "40").await;

    let per_account = PositionDaily::query()
        .filter(
            PositionDaily::asset_id.eq(asset.id)
                & PositionDaily::on_date.eq(date(2026, 1, 10))
                & PositionDaily::account_id.is_not_null(),
        )
        .get()
        .await
        .unwrap();
    assert_eq!(per_account.len(), 1);
    assert_eq!(per_account[0].account_id, Some(account_b.id));
    assert_eq!(
        per_account[0]
            .quantity
            .to_string()
            .parse::<rust_decimal::Decimal>()
            .unwrap(),
        rust_decimal_macros::dec!(200)
    );

    // Grupo incompleto (só saída): registra ledger_error claro sem corromper o custo consolidado.
    let incomplete_group = Uuid::from_u128(2);
    create!(Transaction {
        account_id: account_b.id,
        asset_id: asset.id,
        kind: TransactionKind::TransferOut,
        trade_date: date(2026, 1, 15),
        quantity: "50".parse::<Decimal>().unwrap(),
        transfer_group_id: incomplete_group,
        origin: Origin::Manual,
    })
    .await
    .unwrap();

    let outcome = ledger::recalculate(asset.id).await.unwrap();
    let error = outcome.error.expect("grupo incompleto deve registrar erro");
    assert!(error.contains("transferência interna incompleta"), "{error}");
    let reloaded = Asset::find(asset.id).await.unwrap().unwrap();
    assert!(
        reloaded
            .ledger_error
            .as_deref()
            .is_some_and(|msg| msg.contains("transferência interna incompleta"))
    );
    assert_position(asset.id, "200", "8000", "40").await;
}

#[laravel::test]
async fn external_transfer_in_without_cost_sets_ledger_error_and_manual_transfer_requires_quantity(app: Application) {
    let (account, asset) = account_and_asset("A").await;
    post_buy(&app, account.id, asset.id, "2026-01-05", "10", "50", "0").await;

    // Transferência manual de ativo sem quantidade ou com quantidade zero devolve 422.
    for kind in ["transfer_in", "transfer_out"] {
        via_proxy(app.post("/transactions"))
            .json(json!({
                "account_id": account.id, "asset_id": asset.id, "kind": kind,
                "trade_date": "2026-01-10", "unit_price": "50",
            }))
            .await
            .assert_invalid(&["quantity"]);

        via_proxy(app.post("/transactions"))
            .json(json!({
                "account_id": account.id, "asset_id": asset.id, "kind": kind,
                "trade_date": "2026-01-10", "quantity": "0", "unit_price": "50",
            }))
            .await
            .assert_invalid(&["quantity"]);
    }

    // TransferIn externa sem custo de aquisição não dilui PM e registra ledger_error claro.
    via_proxy(app.post("/transactions"))
        .json(json!({
            "account_id": account.id, "asset_id": asset.id, "kind": "transfer_in",
            "trade_date": "2026-01-10", "quantity": "5",
        }))
        .await
        .assert_redirect();

    let reloaded = Asset::find(asset.id).await.unwrap().unwrap();
    let error = reloaded.ledger_error.expect("erro visível no ativo");
    assert!(error.contains("informe o custo de aquisição"), "{error}");
    assert_position(asset.id, "10", "500", "50").await;

    // Editar a transferência para quantidade zero também é recusado com 422.
    let transfer = Transaction::query()
        .filter(Transaction::asset_id.eq(asset.id) & Transaction::kind.eq(TransactionKind::TransferIn))
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.patch(format!("/transactions/{}", transfer.id)))
        .json(json!({ "quantity": "0" }))
        .await
        .assert_invalid(&["quantity"]);
    via_proxy(app.patch(format!("/transactions/{}", transfer.id)))
        .json(json!({ "quantity": null }))
        .await
        .assert_invalid(&["quantity"]);
}
