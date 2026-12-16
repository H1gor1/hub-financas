use app::jobs::{RecalculatePositions, SyncCoinGeckoQuotes};
use app::models::{
    Account, AccountKind, Asset, AssetClass, Institution, InstitutionKind, MarketSource, Origin, Price, PriceSource,
    Transaction, TransactionKind,
};
use app::testing::via_proxy;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::civil::date;

async fn okx_pay() -> Account {
    let okx = create!(Institution {
        name: "OKX",
        kind: InstitutionKind::Exchange
    })
    .await
    .unwrap();
    create!(Account {
        institution_id: okx.id,
        name: "OKX Pay",
        kind: AccountKind::Crypto
    })
    .await
    .unwrap()
}

async fn adjustments(account_id: i64) -> Vec<Transaction> {
    Transaction::query()
        .filter(Transaction::account_id.eq(account_id) & Transaction::deleted_at.is_null())
        .order_by(Transaction::id)
        .get()
        .await
        .unwrap()
}

#[laravel::test]
async fn reporting_a_balance_creates_the_coin_and_a_traceable_adjustment(app: Application) {
    let queue = queue::fake();
    let account = okx_pay().await;

    via_proxy(app.post(format!("/accounts/{}/holdings", account.id)))
        .json(json!({ "symbol": "btc", "quantity": "0.01", "total_cost": "3000" }))
        .await
        .assert_redirect();

    let asset = Asset::query()
        .filter(Asset::symbol.eq("BTC"))
        .first()
        .await
        .unwrap()
        .expect("BTC criado");
    assert_eq!(asset.class, AssetClass::Crypto);
    assert_eq!(asset.price_source, PriceSource::Coingecko);
    assert_eq!(asset.name, "Bitcoin");

    let entries = adjustments(account.id).await;
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.kind, TransactionKind::PositionAdjustment);
    assert_eq!(entry.origin, Origin::Manual);
    assert_eq!(entry.asset_id, Some(asset.id));
    assert_eq!(entry.quantity.as_ref().unwrap().normalized().to_string(), "0.01");
    assert_eq!(entry.unit_price.as_ref().unwrap().normalized().to_string(), "300000");
    assert_eq!(entry.gross_amount.as_ref().unwrap().normalized().to_string(), "3000");
    assert!(entry.notes.as_deref().unwrap().starts_with("Saldo informado à mão"));

    queue.assert_pushed_where::<RecalculatePositions>(|job| job.asset_id == asset.id);
    queue.assert_pushed::<SyncCoinGeckoQuotes>();

    // Mesmo saldo outra vez (antes ou depois do recálculo) não duplica.
    via_proxy(app.post(format!("/accounts/{}/holdings", account.id)))
        .json(json!({ "symbol": "BTC", "quantity": "0.01" }))
        .await
        .assert_redirect();
    assert_eq!(adjustments(account.id).await.len(), 1);
}

#[laravel::test]
async fn reported_coins_enter_the_account_and_the_net_worth(app: Application) {
    let account = okx_pay().await;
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

    for quantity in ["100", "250.5"] {
        via_proxy(app.post(format!("/accounts/{}/holdings", account.id)))
            .json(json!({ "symbol": "USDT", "quantity": quantity }))
            .await
            .assert_redirect();
    }

    // O segundo envio troca a quantidade (não soma): 250,5 × 5,50 = 1.377,75.
    let entries = adjustments(account.id).await;
    assert_eq!(entries.len(), 2);
    assert!(
        entries[1]
            .notes
            .as_deref()
            .unwrap()
            .contains("antes 100, diferença +150.5")
    );

    via_proxy(app.get("/accounts"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("holdings.0.symbol", "USDT")
        .equals("holdings.0.quantity", "250.5")
        .equals("holdings.0.market_value", "1377.75");

    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("invested", "1377.75")
        .equals("total", "1377.75");
}

#[laravel::test]
async fn only_crypto_wallets_take_coin_balances(app: Application) {
    let bank = create!(Institution {
        name: "Banco",
        kind: InstitutionKind::Bank
    })
    .await
    .unwrap();
    let checking = create!(Account {
        institution_id: bank.id,
        name: "Conta",
        kind: AccountKind::Checking
    })
    .await
    .unwrap();

    via_proxy(app.post(format!("/accounts/{}/holdings", checking.id)))
        .json(json!({ "symbol": "BTC", "quantity": "1" }))
        .await
        .assert_invalid(&["symbol"]);
    assert_eq!(Transaction::query().count().await.unwrap(), 0);
}

#[laravel::test]
async fn the_okx_api_account_is_left_to_the_sync(app: Application) {
    let okx = create!(Institution {
        name: "OKX",
        kind: InstitutionKind::Exchange
    })
    .await
    .unwrap();
    let synced = create!(Account {
        institution_id: okx.id,
        name: "OKX",
        kind: AccountKind::Crypto,
        origin: Origin::ImportOkx
    })
    .await
    .unwrap();

    via_proxy(app.post(format!("/accounts/{}/holdings", synced.id)))
        .json(json!({ "symbol": "BTC", "quantity": "1" }))
        .await
        .assert_invalid(&["symbol"]);
    assert_eq!(Transaction::query().count().await.unwrap(), 0);

    // A tela usa a origem para não oferecer "Informar saldo atual" nessa conta.
    via_proxy(app.get("/accounts"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("accounts.0.origin", "import_okx");
}
