use app::models::McpToken;
use app::testing::{self, via_proxy};
use laravel::testing::prelude::*;
use serde_json::json;
use sha2::{Digest, Sha256};

fn configured() -> Application {
    testing::configure()
        .with_env("APP_URL", "https://patrimonio.example")
        .with_env("MCP_PUBLIC_URL", "")
        .create()
}

#[laravel::test(app = configured)]
async fn creating_a_token_shows_it_once_and_stores_only_the_hash(app: Application) {
    app.get("/integrations/mcp").await.assert_unauthorized();

    let created = via_proxy(app.post("/integrations/mcp"))
        .json(json!({"name": "Claude Code no notebook", "expires_in_days": 90}))
        .await;
    let page = created
        .assert_ok()
        .assert_header("cache-control", "no-store")
        .assert_inertia();
    page.component("Mcp/Index")
        .equals("url", "https://patrimonio.example/mcp")
        .equals("tokens.0.name", "Claude Code no notebook")
        .missing("tokens.0.token_hash");
    let token = page.page().flash["token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("pmcp_") && token.len() == 48, "{token}");

    let saved = McpToken::query().first().await.unwrap().unwrap();
    assert_eq!(saved.token_hash, hex::encode(Sha256::digest(&token)));
    assert_eq!(saved.prefix, &token[..11]);
    assert!(saved.expires_at.is_some() && saved.revoked_at.is_none());
    page.equals("tokens.0.prefix", &saved.prefix);

    // O token não volta em nenhuma outra resposta.
    let listed = via_proxy(app.get("/integrations/mcp")).await;
    assert!(!listed.text().contains(&token) && !listed.text().contains(&saved.token_hash));
    listed.assert_inertia().missing_flash("token");

    via_proxy(app.post("/integrations/mcp"))
        .json(json!({"name": ""}))
        .await
        .assert_invalid(&["name"]);
    via_proxy(app.post("/integrations/mcp"))
        .json(json!({"name": "x", "expires_in_days": 0}))
        .await
        .assert_invalid(&["expires_in_days"]);
}

#[laravel::test(app = configured)]
async fn revoking_keeps_the_row_and_marks_it_revoked(app: Application) {
    via_proxy(app.post("/integrations/mcp"))
        .json(json!({"name": "Cursor"}))
        .await
        .assert_ok();
    let saved = McpToken::query().first().await.unwrap().unwrap();
    assert!(saved.expires_at.is_none());

    via_proxy(app.delete(format!("/integrations/mcp/{}", saved.id)))
        .await
        .assert_redirect_to("/integrations/mcp");
    let revoked = McpToken::find(saved.id).await.unwrap().unwrap();
    assert!(revoked.revoked_at.is_some());

    via_proxy(app.get("/integrations/mcp"))
        .await
        .assert_inertia()
        .has("tokens.0.revoked_at")
        .missing("tokens.0.token_hash");
}
