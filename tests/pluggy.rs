use app::{config::services::Pluggy, services::pluggy, testing::via_proxy};
use laravel::{
    http::{Method, client},
    testing::prelude::*,
};
use providers::ProviderError;

const ID: &str = "aaaa1111-bbbb-4444-aaaa-aaaa11111111";

fn configured() -> Application {
    app::testing::configure()
        .with_envs([
            ("APP_URL", "https://app.invalid"),
            ("PLUGGY_CLIENT_ID", "synthetic-id"),
            ("PLUGGY_CLIENT_SECRET", "synthetic-secret"),
        ])
        .create()
}

#[laravel::test(app = configured)]
async fn renews_key_and_retries_rate_limit_across_cursor_pages(app: Application) {
    let http = client::fake()
        .with(
            "api.pluggy.ai/auth",
            client::sequence()
                .push(json!({
                    "apiKey": "old"
                }))
                .push(json!({
                    "apiKey": "fresh"
                })),
        )
        .with(
            "api.pluggy.ai/v2/transactions?accountId=a",
            client::sequence()
                .push(client::response().status(401).body(""))
                .push(client::response().status(429).header("retry-after", "0").body(""))
                .push(json!({
                    "results": [],
                    "next": "?accountId=a&after=xyz%3D"
                })),
        )
        .with(
            "api.pluggy.ai/v2/transactions?accountId=a&after=xyz%3D",
            json!({
                "results": [
                    {
                        "id": "tx1",
                        "accountId": "a",
                        "date": "2026-05-04T15:00:00Z",
                        "description": "Livro",
                        "amount": -17.25,
                        "currencyCode": "BRL",
                        "type": "DEBIT",
                        "status": "POSTED"
                    }
                ],
                "next": null
            }),
        )
        .prevent_stray_requests();
    let config = app.config().section::<Pluggy>();
    let mut client = pluggy::client(config).unwrap();
    let rows = client.transactions("a").await.unwrap();
    assert_eq!(rows[0].amount.to_string(), "-17.25");
    http.assert_sent_count(6);
    http.assert_sent(|r| {
        r.method() == Method::GET && r.has_header("X-API-KEY", "fresh") && r.url().ends_with("after=xyz%3D")
    });
    assert!(!format!("{config:?} {client:?}").contains("synthetic"));
    assert!(!format!("{client:?}").contains("fresh"));
}

#[laravel::test(app = configured)]
async fn expired_key_is_renewed_only_once(app: Application) {
    let http = client::fake()
        .with(
            "api.pluggy.ai/auth",
            json!({
                "apiKey": "fake"
            }),
        )
        .with("api.pluggy.ai/v2/items", client::response().status(401).body("secret"))
        .prevent_stray_requests();
    let mut client = pluggy::client(app.config().section::<Pluggy>()).unwrap();
    assert!(matches!(client.items().await, Err(ProviderError::Unauthorized)));
    http.assert_sent_count(4);
}

#[laravel::test(app = configured)]
async fn rejects_redirects_paths_and_foreign_cursors(app: Application) {
    let http = client::fake()
        .with(
            "api.pluggy.ai/auth",
            json!({
                "apiKey": "fake"
            }),
        )
        .with(
            "api.pluggy.ai/v2/items",
            client::sequence()
                .push(
                    client::response()
                        .status(302)
                        .header("location", "https://other.invalid")
                        .body(""),
                )
                .push(json!({
                    "results": [],
                    "next": "https://other.invalid"
                })),
        )
        .prevent_stray_requests();
    let mut client = pluggy::client(app.config().section::<Pluggy>()).unwrap();
    assert!(matches!(client.item("../other").await, Err(ProviderError::Url)));
    assert!(matches!(client.items().await, Err(ProviderError::Http(302))));
    assert!(matches!(client.items().await, Err(ProviderError::Decode(_))));
    http.assert_sent_count(3);
}

#[laravel::test(app = configured)]
async fn snapshot_pages_accounts_and_preserves_raw_fields(app: Application) {
    let http = client::fake()
        .with(
            "api.pluggy.ai/auth",
            json!({
                "apiKey": "fake"
            }),
        )
        .with(
            "api.pluggy.ai/accounts?itemId=a&pageSize=500&page=1",
            json!({
                "page": 1,
                "totalPages": 2,
                "results": [
                    {
                        "id": "b",
                        "itemId": "a",
                        "type": "BANK",
                        "subtype": "SAVINGS_ACCOUNT",
                        "name": "Reserva",
                        "currencyCode": "BRL",
                        "balance": 20.5
                    }
                ]
            }),
        )
        .with(
            "api.pluggy.ai/accounts?itemId=a&pageSize=500&page=2",
            json!({
                "page": 2,
                "totalPages": 2,
                "results": [
                    {
                        "id": "c",
                        "itemId": "a",
                        "type": "CREDIT",
                        "subtype": "CREDIT_CARD",
                        "name": "Cartão",
                        "currencyCode": "BRL",
                        "balance": 4
                    }
                ]
            }),
        )
        .with(
            "api.pluggy.ai/v2/transactions?accountId=*",
            json!({
                "next": null,
                "results": []
            }),
        )
        .with(
            "api.pluggy.ai/bills?accountId=c&pageSize=500&page=1",
            json!({
                "page": 1,
                "totalPages": 1,
                "results": [
                    {
                        "id": "bill",
                        "payments": []
                    }
                ]
            }),
        )
        .with(
            "api.pluggy.ai/v2/investments?itemId=a",
            json!({
                "next": null,
                "results": [
                    {
                        "code": "ABC",
                        "extra": "preservado"
                    }
                ]
            }),
        )
        .prevent_stray_requests();
    let mut client = pluggy::client(app.config().section::<Pluggy>()).unwrap();
    let dump = client.snapshot("a").await.unwrap();
    assert!(dump.accounts[0].bills.is_empty());
    assert!(dump.accounts[1].bills[0].get().contains("payments"));
    assert!(dump.investments[0].get().contains("preservado"));
    http.assert_sent_count(7);
}

#[laravel::test(app = configured)]
async fn proxy_guards_connect_and_item_is_verified_and_upserted(app: Application) {
    let http=client::fake().with("api.pluggy.ai/auth",json!({
    "apiKey": "private"
}))
        .with("api.pluggy.ai/connectors?isOpenFinance=true",json!({
    "page": 1,
    "totalPages": 1,
    "results": [
        {
            "id": 10,
            "name": "Banco Azul",
            "isOpenFinance": true
        },
        {
            "id": 20,
            "name": "Outro"
        }
    ]
}))
        .with("api.pluggy.ai/connect_token",json!({
    "accessToken": "public-connect"
}))
        .with("api.pluggy.ai/items/*",json!({"id":ID,"status":"UPDATED","connector":{"id":10,"name":"Banco Azul"},"lastUpdatedAt":"2026-12-14T15:15:00Z"}))
        .prevent_stray_requests();
    app.post("/connections/token").await.assert_status(401);
    via_proxy(app.post("/connections/token"))
        .json(json!({}))
        .await
        .assert_ok()
        .assert_header("cache-control", "no-store")
        .assert_json_path("token.accessToken", "public-connect")
        .assert_json_count_at("connectorIds", 1);
    for _ in 0..2 {
        via_proxy(app.post("/connections"))
            .json(json!({"item_id":ID,"status":"forged"}))
            .await
            .assert_redirect_to("/connections");
    }
    let response = via_proxy(app.get("/connections")).await;
    let page = response.assert_ok().assert_inertia();
    page.component("Connections/Index");
    assert_eq!(page.prop("connections.0.status"), Some(&json!("UPDATED")));
    assert_eq!(page.prop("connections.1"), None);
    via_proxy(app.post("/connections/token"))
        .json(json!({"item_id":ID}))
        .await
        .assert_ok();
    http.assert_sent_count(10);
    http.assert_sent(|r| {
        r.url().ends_with("/connect_token")
            && r.method() == Method::POST
            && r.json::<serde_json::Value>().unwrap()["options"]["oauthRedirectUri"]
                == "https://app.invalid/connections?retorno=pluggy"
            && r.json::<serde_json::Value>().unwrap()["itemId"] == ID
    });
}

#[laravel::test(app = configured)]
async fn dump_uses_registered_items_when_listing_is_restricted(app: Application) {
    use std::os::unix::fs::PermissionsExt;
    app.freeze_time();
    let http = client::fake()
        .with("api.pluggy.ai/auth", json!({"apiKey":"private-key"}))
        .with("api.pluggy.ai/items/*", json!({"id":ID,"status":"UPDATED"}))
        .with("api.pluggy.ai/v2/items", client::response().status(403).body(""))
        .with(
            "api.pluggy.ai/accounts?*",
            json!({"page":1,"totalPages":0,"results":[]}),
        )
        .with("api.pluggy.ai/v2/investments?*", json!({"next":null,"results":[]}))
        .prevent_stray_requests();
    via_proxy(app.post("/connections"))
        .json(json!({"item_id":ID}))
        .await
        .assert_redirect();
    app.command("pluggy:dump").await.assert_successful();
    let path = format!(
        ".superpowers/sdd/fase-3/pluggy-dump/pluggy-{}.json",
        laravel::now().timestamp().as_millisecond()
    );
    let data = std::fs::read_to_string(&path).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    std::fs::remove_file(path).unwrap();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&data).unwrap(),
        json!([{"item_id":ID,"accounts":[],"investments":[]}])
    );
    http.assert_sent_count(6);
}
