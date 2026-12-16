use app::jobs::{SyncBrapiQuotes, SyncCoinGeckoQuotes, SyncPtaxRates};
use app::models::{
    ApiQuota, Asset, AssetClass, B3PositionSnapshot, FxRate, ImportBatch, ImportKind, IntradayQuote, JobRun, JobStatus,
    MarketSource, PositionDaily, Price, PriceSource, SnapshotSheet,
};
use app::services::okx::fx::{DatabasePtaxProvider, PtaxProvider};
use app::services::{overview, portfolio};
use app::testing::{self, via_proxy};
use laravel::http::client;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, civil::date};
use laravel::{cache, queue};

const NOW: &str = "2026-12-14T14:00:00Z";
const HIST: &str = "2026-12-11T00:00:00Z";

fn configured() -> Application {
    testing::configure()
        .with_envs([
            ("BRAPI_TOKEN", "fixture-brapi"),
            ("BRAPI_BASE_URL", "https://brapi.example/api"),
            ("COINGECKO_API_KEY", "fixture-cg"),
            ("COINGECKO_BASE_URL", "https://coingecko.example/api/v3"),
            ("PTAX_BASE_URL", "https://ptax.example/odata"),
        ])
        .create()
}

fn unconfigured() -> Application {
    testing::configure()
        .with_env("BRAPI_TOKEN", "")
        .with_env("COINGECKO_API_KEY", "")
        .create()
}

#[laravel::test(app = configured)]
async fn brapi_applies_initial_and_recent_history_only_to_open_positions(app: Application) {
    app.travel_to(stamp(NOW));
    let held = asset("AAA3", AssetClass::Stock, PriceSource::Brapi, 2).await;
    asset("SOLD3", AssetClass::Stock, PriceSource::Brapi, 0).await;
    asset("BTC", AssetClass::Crypto, PriceSource::Coingecko, 1).await;
    let http = client::fake()
        .with(
            "brapi.example/api/quote/AAA3*",
            client::response()
                .header("RateLimit-Limit", "1000")
                .header("RateLimit-Remaining", "842")
                .header(
                    "RateLimit-Reset",
                    &stamp("2026-12-28T00:00:00Z").as_second().to_string(),
                )
                .json(brapi_response("AAA3")),
        )
        .prevent_stray_requests();

    app.job(SyncBrapiQuotes { force: false }).await.assert_succeeded();
    app.job(SyncBrapiQuotes { force: false }).await.assert_succeeded();
    let requests = http.sent();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].url().contains("range=3mo&interval=1d"));
    assert!(requests[1].url().contains("range=5d&interval=1d"));
    for request in requests {
        assert!(request.has_header("authorization", "Bearer fixture-brapi"));
        assert!(!request.url().contains("fixture-brapi"));
    }

    let daily = Price::query().first().await.unwrap().unwrap();
    assert_eq!(Price::query().count().await.unwrap(), 1);
    assert_eq!(daily.asset_id, held.id);
    assert_eq!(daily.on_date, date(2026, 12, 11));
    assert!(daily.open.is_none());
    assert_eq!(daily.close, amount("31.87654321"));
    assert_eq!(IntradayQuote::query().count().await.unwrap(), 1);

    let quota = quota().await;
    assert_eq!(quota.used, 2);
    assert_eq!(quota.limit_total, Some(1000));
    assert_eq!(quota.remaining, Some(998));
    assert_eq!(quota.reset_at, Some(stamp("2027-01-01T03:00:00Z")));
}

#[laravel::test(app = configured)]
async fn brapi_keeps_saving_assets_when_a_short_window_has_only_thirteen_calls_left(app: Application) {
    app.travel_to(stamp(NOW));
    create!(ApiQuota {
        provider: "brapi",
        cycle: "2026-12-14T13:59:00",
        used: 7,
        limit_total: 20,
        remaining: 13,
        reset_at: stamp("2026-12-14T14:01:00Z"),
    })
    .await
    .unwrap();
    assert_eq!(app::services::quotes::brapi::budget().await.unwrap().remaining, 993);

    let mut http = client::fake().prevent_stray_requests();
    for (index, symbol) in ["AAA3", "BBB3", "CCC3", "DDD3", "EEE3", "FFF3", "GGG3", "HHH3"]
        .iter()
        .enumerate()
    {
        asset(symbol, AssetClass::Stock, PriceSource::Brapi, 1).await;
        http = http.with(
            &format!("brapi.example/api/quote/{symbol}*"),
            client::response()
                .header("RateLimit-Limit", "20")
                .header("RateLimit-Remaining", &(13 - index).to_string())
                .header("RateLimit-Reset", "60")
                .json(brapi_response(symbol)),
        );
    }

    app.job(SyncBrapiQuotes { force: false }).await.assert_succeeded();
    http.assert_sent_count(8);
    assert_eq!(Price::query().count().await.unwrap(), 8);
    assert_eq!(IntradayQuote::query().count().await.unwrap(), 8);
    let run = last_run("sync_brapi_quotes").await;
    assert_eq!(run.stats["saved"], 8);
    assert!(run.error.is_none());
    let quota = quota().await;
    assert_eq!(quota.used, 15);
    assert_eq!(quota.limit_total, Some(1_000));
    assert_eq!(quota.remaining, Some(985));

    app.travel_to(stamp("2027-01-01T03:00:00Z"));
    assert_eq!(app::services::quotes::brapi::budget().await.unwrap().remaining, 1_000);
}

#[laravel::test(app = configured)]
async fn brapi_retries_a_short_rate_limit_and_continues_after_missing_ticker(app: Application) {
    app.travel_to(stamp(NOW));
    asset("AAA3", AssetClass::Stock, PriceSource::Brapi, 1).await;
    let held = asset("BBB3", AssetClass::Stock, PriceSource::Brapi, 1).await;
    let http = client::fake()
        .with("brapi.example/api/quote/AAA3*", 404)
        .with(
            "brapi.example/api/quote/BBB3*",
            client::sequence()
                .push(
                    client::response()
                        .status(429)
                        .header("Retry-After", "0")
                        .header("X-Brapi-Concurrency-Limit", "1"),
                )
                .push(brapi_response("BBB3")),
        )
        .prevent_stray_requests();

    app.job(SyncBrapiQuotes { force: false }).await.assert_succeeded();
    http.assert_sent_count(3);
    let row = Price::query().first().await.unwrap().unwrap();
    assert_eq!(row.asset_id, held.id);
    assert_eq!(quota().await.remaining, Some(997));
    let run = last_run("sync_brapi_quotes").await;
    assert_eq!(run.status, JobStatus::Succeeded);
    assert!(run.stats["failed_symbols"]["AAA3"].is_string());
    assert_eq!(run.stats["concurrency_limit"], 1);
}

#[laravel::test(app = configured)]
async fn brapi_respects_reserve_and_manual_confirmation(app: Application) {
    app.travel_to(stamp(NOW));
    asset("AAA3", AssetClass::Stock, PriceSource::Brapi, 1).await;
    asset("BBB3", AssetClass::Stock, PriceSource::Brapi, 1).await;
    create!(ApiQuota {
        provider: "brapi",
        cycle: "2026-12",
        used: 799,
        limit_total: 1000,
        remaining: 201,
        reset_at: stamp("2026-12-28T00:00:00Z"),
    })
    .await
    .unwrap();
    let http = client::fake()
        .with("brapi.example/api/quote/AAA3*", brapi_response("AAA3"))
        .prevent_stray_requests();

    app.job(SyncBrapiQuotes { force: false }).await.assert_succeeded();
    http.assert_sent_count(1);
    assert_eq!(quota().await.remaining, Some(200));
    assert_eq!(
        last_run("sync_brapi_quotes").await.error.as_deref(),
        Some("Reserva mensal atingida")
    );

    let queue = queue::fake();
    via_proxy(app.post("/quotes/refresh"))
        .json(json!({}))
        .await
        .assert_invalid(&["use_reserve"]);
    queue.assert_nothing_pushed();
    via_proxy(app.post("/quotes/refresh"))
        .json(json!({"use_reserve":true}))
        .await
        .assert_redirect_to("/portfolio");
    queue.assert_pushed_where::<SyncBrapiQuotes>(|job| job.force);
}

#[laravel::test(app = configured)]
async fn brapi_stops_at_quota_or_auth_failure_even_with_more_assets(app: Application) {
    app.travel_to(stamp(NOW));
    asset("AAA3", AssetClass::Stock, PriceSource::Brapi, 1).await;
    asset("BBB3", AssetClass::Stock, PriceSource::Brapi, 1).await;
    let http = client::fake()
        .with("brapi.example/api/quote/AAA3*", client::sequence().push(401).push(402))
        .prevent_stray_requests();

    for message in ["credencial recusada", "cota esgotada"] {
        app.job(SyncBrapiQuotes { force: true }).await.assert_succeeded();
        let run = last_run("sync_brapi_quotes").await;
        assert_eq!(run.status, JobStatus::Failed);
        assert_eq!(run.error.as_deref(), Some(message));
    }
    http.assert_sent_count(2);
    assert_eq!(quota().await.remaining, Some(0));
}

#[laravel::test(app = configured)]
async fn brapi_uses_cooldown_without_switching_tickers_when_rate_limited(app: Application) {
    app.travel_to(stamp(NOW));
    asset("AAA3", AssetClass::Stock, PriceSource::Brapi, 1).await;
    asset("BBB3", AssetClass::Stock, PriceSource::Brapi, 1).await;
    let http = client::fake()
        .with(
            "brapi.example/api/quote/AAA3*",
            client::response().status(429).header("Retry-After", "120"),
        )
        .prevent_stray_requests();
    app.job(SyncBrapiQuotes { force: false }).await.assert_succeeded();
    app.job(SyncBrapiQuotes { force: true }).await.assert_succeeded();
    http.assert_sent_count(1);
    assert_eq!(quota().await.blocked_until, Some(stamp("2026-12-14T14:02:00Z")));
}

#[laravel::test(app = configured)]
async fn a_busy_brapi_worker_keeps_the_second_job_from_using_network_or_quota(app: Application) {
    asset("AAA3", AssetClass::Stock, PriceSource::Brapi, 1).await;
    let lock = cache::lock("patrimonio:sync_brapi_quotes", 1.minutes()).unwrap();
    assert!(lock.acquire().await.unwrap());
    let http = client::fake().prevent_stray_requests();

    app.job(SyncBrapiQuotes { force: true }).await.assert_succeeded();

    http.assert_nothing_sent();
    assert_eq!(ApiQuota::query().count().await.unwrap(), 0);
    assert!(
        last_run("sync_brapi_quotes")
            .await
            .error
            .unwrap()
            .contains("em andamento")
    );
    lock.release().await.unwrap();
}

#[laravel::test(app = configured)]
async fn coingecko_batches_prices_and_backfills_a_daily_history_with_demo_key(app: Application) {
    app.travel_to(stamp(NOW));
    let bitcoin = asset("BTC", AssetClass::Crypto, PriceSource::Coingecko, 1).await;
    let eth = asset("ETH", AssetClass::Crypto, PriceSource::Coingecko, 1).await;
    asset("UNKNOWN", AssetClass::Crypto, PriceSource::Coingecko, 1).await;
    let history = format!(r#"{{"prices":[[{},820001.12345678]]}}"#, stamp(HIST).as_millisecond());
    let current = format!(
        r#"{{"bitcoin":{{"brl":840000.12345678,"usd":170000.01,"last_updated_at":{}}},"ethereum":{{"brl":9500.5,"usd":2000,"last_updated_at":{}}}}}"#,
        stamp(NOW).as_second(),
        stamp(NOW).as_second()
    );
    let http = client::fake()
        .with("coingecko.example/api/v3/simple/price*", current)
        .with("coingecko.example/api/v3/coins/bitcoin/market_chart*", history.clone())
        .with("coingecko.example/api/v3/coins/ethereum/market_chart*", history)
        .prevent_stray_requests();

    for _ in 0..2 {
        app.job(SyncCoinGeckoQuotes).await.assert_succeeded();
    }
    let requests = http.sent();
    assert_eq!(requests.len(), 4);
    for request in requests {
        assert!(request.has_header("x-cg-demo-api-key", "fixture-cg"));
        assert!(!request.url().contains("fixture-cg"));
    }
    assert!(http.sent()[0].url().contains("ids=bitcoin%2Cethereum"));
    assert!(http.sent()[1].url().contains("vs_currency=brl&days=365"));

    let daily = Price::query()
        .filter(Price::asset_id.eq(bitcoin.id) & Price::on_date.eq(date(2026, 12, 11)))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(daily.close, amount("820001.12345678"));
    assert_eq!(daily.source, MarketSource::Coingecko);
    assert_eq!(Price::query().count().await.unwrap(), 4);
    assert!(
        IntradayQuote::query()
            .filter(IntradayQuote::asset_id.eq(eth.id))
            .exists()
            .await
            .unwrap()
    );
    assert!(last_run("sync_coingecko_quotes").await.stats["failed_symbols"]["UNKNOWN"].is_string());
}

#[laravel::test(app = configured)]
async fn coingecko_preserves_batch_quotes_when_history_is_rate_limited(app: Application) {
    app.travel_to(stamp(NOW));
    asset("BTC", AssetClass::Crypto, PriceSource::Coingecko, 1).await;
    asset("ETH", AssetClass::Crypto, PriceSource::Coingecko, 1).await;
    let http = client::fake()
        .with(
            "coingecko.example/api/v3/simple/price*",
            json!({"bitcoin":{"brl":70},"ethereum":{"brl":20}}),
        )
        .with("coingecko.example/api/v3/coins/bitcoin/market_chart*", 429)
        .prevent_stray_requests();
    app.job(SyncCoinGeckoQuotes).await.assert_succeeded();
    assert_eq!(IntradayQuote::query().count().await.unwrap(), 2);
    http.assert_sent_count(2);
    assert!(last_run("sync_coingecko_quotes").await.stats["failed_symbols"]["BTC"].is_string());
}

#[laravel::test(app = configured)]
async fn coingecko_quotes_usdg_and_adopts_a_coin_left_without_price_source(app: Application) {
    app.travel_to(stamp(NOW));
    let usdg = asset("USDG", AssetClass::Crypto, PriceSource::None, 151).await;
    let http = client::fake()
        .with(
            "coingecko.example/api/v3/simple/price*",
            json!({"global-dollar":{"brl":5.77,"usd":0.9999}}),
        )
        .with(
            "coingecko.example/api/v3/coins/global-dollar/market_chart*",
            json!({"prices":[]}),
        )
        .prevent_stray_requests();

    app.job(SyncCoinGeckoQuotes).await.assert_succeeded();

    assert!(http.sent()[0].url().contains("ids=global-dollar"));
    let usdg = Asset::find(usdg.id).await.unwrap().unwrap();
    assert_eq!(usdg.price_source, PriceSource::Coingecko);
    assert_eq!(usdg.name, "Global Dollar");
    let holdings = portfolio::holdings().await.unwrap();
    assert_eq!(holdings[0].last_price, Some(amount("5.77")));
    assert_eq!(holdings[0].price_source.as_deref(), Some("coingecko"));
}

#[laravel::test]
async fn dollar_stablecoins_fall_back_to_ptax_only_on_days_without_a_crypto_quote(app: Application) {
    app.travel_to(stamp(NOW));
    let usdg = asset("USDG", AssetClass::Crypto, PriceSource::Coingecko, 2).await;
    let other = asset("DOGE", AssetClass::Crypto, PriceSource::Coingecko, 2).await;
    create!(FxRate {
        base: "USD",
        quote: "BRL",
        source: "ptax",
        on_date: date(2026, 12, 14),
        rate: amount("5.2"),
        fetched_at: stamp(NOW),
    })
    .await
    .unwrap();
    daily_price(usdg.id, MarketSource::Coingecko, 11, "5.1", "BRL").await;

    let holdings = portfolio::holdings().await.unwrap();
    let pegged = holdings.iter().find(|holding| holding.asset_id == usdg.id).unwrap();
    assert_eq!(pegged.last_price, Some(amount("5.2")));
    assert_eq!(pegged.market_value, Some(amount("10.4")));
    assert_eq!(pegged.price_source.as_deref(), Some("usd_peg"));
    let unpegged = holdings.iter().find(|holding| holding.asset_id == other.id).unwrap();
    assert_eq!(unpegged.last_price, None);

    daily_price(usdg.id, MarketSource::Coingecko, 14, "5.25", "BRL").await;
    let holdings = portfolio::holdings().await.unwrap();
    let pegged = holdings.iter().find(|holding| holding.asset_id == usdg.id).unwrap();
    assert_eq!(pegged.last_price, Some(amount("5.25")));
    assert_eq!(pegged.price_source.as_deref(), Some("coingecko"));
}

#[laravel::test(app = unconfigured)]
async fn missing_provider_credentials_are_logged_without_any_requests(app: Application) {
    let http = client::fake().prevent_stray_requests();
    app.job(SyncBrapiQuotes { force: false }).await.assert_succeeded();
    app.job(SyncCoinGeckoQuotes).await.assert_succeeded();
    http.assert_nothing_sent();
    for name in ["sync_brapi_quotes", "sync_coingecko_quotes"] {
        let run = last_run(name).await;
        assert_eq!(run.status, JobStatus::Succeeded);
        assert!(run.error.unwrap().contains("não configurado"));
    }
}

#[laravel::test(app = configured)]
async fn ptax_persists_daily_sale_rates_and_portfolio_converts_as_of_price_date(app: Application) {
    app.travel_to(stamp(NOW));
    let usd = asset("USD", AssetClass::Currency, PriceSource::None, 2).await;
    let crypto = asset("BTC", AssetClass::Crypto, PriceSource::Manual, 2).await;
    daily_price(crypto.id, MarketSource::Manual, 12, "10", "USD").await;
    let http = client::fake()
        .with(
            "ptax.example/odata/CotacaoDolarPeriodo*",
            r#"{"value":[
        {"cotacaoVenda":5.10000,"cotacaoCompra":4.90000,"dataHoraCotacao":"2026-12-11 13:10:23.12345"},
        {"cotacaoVenda":5.20000,"cotacaoCompra":5.00000,"dataHoraCotacao":"2026-12-14 13:10:23.12345"}
    ]}"#,
        )
        .prevent_stray_requests();

    for _ in 0..2 {
        app.job(SyncPtaxRates).await.assert_succeeded();
    }
    http.assert_sent_count(2);
    assert_eq!(FxRate::query().count().await.unwrap(), 2);
    assert!(http.sent()[0].url().contains("%40dataInicial=%2712-14-2025%27"));

    let holdings = portfolio::holdings().await.unwrap();
    let dollar = holdings.iter().find(|holding| holding.asset_id == usd.id).unwrap();
    assert_eq!(dollar.last_price, Some(amount("5.2")));
    assert_eq!(dollar.price_source.as_deref(), Some("ptax"));
    let btc = holdings.iter().find(|holding| holding.asset_id == crypto.id).unwrap();
    assert_eq!(btc.last_price, Some(amount("51")));
    assert_eq!(btc.market_value, Some(amount("102")));
    assert_eq!(btc.price_on, Some(date(2026, 12, 12)));
}

#[laravel::test(app = configured)]
async fn ptax_unavailable_keeps_last_published_rate(app: Application) {
    app.travel_to(stamp(NOW));
    asset("USD", AssetClass::Currency, PriceSource::None, 1).await;
    create!(FxRate {
        base: "USD",
        quote: "BRL",
        source: "ptax",
        on_date: date(2026, 12, 11),
        rate: amount("5.1"),
        fetched_at: stamp(NOW),
    })
    .await
    .unwrap();
    let http = client::fake()
        .with("ptax.example/odata/CotacaoDolarPeriodo*", 503)
        .prevent_stray_requests();
    app.job(SyncPtaxRates).await.assert_succeeded();

    http.assert_sent_count(1);
    assert_eq!(FxRate::query().count().await.unwrap(), 1);
    assert_eq!(last_run("sync_ptax_rates").await.status, JobStatus::Failed);
    let holdings = portfolio::holdings().await.unwrap();
    assert_eq!(holdings[0].last_price, Some(amount("5.1")));
    assert_eq!(holdings[0].price_on, Some(date(2026, 12, 11)));
}

#[laravel::test]
async fn okx_uses_only_the_ptax_published_on_or_before_the_trade_date(_app: Application) {
    let usd = asset("USD", AssetClass::Currency, PriceSource::Manual, 1).await;
    daily_price(usd.id, MarketSource::Manual, 12, "99", "BRL").await;

    let provider = DatabasePtaxProvider;
    let trade_date = date(2026, 12, 12);
    assert_eq!(provider.usd_brl_on(trade_date).await.unwrap(), None);

    for (day, value) in [(11, "5.12345"), (14, "5.67890")] {
        create!(FxRate {
            base: "USD",
            quote: "BRL",
            source: "ptax",
            on_date: date(2026, 12, day),
            rate: amount(value),
            fetched_at: stamp(NOW),
        })
        .await
        .unwrap();
    }

    assert_eq!(
        provider.usd_brl_on(trade_date).await.unwrap(),
        Some("5.12345".parse::<rust_decimal::Decimal>().unwrap())
    );
}

#[laravel::test]
async fn portfolio_keeps_snapshot_and_orders_prices_by_day_then_source(app: Application) {
    app.travel_to(stamp(NOW));
    let held = asset("AAA3", AssetClass::Stock, PriceSource::Brapi, 1).await;
    let batch = create!(ImportBatch {
        kind: ImportKind::B3Position,
        file_name: "sintetico.xlsx",
        file_sha256: "fixture-posicao",
        created_by: "fixture"
    })
    .await
    .unwrap();
    create!(B3PositionSnapshot {
        import_batch_id: batch.id,
        snapshot_on: date(2026, 12, 11),
        sheet: SnapshotSheet::Stocks,
        code: "AAA3",
        quantity: amount("1"),
        close_price: amount("15"),
    })
    .await
    .unwrap();

    let holdings = portfolio::holdings().await.unwrap();
    assert_eq!(holdings[0].last_price, Some(amount("15")));
    assert_eq!(holdings[0].price_source.as_deref(), Some("b3_snapshot"));

    create!(IntradayQuote {
        asset_id: held.id,
        price: amount("25"),
        currency: "BRL",
        source: MarketSource::Brapi,
        market_time: stamp(NOW),
        fetched_at: stamp(NOW),
    })
    .await
    .unwrap();
    daily_price(held.id, MarketSource::Manual, 13, "18", "BRL").await;
    let holdings = portfolio::holdings().await.unwrap();
    assert_eq!(holdings[0].last_price, Some(amount("25")));
    assert_eq!(holdings[0].price_on, Some(date(2026, 12, 14)));

    daily_price(held.id, MarketSource::Cotahist, 14, "26", "BRL").await;
    daily_price(held.id, MarketSource::Manual, 14, "30", "BRL").await;
    let holdings = portfolio::holdings().await.unwrap();
    assert_eq!(holdings[0].last_price, Some(amount("30")));
    assert_eq!(holdings[0].price_source.as_deref(), Some("manual"));
    let prices = overview::sparklines().await.unwrap();
    assert_eq!(prices[&held.id], [amount("15"), amount("18"), amount("30")]);
    let history = serde_json::to_value(overview::history().await.unwrap().points).unwrap();
    assert_eq!(history.as_array().unwrap().last().unwrap()["value"], json!("30"));
}

async fn daily_price(asset_id: i64, source: MarketSource, day: i8, close: &str, currency: &str) {
    create!(Price {
        asset_id,
        source,
        on_date: date(2026, 12, day),
        close: amount(close),
        currency,
        fetched_at: stamp(NOW),
    })
    .await
    .unwrap();
}

async fn asset(symbol: &str, class: AssetClass, price_source: PriceSource, quantity: i32) -> Asset {
    let asset = create!(Asset {
        name: symbol,
        symbol,
        class,
        price_source
    })
    .await
    .unwrap();
    create!(PositionDaily {
        asset_id: asset.id,
        on_date: date(2026, 12, 1),
        quantity: Decimal::from(quantity),
        total_cost: Decimal::default(),
        avg_price: Decimal::default(),
    })
    .await
    .unwrap();
    asset
}

fn stamp(value: &str) -> Timestamp {
    value.parse().unwrap()
}

fn amount(value: &str) -> Decimal {
    value.parse().unwrap()
}

fn brapi_response(symbol: &str) -> serde_json::Value {
    json!({"results":[{"symbol":symbol,"currency":"BRL","regularMarketPrice":"32.45","regularMarketTime":NOW,
        "historicalDataPrice":[{"date":stamp(HIST).as_second(),"open":null,"high":null,"low":null,"close":"31.87654321","volume":12}]}]})
}

async fn quota() -> ApiQuota {
    ApiQuota::query()
        .order_by(ApiQuota::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap()
}

async fn last_run(job: &str) -> JobRun {
    JobRun::query()
        .filter(JobRun::job.eq(job))
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap()
}

#[laravel::test(app = configured)]
async fn portfolio_status_only_shares_latest_sync_counts_with_proxy_user(app: Application) {
    app.get("/portfolio/status").await.assert_unauthorized();
    create!(JobRun {
        job: "sync_brapi_quotes"
    })
    .await
    .unwrap();
    create!(JobRun {
        job: "sync_brapi_quotes",
        status: JobStatus::Succeeded,
        stats: serde_json::json!({"saved":3, "notice":"private", "failed_symbols":{"AAA3":"private"}})
    })
    .await
    .unwrap();
    create!(JobRun {
        job: "sync_okx",
        stats: serde_json::json!({"okx_uid":"private", "pending_conversion":[{}]})
    })
    .await
    .unwrap();

    let response = via_proxy(app.get("/portfolio/status")).await;
    response.assert_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["quotes"]["saved"], 3);
    assert_eq!(body["quotes"]["failed"], 1);
    assert_eq!(body["okx"]["pending"], 1);
    assert_eq!(body["okx"]["status"], "running");
    assert!(!body.to_string().contains("private"));

    create!(JobRun {
        job: "sync_brapi_quotes",
        stats: json!({
            "progress": {"current": 3, "total": 8, "asset": "Ativo Exemplo", "extra": "private"},
        }),
    })
    .await
    .unwrap();
    let response = via_proxy(app.get("/portfolio/status")).await;
    let body: serde_json::Value = response.json();
    assert_eq!(body["quotes"]["status"], "running");
    assert_eq!(
        body["quotes"]["progress"],
        json!({"current": 3, "total": 8, "asset": "Ativo Exemplo"})
    );
}
