use jiff::Timestamp;
use providers::ProviderError;
use providers::brapi::{BrapiClient, BrapiRange};
use providers::coingecko::CoinGeckoClient;
use providers::http::{Response, Transport, Url};
use rust_decimal::Decimal;

struct CoinGeckoFixture;

impl Transport for CoinGeckoFixture {
    async fn get(&self, url: Url, headers: &[(&str, &str)]) -> Result<Response<Vec<u8>>, ProviderError> {
        assert_eq!(headers, &[("x-cg-demo-api-key", "fixture")]);
        match url.path() {
            "/api/v3/simple/price" => {
                assert_eq!(
                    url.query_pairs().find(|(key, _)| key == "vs_currencies").unwrap().1,
                    "brl,usd"
                );
                let body = br#"{"bitcoin":{"brl":123456.123456789123456789,"usd":2.123456789123456789e4}}"#;
                Ok(Response::new(body.to_vec()))
            }
            "/api/v3/coins/markets" => {
                assert_eq!(
                    url.query_pairs().find(|(key, _)| key == "vs_currency").unwrap().1,
                    "brl"
                );
                assert_eq!(
                    url.query_pairs().find(|(key, _)| key == "ids").unwrap().1,
                    "bitcoin,ethereum"
                );
                let body = br#"[
                    {"id":"bitcoin","image":"https://coin-images.coingecko.com/coins/images/1/large/bitcoin.png"},
                    {"id":"ethereum","image":"  "}
                ]"#;
                Ok(Response::new(body.to_vec()))
            }
            path => panic!("unexpected path: {path}"),
        }
    }
}

struct BrapiFixture(&'static [u8]);

impl Transport for BrapiFixture {
    async fn get(&self, url: Url, headers: &[(&str, &str)]) -> Result<Response<Vec<u8>>, ProviderError> {
        assert_eq!(url.path(), "/api/quote/PETR4");
        assert_eq!(headers, &[("authorization", "Bearer fixture")]);
        Ok(Response::new(self.0.to_vec()))
    }
}

#[tokio::test]
async fn preserves_exact_brl_and_usd_decimal_wire_values() {
    let client = CoinGeckoClient {
        transport: CoinGeckoFixture,
        base_url: "https://example.test/api/v3".into(),
        api_key: "fixture".into(),
    };
    let prices = client.current(&["bitcoin".to_owned()]).await.unwrap();
    assert_eq!(
        prices["bitcoin"].brl,
        Some("123456.123456789123456789".parse::<Decimal>().unwrap())
    );
    assert_eq!(
        prices["bitcoin"].usd,
        Some("21234.56789123456789".parse::<Decimal>().unwrap())
    );
}

#[tokio::test]
async fn decodes_coingecko_market_images_skipping_empty_entries() {
    let client = CoinGeckoClient {
        transport: CoinGeckoFixture,
        base_url: "https://example.test/api/v3".into(),
        api_key: "fixture".into(),
    };
    let images = client
        .market_images(&["bitcoin".to_owned(), "ethereum".to_owned()])
        .await
        .unwrap();
    assert_eq!(images.len(), 1);
    assert_eq!(
        images.get("bitcoin").map(String::as_str),
        Some("https://coin-images.coingecko.com/coins/images/1/large/bitcoin.png")
    );
}

#[tokio::test]
async fn decodes_brapi_logourl_and_camel_case_alias() {
    let now: Timestamp = "2026-12-14T14:00:00Z".parse().unwrap();
    for payload in [
        br#"{"results":[{"symbol":"PETR4","currency":"BRL","regularMarketPrice":"38.10","logourl":"https://icons.brapi.dev/icons/PETR4.svg"}]}"#.as_slice(),
        br#"{"results":[{"symbol":"PETR4","currency":"BRL","regularMarketPrice":"38.10","logoUrl":"https://icons.brapi.dev/icons/PETR4.svg"}]}"#.as_slice(),
    ] {
        let client = BrapiClient {
            transport: BrapiFixture(payload),
            base_url: "https://example.test/api".into(),
            token: "fixture".into(),
        };
        let attempt = client.fetch_ticker("PETR4", BrapiRange::Recent, || now).await.unwrap();
        let quote = attempt.quote.unwrap();
        assert_eq!(
            quote.logo_url.as_deref(),
            Some("https://icons.brapi.dev/icons/PETR4.svg")
        );
    }
}
