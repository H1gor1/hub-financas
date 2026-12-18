use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
    routing::post,
};
use patrimonio_mcp::{Tokens, protect, router};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio_postgres::{Client, NoTls};
use tower::ServiceExt;

#[tokio::test]
async fn missing_or_wrong_bearer_returns_401() {
    let app = protect(
        Router::new().route("/mcp", post(|| async {})),
        Tokens::new(None, Some("synthetic")),
    );
    for authorization in [None, Some("Bearer wrong"), Some("Basic synthetic")] {
        let mut req = Request::post("/mcp");
        if let Some(value) = authorization {
            req = req.header("Authorization", value);
        }
        let response = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()["www-authenticate"], "Bearer");
    }
}

async fn database() -> Arc<Client> {
    let url = std::env::var("MCP_TEST_DATABASE_URL").unwrap();
    let (db, connection) = tokio_postgres::connect(&url, NoTls).await.unwrap();
    tokio::spawn(connection);
    // A role é global ao cluster. Serializa sua criação e desfaz tudo ao desconectar.
    db.batch_execute("BEGIN; SELECT pg_advisory_xact_lock(8708091);")
        .await
        .unwrap();
    db.batch_execute(include_str!("../../../deploy/postgres/init-ro.sql"))
        .await
        .unwrap();
    Arc::new(db)
}

#[tokio::test]
#[ignore = "requer PostgreSQL migrado e descartável (MCP_TEST_DATABASE_URL)"]
async fn readonly_role_rejects_write_and_cannot_read_sessions() {
    let db = database().await;
    db.batch_execute("SET LOCAL SESSION AUTHORIZATION patrimonio_ro; SELECT id FROM assets")
        .await
        .unwrap();
    assert!(patrimonio_mcp::is_readonly(&db).await.unwrap());
    for sql in [
        "INSERT INTO assets DEFAULT VALUES",
        "UPDATE assets SET name='x'",
        "DELETE FROM assets",
        "SELECT * FROM sessions",
        "SELECT * FROM users",
    ] {
        db.batch_execute("SAVEPOINT attempt").await.unwrap();
        let error = db.batch_execute(sql).await.unwrap_err();
        assert_eq!(error.code().unwrap().code(), "42501", "{sql}");
        db.batch_execute("ROLLBACK TO attempt").await.unwrap();
    }
}

async fn status(app: &Router, token: &str) -> StatusCode {
    let req = Request::post("/mcp")
        .header("Authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    app.clone().oneshot(req).await.unwrap().status()
}

#[tokio::test]
#[ignore = "requer PostgreSQL migrado e descartável (MCP_TEST_DATABASE_URL)"]
async fn table_tokens_are_checked_and_legacy_still_works() {
    let db = database().await;
    // `expires_at` é `timestamp` sem fuso, em UTC (como o app grava).
    db.batch_execute(
        "INSERT INTO mcp_tokens(name, token_hash, prefix, expires_at, revoked_at) VALUES
        ('ativo', encode(sha256('pmcp_ativo'), 'hex'), 'pmcp_at', (now() AT TIME ZONE 'UTC') + interval '1 day', NULL),
        ('sem validade', encode(sha256('pmcp_sempre'), 'hex'), 'pmcp_se', NULL, NULL),
        ('revogado', encode(sha256('pmcp_revogado'), 'hex'), 'pmcp_re', NULL, now() AT TIME ZONE 'UTC'),
        ('expirado', encode(sha256('pmcp_expirado'), 'hex'), 'pmcp_ex', (now() AT TIME ZONE 'UTC') - interval '1 minute', NULL);
        SET LOCAL ROLE patrimonio_ro;",
    )
    .await
    .unwrap();
    let app = protect(
        Router::new().route("/mcp", post(|| async {})),
        Tokens::new(Some(db), Some("legado")),
    );
    for (token, expected) in [
        ("pmcp_ativo", StatusCode::OK),
        ("pmcp_sempre", StatusCode::OK),
        ("legado", StatusCode::OK),
        ("pmcp_revogado", StatusCode::UNAUTHORIZED),
        ("pmcp_expirado", StatusCode::UNAUTHORIZED),
        ("pmcp_inexistente", StatusCode::UNAUTHORIZED),
    ] {
        assert_eq!(status(&app, token).await, expected, "{token}");
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL migrado e descartável (MCP_TEST_DATABASE_URL)"]
async fn token_created_after_the_cache_loaded_works_without_waiting_the_ttl() {
    let db = database().await;
    db.batch_execute("SET LOCAL ROLE patrimonio_ro").await.unwrap();
    let app = protect(
        Router::new().route("/mcp", post(|| async {})),
        Tokens::new(Some(db.clone()), None),
    );
    assert_eq!(status(&app, "pmcp_novo").await, StatusCode::UNAUTHORIZED);

    db.batch_execute(
        "RESET ROLE;
        INSERT INTO mcp_tokens(name, token_hash, prefix) VALUES ('novo', encode(sha256('pmcp_novo'), 'hex'), 'pmcp_no');
        SET LOCAL ROLE patrimonio_ro;",
    )
    .await
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(status(&app, "pmcp_novo").await, StatusCode::OK);
}

async fn rpc(app: &Router, method: &str, mut params: Value) -> Value {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientInfo":{"name":"test","version":"1"},
        "io.modelcontextprotocol/clientCapabilities":{}
    });
    let mut builder = Request::post("/mcp")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", method);
    if let Some(name) = params["name"].as_str() {
        builder = builder.header("Mcp-Name", name);
    }
    let req = builder
        .header("Host", "patrimonio.higorlino.dev")
        .header("Authorization", "Bearer synthetic")
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .body(Body::from(
            json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string(),
        ))
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let bytes = to_bytes(response.into_body(), 100000).await.unwrap();
    let reply: Value = serde_json::from_slice(&bytes).expect("JSON-RPC");
    assert!(
        reply.get("error").is_none() && reply["result"]["isError"] != true,
        "{reply}"
    );
    reply["result"].clone()
}

#[tokio::test]
#[ignore = "requer PostgreSQL migrado e descartável (MCP_TEST_DATABASE_URL)"]
async fn valid_bearer_lists_and_calls_portfolio_tools() {
    let db = database().await;
    db.batch_execute("
    INSERT INTO institutions(id,name,kind) VALUES(81,'Teste','bank');
    INSERT INTO accounts(id,institution_id,name,kind) VALUES(71,81,'Conta teste','checking');
    INSERT INTO accounts(id,institution_id,name,kind,excluded_from_net_worth) VALUES(72,81,'De terceiros','savings',true);
    INSERT INTO assets(id,symbol,name,class) VALUES(61,'ABC3','Teste','stock'),(62,'XYZ','Outro','crypto');
    INSERT INTO positions_daily(asset_id,on_date,quantity,total_cost,avg_price) VALUES
    (61,'2025-01-01',2,10,5),(62,'2025-01-01',1,9,9);
    INSERT INTO positions_daily(asset_id,account_id,on_date,quantity,total_cost,avg_price) VALUES
    (61,72,'2025-01-01',1,5,5);
    INSERT INTO prices(asset_id,on_date,close,currency,source,fetched_at) VALUES(61,'2025-01-02',7,'BRL','manual',now());
    INSERT INTO news_items(asset_id,kind,title,url,summary,content_hash) VALUES
    (61,'search','Comunicado ABC3','https://news.example/abc3','Trecho','h1'),(62,'search','Outro','https://news.example/xyz','','h2');
    INSERT INTO transactions(account_id,trade_date,kind,gross_amount) VALUES
    (71,'2025-01-01','contribution',10),(71,'2025-02-01','withdrawal',4),
    (72,'2025-01-01','contribution',100);
    SET LOCAL ROLE patrimonio_ro;").await.unwrap();
    let app = router(db, Some("synthetic"));
    let cross_origin = Request::post("/mcp")
        .header("Host", "patrimonio.higorlino.dev")
        .header("Origin", "https://untrusted.example")
        .header("Authorization", "Bearer synthetic")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.clone().oneshot(cross_origin).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let listed = rpc(&app, "tools/list", json!({})).await;
    assert_eq!(listed["tools"].as_array().unwrap().len(), 7);
    for (name, args) in [
        ("portfolio_summary", json!({})),
        ("portfolio_holdings", json!({})),
        (
            "recent_transactions",
            json!({"account":71,"from":"2025-01-01","to":"2025-01-31"}),
        ),
        ("recent_quotes", json!({})),
        ("asset_detail", json!({"symbol":"abc3"})),
        ("recent_news", json!({"symbol":"abc3"})),
        ("system_status", json!({})),
    ] {
        let result = rpc(&app, "tools/call", json!({"name":name,"arguments":args})).await;
        let data: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        match name {
            "portfolio_summary" => {
                // Metade do ABC3 e os 100 em dinheiro estão na conta fora do patrimônio.
                assert_eq!(data["total"].as_f64(), Some(13.0));
                assert_eq!(data["by_class"]["stock"].as_f64(), Some(7.0));
                assert_eq!(data["set_aside"].as_f64(), Some(107.0));
                assert_eq!(data["unpriced_cost"].as_f64(), Some(9.0));
            }
            "recent_transactions" => assert_eq!(data.as_array().unwrap().len(), 1),
            "recent_quotes" => assert_eq!(data[0]["symbol"], "ABC3"),
            "asset_detail" => {
                assert_eq!(data["prices"][0]["brl"].as_f64(), Some(7.0));
                assert_eq!(data["news"][0]["title"], "Comunicado ABC3");
            }
            "recent_news" => assert_eq!(data.as_array().unwrap().len(), 1),
            "portfolio_holdings" => assert_eq!(data.as_array().unwrap().len(), 2),
            _ => assert!(data["jobs"].is_array()),
        }
    }
}
