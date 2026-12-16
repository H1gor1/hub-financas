use laravel::db::Transaction;

/// O `portfolio_summary` do MCP passou a somar o saldo das contas pelo extrato; a role somente
/// leitura (criada à parte por `deploy/postgres/init-ro.sql`) precisa ler `bank_movements`.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.query(
        "DO $$ BEGIN \
             IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'patrimonio_ro') THEN \
                 GRANT SELECT ON public.bank_movements TO patrimonio_ro; \
             END IF; \
         END $$",
    )
    .statement()
    .await?;
    Ok(())
}
