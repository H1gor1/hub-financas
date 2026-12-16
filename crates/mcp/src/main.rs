use std::{env, sync::Arc};
use tokio_postgres::{Config, NoTls};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config: Config = env::var("DATABASE_RO_URL")?.parse()?;
    if config.get_user() != Some("patrimonio_ro") {
        return Err("DATABASE_RO_URL exige patrimonio_ro".into());
    }
    let (db, connection) = config.connect(NoTls).await?;
    let driver = tokio::spawn(connection);
    db.batch_execute("SET default_transaction_read_only = on; SET search_path = pg_catalog, public")
        .await?;
    if !patrimonio_mcp::is_readonly(&db).await? {
        return Err("Privilégios indevidos na conexão MCP".into());
    }
    let app = patrimonio_mcp::router(Arc::new(db), &env::var("MCP_BEARER_TOKEN")?);
    let host = env::var("MCP_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let listener = tokio::net::TcpListener::bind((host.as_str(), 8091)).await?;
    tokio::select! {
        result=axum::serve(listener,app)=>result?,
        _=driver=>return Err("Conexão PostgreSQL encerrada".into()),
    }
    Ok(())
}
