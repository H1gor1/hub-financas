use providers::ProviderError;
use providers::coingecko::CoinGeckoClient;
use providers::http::{Response, Transport, Url};
use rust_decimal::Decimal;

struct CoinGeckoFixture;

impl Transport for CoinGeckoFixture {
    async fn get(&self, url: Url, headers: &[(&str, &str)]) -> Result<Response<Vec<u8>>, ProviderError> {
        assert_eq!(url.path(), "/api/v3/simple/price");
        assert_eq!(
            url.query_pairs().find(|(key, _)| key == "vs_currencies").unwrap().1,
            "brl,usd"
        );
        assert_eq!(headers, &[("x-cg-demo-api-key", "fixture")]);
        let body = br#"{"bitcoin":{"brl":123456.123456789123456789,"usd":2.123456789123456789e4}}"#;
        Ok(Response::new(body.to_vec()))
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
