mod auth;
mod tools;

pub use auth::{Tokens, protect};
use axum::Router;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use std::sync::Arc;
use tokio_postgres::Client;

/// `legacy` é o `MCP_BEARER_TOKEN` antigo, aceito junto com os tokens criados na tela.
pub fn router(db: Arc<Client>, legacy: Option<&str>) -> Router {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_max_request_body_bytes(16384)
        .with_allowed_hosts(["patrimonio.higorlino.dev", "localhost", "127.0.0.1"])
        .with_allowed_origins(["https://patrimonio.higorlino.dev:443"]);
    let tokens = Tokens::new(Some(db.clone()), legacy);
    let server = tools::Portfolio::new(db);
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    protect(Router::new().route_service("/mcp", service), tokens)
}

pub async fn is_readonly(db: &Client) -> Result<bool, tokio_postgres::Error> {
    db.query_one(
        "SELECT current_user = 'patrimonio_ro' AND session_user = current_user
            AND NOT has_any_column_privilege(current_user,'public.sessions','SELECT')
            AND NOT has_any_column_privilege(current_user,'public.users','SELECT')
            AND NOT EXISTS (
                SELECT FROM pg_class
                WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r','p','v','f')
                  AND (has_table_privilege(current_user,oid,'INSERT,UPDATE,DELETE,TRUNCATE')
                       OR has_any_column_privilege(current_user,oid,'INSERT,UPDATE'))
            )",
        &[],
    )
    .await?
    .try_get(0)
}
