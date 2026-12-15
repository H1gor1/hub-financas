//! Saldo das contas: o primeiro valor vira saldo inicial; depois, só lançamentos novos (histórico).

use app::models::{Account, AccountKind, Institution, InstitutionKind, Transaction, TransactionKind};
use app::services::balances;
use app::testing::via_proxy;
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn first_balance_creates_initial_balance(app: Application) {
    let account = new_account().await;

    post_balance(&app, account.id, "set_balance", "10000").await;

    let entries = cash_entries(account.id).await;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, TransactionKind::InitialBalance);
    assert_eq!(entries[0].asset_id, None);
    assert_eq!(balance(account.id).await, "10000");
}

#[laravel::test]
async fn setting_real_balance_creates_adjustment_with_difference(app: Application) {
    let account = new_account().await;
    post_balance(&app, account.id, "set_balance", "10000").await;

    post_balance(&app, account.id, "set_balance", "9750.40").await;

    let entries = cash_entries(account.id).await;
    assert_eq!(
        entries.len(),
        2,
        "o saldo inicial continua lá; a mudança é um lançamento novo"
    );
    assert_eq!(entries[1].kind, TransactionKind::BalanceAdjustment);
    assert_eq!(
        entries[1]
            .gross_amount
            .as_ref()
            .map(|v| v.normalized().to_string())
            .as_deref(),
        Some("-249.6")
    );
    assert_eq!(balance(account.id).await, "9750.4");

    // Informar o mesmo saldo de novo não cria nada.
    post_balance(&app, account.id, "set_balance", "9750.40").await;
    assert_eq!(cash_entries(account.id).await.len(), 2);
}

#[laravel::test]
async fn balance_is_sum_of_cash_transactions(app: Application) {
    let account = new_account().await;
    let other = new_account().await;

    post_balance(&app, account.id, "set_balance", "1000").await;
    post_balance(&app, account.id, "deposit", "500").await;
    post_balance(&app, account.id, "withdraw", "200.50").await;
    post_balance(&app, other.id, "deposit", "70").await;

    assert_eq!(balance(account.id).await, "1299.5");
    assert_eq!(balance(other.id).await, "70");

    via_proxy(app.post(format!("/accounts/{}/balance", account.id)))
        .json(json!({ "operation": "withdraw", "amount": "-5", "on_date": "2026-12-14" }))
        .await
        .assert_invalid(&["amount"]);
}

async fn post_balance(app: &Application, account_id: i64, operation: &str, amount: &str) {
    via_proxy(app.post(format!("/accounts/{account_id}/balance")))
        .json(json!({ "operation": operation, "amount": amount, "on_date": "2026-12-14" }))
        .await
        .assert_redirect();
}

async fn cash_entries(account_id: i64) -> Vec<Transaction> {
    Transaction::query()
        .filter(Transaction::account_id.eq(account_id))
        .order_by(Transaction::id)
        .get()
        .await
        .unwrap()
}

async fn balance(account_id: i64) -> String {
    balances::balance(account_id).await.unwrap().normalized().to_string()
}

async fn new_account() -> Account {
    let bank = create!(Institution {
        name: "Banco",
        kind: InstitutionKind::Bank
    })
    .await
    .unwrap();
    create!(Account {
        institution_id: bank.id,
        name: "Corrente",
        kind: AccountKind::Checking
    })
    .await
    .unwrap()
}

#[laravel::test]
async fn cash_requires_an_amount_on_create_and_cannot_clear_it_on_edit(app: Application) {
    let account = new_account().await;
    for kind in ["initial_balance", "contribution", "withdrawal", "balance_adjustment"] {
        via_proxy(app.post("/transactions"))
            .json(json!({
                "account_id": account.id, "kind":kind, "trade_date":"2026-12-14"
            }))
            .await
            .assert_invalid(&["gross_amount"]);
    }
    post_balance(&app, account.id, "deposit", "100").await;
    let entry = cash_entries(account.id).await.remove(0);
    via_proxy(app.patch(format!("/transactions/{}", entry.id)))
        .json(json!({"gross_amount":null}))
        .await
        .assert_invalid(&["gross_amount"]);
    via_proxy(app.patch(format!("/transactions/{}", entry.id)))
        .json(json!({"notes":"Entrada"}))
        .await
        .assert_redirect();
    assert_eq!(balance(account.id).await, "100");
}

#[laravel::test]
async fn legacy_null_amount_does_not_break_accounts_or_adjustments(app: Application) {
    let account = new_account().await;
    create!(Transaction {
        account_id: account.id,
        kind: TransactionKind::Withdrawal,
        trade_date: laravel::time::civil::date(2026, 12, 1),
    })
    .await
    .unwrap();
    assert_eq!(balance(account.id).await, "0");
    via_proxy(app.get("/accounts")).await.assert_ok();
    post_balance(&app, account.id, "set_balance", "70").await;
    assert_eq!(balance(account.id).await, "70");
}

#[laravel::test]
async fn transaction_amounts_cannot_reverse_cash_flow_on_create_or_edit(app: Application) {
    let account = new_account().await;
    for kind in [
        "contribution",
        "withdrawal",
        "dividend",
        "jcp",
        "fii_income",
        "fee",
        "interest",
        "transfer_in",
        "transfer_out",
        "initial_balance",
    ] {
        for amount in ["-100", "0"] {
            if kind == "initial_balance" && amount == "0" {
                continue;
            }
            via_proxy(app.post("/transactions"))
                .json(json!({"account_id":account.id,"kind":kind,"trade_date":"2026-12-14","gross_amount":amount}))
                .await
                .assert_invalid(&["gross_amount"]);
        }
    }
    assert!(cash_entries(account.id).await.is_empty());
    for (kind, amount) in [
        ("initial_balance", "0"),
        ("contribution", "100"),
        ("withdrawal", "25"),
        ("balance_adjustment", "-5"),
    ] {
        via_proxy(app.post("/transactions"))
            .json(json!({"account_id":account.id,"kind":kind,"trade_date":"2026-12-14","gross_amount":amount}))
            .await
            .assert_redirect();
    }
    assert_eq!(balance(account.id).await, "70");
    for entry in cash_entries(account.id).await {
        let response = via_proxy(app.patch(format!("/transactions/{}", entry.id)))
            .json(json!({"gross_amount":"-10"}))
            .await;
        if entry.kind == TransactionKind::BalanceAdjustment {
            response.assert_redirect();
        } else {
            response.assert_invalid(&["gross_amount"]);
        }
    }
    assert_eq!(balance(account.id).await, "65");
}
