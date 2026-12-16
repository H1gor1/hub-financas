//! Conta fora do patrimônio: continua visível, mas não soma no total, no histórico nem no caixa.

use app::models::{
    Account, AccountKind, Asset, AssetClass, BankMovement, BankMovementKind, Institution, InstitutionKind,
    MarketSource, MovementStatus, Price, PriceSource, Transaction, TransactionKind,
};
use app::testing::via_proxy;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::civil::date;

async fn account(name: &'static str, kind: AccountKind, excluded: bool) -> Account {
    let bank = match Institution::query().first().await.unwrap() {
        Some(bank) => bank,
        None => create!(Institution {
            name: "Banco Exemplo",
            kind: InstitutionKind::Bank
        })
        .await
        .unwrap(),
    };
    create!(Account {
        institution_id: bank.id,
        name,
        kind,
        excluded_from_net_worth: excluded
    })
    .await
    .unwrap()
}

async fn deposit(account_id: i64, amount: &str, on: laravel::time::civil::Date) {
    create!(Transaction {
        account_id,
        kind: TransactionKind::Contribution,
        trade_date: on,
        gross_amount: amount.parse::<Decimal>().unwrap()
    })
    .await
    .unwrap();
}

#[laravel::test]
async fn marked_accounts_stay_out_of_the_total_and_the_whole_history(app: Application) {
    let own = account("Conta Exemplo", AccountKind::Checking, false).await;
    let kept = account("Guardado da Ana", AccountKind::Checking, true).await;
    let savings = account("Caixinhas Exemplo", AccountKind::Savings, true).await;
    let wallet = account("Carteira da Ana", AccountKind::Crypto, true).await;

    deposit(own.id, "1000", date(2026, 11, 1)).await;
    deposit(kept.id, "500", date(2026, 11, 5)).await;
    create!(BankMovement {
        account_id: savings.id,
        kind: BankMovementKind::Adjustment,
        status: MovementStatus::Posted,
        posted_on: date(2026, 12, 15),
        amount: "3742.19".parse::<Decimal>().unwrap(),
        description_original: "Saldo",
        description_normalized: "saldo",
        category: Some("opening_balance".to_string()),
        dedupe_key: "s-open",
    })
    .await
    .unwrap();
    let usdt = create!(Asset {
        symbol: "USDT",
        name: "Tether",
        class: AssetClass::Crypto,
        currency: "USD",
        price_source: PriceSource::Coingecko
    })
    .await
    .unwrap();
    create!(Price {
        asset_id: usdt.id,
        on_date: date(2026, 1, 2),
        close: "5.50".parse::<Decimal>().unwrap(),
        currency: "BRL",
        source: MarketSource::Coingecko,
        fetched_at: laravel::now(),
    })
    .await
    .unwrap();
    via_proxy(app.post(format!("/accounts/{}/holdings", wallet.id)))
        .json(json!({ "symbol": "USDT", "quantity": "100" }))
        .await
        .assert_redirect();

    // 500 + 3.742,19 + 100 × 5,50 ficam à parte; nenhum ponto do gráfico os inclui.
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("cash", "1000")
        .equals("invested", "0")
        .equals("total", "1000")
        .equals("set_aside", "4792.19")
        .equals("history.0.date", "2026-11-01")
        .equals("history.0.value", "1000")
        .equals("history.1.value", "1000")
        .missing("history.2");

    via_proxy(app.get("/transactions"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("cash", "1000");

    // Desmarcar devolve a conta ao passado também: o depósito aparece no dia em que aconteceu.
    via_proxy(app.put(format!("/accounts/{}/net-worth", kept.id)))
        .json(json!({ "excluded_from_net_worth": false }))
        .await
        .assert_redirect();
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("total", "1500")
        .equals("set_aside", "4292.19")
        .equals("history.0.value", "1000")
        .equals("history.1.date", "2026-11-05")
        .equals("history.1.value", "1500");
}

#[laravel::test]
async fn switch_changes_only_the_flag_and_is_validated(app: Application) {
    let mut account = account("Caixinhas Exemplo", AccountKind::Savings, false).await;
    laravel::model::update!(account {
        pluggy_account_id: Some("reserva-1".to_string()),
        origin: app::models::Origin::ImportPluggy
    })
    .await
    .unwrap();

    via_proxy(app.put(format!("/accounts/{}/net-worth", account.id)))
        .json(json!({}))
        .await
        .assert_invalid(&["excluded_from_net_worth"]);

    via_proxy(app.put(format!("/accounts/{}/net-worth", account.id)))
        .json(json!({ "excluded_from_net_worth": true }))
        .await
        .assert_redirect();

    let account = Account::find_or_fail(account.id).await.unwrap();
    assert!(account.excluded_from_net_worth);
    assert!(!account.manually_edited, "trocar o switch não é editar a conta");
    assert!(account.locked_fields.0.is_empty());
    assert_eq!(account.pluggy_account_id.as_deref(), Some("reserva-1"));

    via_proxy(app.get("/accounts"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("accounts.0.excluded_from_net_worth", true);
}

#[laravel::test]
async fn new_manual_account_can_start_outside_the_net_worth(app: Application) {
    let bank = create!(Institution {
        name: "Banco Exemplo",
        kind: InstitutionKind::Bank
    })
    .await
    .unwrap();

    via_proxy(app.post("/accounts"))
        .json(json!({
            "institution_id": bank.id, "name": "Dinheiro da Ana", "currency": "BRL",
            "kind": "savings", "excluded_from_net_worth": true
        }))
        .await
        .assert_redirect();
    via_proxy(app.post("/accounts"))
        .json(json!({ "institution_id": bank.id, "name": "Minha", "currency": "BRL", "kind": "checking" }))
        .await
        .assert_redirect();

    let flags: Vec<(String, bool)> = Account::query()
        .order_by(Account::name)
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|account| (account.name, account.excluded_from_net_worth))
        .collect();
    assert_eq!(
        flags,
        [("Dinheiro da Ana".to_string(), true), ("Minha".to_string(), false)]
    );
}

#[laravel::test]
async fn deleted_marked_account_stays_out_like_in_the_history(app: Application) {
    let wallet = account("Carteira da Ana", AccountKind::Crypto, true).await;
    let usdt = create!(Asset {
        symbol: "USDT",
        name: "Tether",
        class: AssetClass::Crypto,
        currency: "USD",
        price_source: PriceSource::Coingecko
    })
    .await
    .unwrap();
    create!(Price {
        asset_id: usdt.id,
        on_date: date(2026, 1, 2),
        close: "5.50".parse::<Decimal>().unwrap(),
        currency: "BRL",
        source: MarketSource::Coingecko,
        fetched_at: laravel::now(),
    })
    .await
    .unwrap();
    via_proxy(app.post(format!("/accounts/{}/holdings", wallet.id)))
        .json(json!({ "symbol": "USDT", "quantity": "100" }))
        .await
        .assert_redirect();
    via_proxy(app.delete(format!("/accounts/{}", wallet.id)))
        .await
        .assert_redirect();

    // A posição segue no consolidado; a marca continua valendo para o total, como no histórico e no MCP.
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("invested", "0")
        .equals("total", "0")
        .equals("history.0.value", "0");

    via_proxy(app.put(format!("/accounts/{}/net-worth", wallet.id)))
        .json(json!({ "excluded_from_net_worth": false }))
        .await
        .assert_status(404);
}
