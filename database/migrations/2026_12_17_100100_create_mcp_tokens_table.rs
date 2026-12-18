use laravel::db::Transaction;

/// Tokens do MCP criados na tela "MCP". Guarda só o SHA-256 (hex) do token; o prefixo visível
/// serve para reconhecer qual token está em qual cliente. Revogar preenche `revoked_at` (a linha
/// fica no histórico). Não há `last_used_at`: o MCP só lê o banco (ver docs/decisions.md).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("mcp_tokens", |table| {
            table.id();
            table.string("name").length(80);
            table.string("token_hash").length(64).unique();
            table.string("prefix").length(16);
            table.timestamp("expires_at").nullable();
            table.timestamp("revoked_at").nullable();
            table.timestamps();
        })
        .await?;

    // A role do MCP é criada à parte (`deploy/postgres/init-ro.sql`); só concede se ela existir.
    // Só as colunas que a autenticação usa: o nome dado pelo usuário não sai do app.
    tx.query(
        "DO $$ BEGIN \
             IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'patrimonio_ro') THEN \
                 GRANT SELECT (id, prefix, token_hash, expires_at, revoked_at) \
                     ON public.mcp_tokens TO patrimonio_ro; \
             END IF; \
         END $$",
    )
    .statement()
    .await?;
    Ok(())
}
