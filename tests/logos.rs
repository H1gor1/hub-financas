use app::jobs::{FetchAssetLogo, SyncBrapiQuotes, SyncCoinGeckoLogos};
use app::models::{Asset, AssetClass, PositionDaily, PriceSource};
use app::services::logos::{self, LOGO_CACHE_CONTROL, LOGO_CSP, MAX_LOGO_BYTES};
use app::testing::{self, via_proxy};
use laravel::http::client;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::storage;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, civil::date};

const NOW: &str = "2026-12-14T14:00:00Z";
const VALID_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDRfake-png-payload";
const VALID_JPEG: &[u8] = b"\xFF\xD8\xFF\xE0\x00\x10JFIFfake-jpeg-payload";
const VALID_WEBP: &[u8] = b"RIFF\x20\x00\x00\x00WEBPfake-webp-payload";
const VALID_SVG: &[u8] =
    br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><circle cx="16" cy="16" r="14" fill="#008759"/></svg>"##;

fn configured() -> Application {
    testing::configure()
        .with_envs([
            ("BRAPI_TOKEN", "fixture-brapi"),
            ("BRAPI_BASE_URL", "https://brapi.example/api"),
            ("COINGECKO_API_KEY", "fixture-cg"),
            ("COINGECKO_BASE_URL", "https://coingecko.example/api/v3"),
        ])
        .create()
}

#[laravel::test]
async fn fetch_asset_logo_downloads_valid_formats_and_replaces_old_file(app: Application) {
    app.travel_to(stamp(NOW));
    let disk = storage::fake("local").unwrap();
    let stock = create!(Asset {
        symbol: "PETR4",
        name: "Petrobras",
        class: AssetClass::Stock,
        price_source: PriceSource::Brapi,
    })
    .await
    .unwrap();

    let http = client::fake()
        .with(
            "https://icons.brapi.dev/icons/PETR4.svg",
            client::response()
                .header("content-type", "image/svg+xml; charset=utf-8")
                .body(VALID_SVG),
        )
        .with(
            "https://coin-images.coingecko.com/coins/images/1/large/bitcoin.png",
            client::response().header("content-type", "image/png").body(VALID_PNG),
        )
        .with(
            "https://assets.coingecko.com/coins/images/2/large/eth.jpg",
            client::response().header("content-type", "image/jpeg").body(VALID_JPEG),
        )
        .with(
            "https://assets.coingecko.com/coins/images/3/large/sol.webp",
            client::response().header("content-type", "image/webp").body(VALID_WEBP),
        )
        .prevent_stray_requests();

    app.job(FetchAssetLogo {
        asset_id: stock.id,
        url: "https://icons.brapi.dev/icons/PETR4.svg".into(),
        source: "brapi".into(),
    })
    .await
    .assert_succeeded();

    let updated = Asset::find_or_fail(stock.id).await.unwrap();
    let first_path = updated.logo_path.clone().unwrap();
    assert!(first_path.starts_with(&format!("logos/assets/{}-", stock.id)));
    assert!(first_path.ends_with(".svg"));
    assert_eq!(updated.logo_source.as_deref(), Some("brapi"));
    assert_eq!(updated.logo_fetched_at, Some(stamp(NOW)));
    disk.assert_exists(&first_path).await;
    disk.assert_contents(&first_path, VALID_SVG).await;

    // Re-fetch with a different file replaces and deletes the old stored logo.
    app.job(FetchAssetLogo {
        asset_id: stock.id,
        url: "https://coin-images.coingecko.com/coins/images/1/large/bitcoin.png".into(),
        source: "coingecko".into(),
    })
    .await
    .assert_succeeded();
    let second = Asset::find_or_fail(stock.id).await.unwrap();
    let second_path = second.logo_path.clone().unwrap();
    assert!(second_path.ends_with(".png"));
    disk.assert_exists(&second_path).await;
    disk.assert_missing(&first_path).await;

    // JPEG and WebP also pass validation.
    for (url, expected_ext, expected_bytes) in [
        (
            "https://assets.coingecko.com/coins/images/2/large/eth.jpg",
            ".jpg",
            VALID_JPEG,
        ),
        (
            "https://assets.coingecko.com/coins/images/3/large/sol.webp",
            ".webp",
            VALID_WEBP,
        ),
    ] {
        app.job(FetchAssetLogo {
            asset_id: stock.id,
            url: url.into(),
            source: "coingecko".into(),
        })
        .await
        .assert_succeeded();
        let current = Asset::find_or_fail(stock.id).await.unwrap();
        let path = current.logo_path.unwrap();
        assert!(path.ends_with(expected_ext));
        disk.assert_contents(&path, expected_bytes).await;
    }

    http.assert_sent_count(4);
}

#[laravel::test]
async fn fetch_asset_logo_rejects_disallowed_hosts_and_insecure_urls_without_network(app: Application) {
    let _disk = storage::fake("local").unwrap();
    let stock = create!(Asset {
        symbol: "VALE3",
        name: "Vale",
        class: AssetClass::Stock,
        price_source: PriceSource::Brapi,
    })
    .await
    .unwrap();
    let http = client::fake().prevent_stray_requests();

    for bad_url in [
        "http://icons.brapi.dev/icons/VALE3.svg",
        "https://evil.example/VALE3.svg",
        "https://icons.brapi.dev.evil.example/VALE3.svg",
        "https://icons.brapi.dev:8443/icons/VALE3.svg",
        "https://user:pass@icons.brapi.dev/icons/VALE3.svg",
        "https://127.0.0.1/logo.png",
        "not-a-url",
    ] {
        app.job(FetchAssetLogo {
            asset_id: stock.id,
            url: bad_url.into(),
            source: "brapi".into(),
        })
        .await
        .assert_succeeded();
    }

    http.assert_nothing_sent();
    let reloaded = Asset::find_or_fail(stock.id).await.unwrap();
    assert!(reloaded.logo_path.is_none());
    assert!(reloaded.logo_fetched_at.is_none());
}

#[laravel::test]
async fn fetch_asset_logo_rejects_invalid_content_type_payload_redirect_and_oversized_body(app: Application) {
    let _disk = storage::fake("local").unwrap();
    let stock = create!(Asset {
        symbol: "ITUB4",
        name: "Itaú",
        class: AssetClass::Stock,
        price_source: PriceSource::Brapi,
    })
    .await
    .unwrap();

    let mut oversized_png = VALID_PNG.to_vec();
    oversized_png.resize(MAX_LOGO_BYTES + 1, b'A');
    let malicious_svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;

    let http = client::fake()
        .with(
            "https://icons.brapi.dev/icons/html.svg",
            client::response()
                .header("content-type", "text/html")
                .body("<html>nope</html>"),
        )
        .with(
            "https://icons.brapi.dev/icons/bad-magic.png",
            client::response()
                .header("content-type", "image/png")
                .body("not-really-a-png"),
        )
        .with(
            "https://icons.brapi.dev/icons/xss.svg",
            client::response()
                .header("content-type", "image/svg+xml")
                .body(malicious_svg.as_slice()),
        )
        .with(
            "https://icons.brapi.dev/icons/huge.png",
            client::response()
                .header("content-type", "image/png")
                .body(oversized_png),
        )
        .with(
            "https://icons.brapi.dev/icons/huge-header.png",
            client::response()
                .header("content-type", "image/png")
                .header("content-length", &(MAX_LOGO_BYTES + 10).to_string())
                .body(VALID_PNG),
        )
        .with("https://icons.brapi.dev/icons/missing.svg", 404)
        .with(
            "https://icons.brapi.dev/icons/redirect.svg",
            client::response()
                .status(302)
                .header("location", "http://169.254.169.254/latest/meta-data"),
        )
        .prevent_stray_requests();

    for url in [
        "https://icons.brapi.dev/icons/html.svg",
        "https://icons.brapi.dev/icons/bad-magic.png",
        "https://icons.brapi.dev/icons/xss.svg",
        "https://icons.brapi.dev/icons/huge.png",
        "https://icons.brapi.dev/icons/huge-header.png",
        "https://icons.brapi.dev/icons/missing.svg",
        "https://icons.brapi.dev/icons/redirect.svg",
    ] {
        app.job(FetchAssetLogo {
            asset_id: stock.id,
            url: url.into(),
            source: "brapi".into(),
        })
        .await
        .assert_succeeded();
    }

    http.assert_sent_count(7);
    let reloaded = Asset::find_or_fail(stock.id).await.unwrap();
    assert!(reloaded.logo_path.is_none());
}

#[laravel::test]
async fn fixed_income_and_cdi_box_assets_never_fetch_external_logos(app: Application) {
    let _disk = storage::fake("local").unwrap();
    let tesouro = create!(Asset {
        symbol: "TESOURO-SELIC",
        name: "Tesouro Selic",
        class: AssetClass::FixedIncome,
        price_source: PriceSource::Manual,
    })
    .await
    .unwrap();
    let http = client::fake().prevent_stray_requests();

    app.job(FetchAssetLogo {
        asset_id: tesouro.id,
        url: "https://icons.brapi.dev/icons/TESOURO.svg".into(),
        source: "brapi".into(),
    })
    .await
    .assert_succeeded();

    http.assert_nothing_sent();
    assert!(Asset::find_or_fail(tesouro.id).await.unwrap().logo_path.is_none());
}

#[laravel::test]
async fn logo_route_requires_proxy_auth_and_serves_security_and_cache_headers(app: Application) {
    let disk = storage::fake("local").unwrap();
    let svg_asset = create!(Asset {
        symbol: "WEGE3",
        name: "WEG",
        class: AssetClass::Stock,
        price_source: PriceSource::Brapi,
    })
    .await
    .unwrap();
    let png_asset = create!(Asset {
        symbol: "BTC",
        name: "Bitcoin",
        class: AssetClass::Crypto,
        price_source: PriceSource::Coingecko,
    })
    .await
    .unwrap();
    let no_logo = create!(Asset {
        symbol: "SEML3",
        name: "Sem Logo",
        class: AssetClass::Stock,
        price_source: PriceSource::Manual,
    })
    .await
    .unwrap();

    let svg_path = format!("logos/assets/{}-abcdef123456.svg", svg_asset.id);
    let png_path = format!("logos/assets/{}-123456abcdef.png", png_asset.id);
    disk.put(&svg_path, VALID_SVG).await.unwrap();
    disk.put(&png_path, VALID_PNG).await.unwrap();

    let mut svg_asset = svg_asset;
    update!(svg_asset {
        logo_path: svg_path.clone(),
        logo_source: "brapi"
    })
    .await
    .unwrap();
    let mut png_asset = png_asset;
    update!(png_asset {
        logo_path: png_path.clone(),
        logo_source: "coingecko"
    })
    .await
    .unwrap();

    // Sem cabeçalhos do proxy: 401.
    app.get(format!("/assets/{}/logo", svg_asset.id))
        .await
        .assert_unauthorized();

    // SVG com headers de segurança e cache longo.
    let svg_response = via_proxy(app.get(format!("/assets/{}/logo", svg_asset.id))).await;
    svg_response
        .assert_ok()
        .assert_header("content-type", "image/svg+xml")
        .assert_header("content-security-policy", LOGO_CSP)
        .assert_header("x-content-type-options", "nosniff")
        .assert_header("cache-control", LOGO_CACHE_CONTROL);
    assert_eq!(svg_response.text(), std::str::from_utf8(VALID_SVG).unwrap());

    // PNG com headers corretos.
    let png_response = via_proxy(app.get(format!("/assets/{}/logo", png_asset.id))).await;
    png_response
        .assert_ok()
        .assert_header("content-type", "image/png")
        .assert_header("content-security-policy", LOGO_CSP)
        .assert_header("x-content-type-options", "nosniff")
        .assert_header("cache-control", LOGO_CACHE_CONTROL);
    assert!(png_response.text().contains("IHDRfake-png-payload"));

    // Ativo sem logo -> 404.
    via_proxy(app.get(format!("/assets/{}/logo", no_logo.id)))
        .await
        .assert_not_found();

    // Ativo excluído -> 404.
    update!(svg_asset {
        deleted_at: laravel::now()
    })
    .await
    .unwrap();
    via_proxy(app.get(format!("/assets/{}/logo", svg_asset.id)))
        .await
        .assert_not_found();

    // Props de /assets, / e /transactions expõem logo_url (e nunca logo_path interno).
    let expected_url = logos::url_for(png_asset.id, Some(&png_path)).unwrap();
    assert_eq!(expected_url, format!("/assets/{}/logo?v=123456abcdef", png_asset.id));
    for (route, component) in [
        ("/assets", "Assets/Index"),
        ("/", "Overview"),
        ("/transactions", "Transactions/Index"),
    ] {
        via_proxy(app.get(route))
            .await
            .assert_ok()
            .assert_inertia()
            .component(component)
            .equals("assets.0.symbol", "BTC")
            .equals("assets.0.logo_url", &expected_url)
            .missing("assets.0.logo_path");
    }
}

#[laravel::test(app = configured)]
async fn brapi_quote_sync_downloads_logo_from_logourl_without_extra_quota(app: Application) {
    app.travel_to(stamp(NOW));
    let disk = storage::fake("local").unwrap();
    let held = create!(Asset {
        symbol: "PETR4",
        name: "Petrobras",
        class: AssetClass::Stock,
        price_source: PriceSource::Brapi,
    })
    .await
    .unwrap();
    create!(PositionDaily {
        asset_id: held.id,
        on_date: date(2026, 12, 1),
        quantity: Decimal::from(10),
        total_cost: Decimal::default(),
        avg_price: Decimal::default(),
    })
    .await
    .unwrap();

    let http = client::fake()
        .with(
            "brapi.example/api/quote/PETR4*",
            json!({
                "results": [{
                    "symbol": "PETR4",
                    "currency": "BRL",
                    "regularMarketPrice": "38.50",
                    "regularMarketTime": NOW,
                    "logourl": "https://icons.brapi.dev/icons/PETR4.svg",
                    "historicalDataPrice": []
                }]
            }),
        )
        .with(
            "https://icons.brapi.dev/icons/PETR4.svg",
            client::response()
                .header("content-type", "image/svg+xml")
                .body(VALID_SVG),
        )
        .prevent_stray_requests();

    // Primeira rodada: busca cotação + baixa logo.
    app.job(SyncBrapiQuotes { force: false }).await.assert_succeeded();
    let asset = Asset::find_or_fail(held.id).await.unwrap();
    let stored_path = asset.logo_path.clone().unwrap();
    disk.assert_exists(&stored_path).await;
    assert_eq!(asset.logo_source.as_deref(), Some("brapi"));

    // Segunda rodada no mesmo mês: busca apenas cotação, sem baixar logo novamente.
    app.job(SyncBrapiQuotes { force: false }).await.assert_succeeded();
    http.assert_sent_count(3); // 2x quote + 1x logo

    // Carteira expõe logo_url.
    via_proxy(app.get("/portfolio"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Portfolio/Index")
        .equals(
            "holdings.0.logo_url",
            logos::url_for(held.id, Some(&stored_path)).unwrap(),
        );
}

#[laravel::test(app = configured)]
async fn coingecko_logo_sync_batches_markets_and_skips_fresh_logos(app: Application) {
    app.travel_to(stamp(NOW));
    let disk = storage::fake("local").unwrap();
    let btc = create!(Asset {
        symbol: "BTC",
        name: "Bitcoin",
        class: AssetClass::Crypto,
        price_source: PriceSource::Coingecko,
    })
    .await
    .unwrap();
    let eth = create!(Asset {
        symbol: "ETH",
        name: "Ethereum",
        class: AssetClass::Crypto,
        price_source: PriceSource::Coingecko,
    })
    .await
    .unwrap();

    let http = client::fake()
        .with(
            "coingecko.example/api/v3/coins/markets*",
            json!([
                {"id": "bitcoin", "image": "https://coin-images.coingecko.com/coins/images/1/large/bitcoin.png?1696501400"},
                {"id": "ethereum", "image": "https://coin-images.coingecko.com/coins/images/279/large/ethereum.png"}
            ]),
        )
        .with(
            "https://coin-images.coingecko.com/coins/images/1/large/bitcoin.png*",
            client::response()
                .header("content-type", "image/png")
                .body(VALID_PNG),
        )
        .with(
            "https://coin-images.coingecko.com/coins/images/279/large/ethereum.png",
            client::response()
                .header("content-type", "image/png")
                .body(VALID_PNG),
        )
        .prevent_stray_requests();

    app.job(SyncCoinGeckoLogos).await.assert_succeeded();
    http.assert_sent_count(3); // 1x /coins/markets + 2x image downloads

    for id in [btc.id, eth.id] {
        let asset = Asset::find_or_fail(id).await.unwrap();
        let path = asset.logo_path.unwrap();
        assert_eq!(asset.logo_source.as_deref(), Some("coingecko"));
        disk.assert_exists(&path).await;
    }

    // Segunda execução logo em seguida: nenhuma chamada HTTP!
    app.job(SyncCoinGeckoLogos).await.assert_succeeded();
    http.assert_sent_count(3);
}

fn stamp(value: &str) -> Timestamp {
    value.parse().unwrap()
}
