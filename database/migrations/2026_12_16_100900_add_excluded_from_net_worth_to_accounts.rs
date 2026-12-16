use laravel::db::Transaction;

/// Conta que continua visível mas não entra no patrimônio (ex.: dinheiro guardado para outra pessoa).
/// A role `patrimonio_ro` do MCP já lê `accounts` inteira, então não precisa de GRANT novo.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("accounts", |table| {
            table.boolean("excluded_from_net_worth").default(false);
        })
        .await?;
    Ok(())
}
