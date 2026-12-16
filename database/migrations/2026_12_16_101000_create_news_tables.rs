use laravel::db::Transaction;

/// Notícias dos ativos em carteira (busca no SearXNG pelo Firecrawl) e páginas públicas de RI
/// acompanhadas pelo usuário. `content_hash` deduplica: SHA-256 da URL normalizada nas buscas e do
/// Markdown nas páginas de RI (um item novo só quando o conteúdo muda).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("news_sources", |table| {
            table.id();
            table.foreign_id("asset_id").nullable().constrained().null_on_delete();
            table.string("label").length(120);
            table.text("url");
            table.integer("min_interval_hours").default(12);
            table.string("content_hash").length(64).nullable();
            table.timestamp("last_checked_at").nullable();
            table.timestamp("last_ok_at").nullable();
            table.text("last_error").nullable();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("news_items", |table| {
            table.id();
            table.foreign_id("asset_id").nullable().constrained().null_on_delete();
            table
                .foreign_id("news_source_id")
                .nullable()
                .references("news_sources")
                .null_on_delete();
            table.enumeration("kind", ["search", "source"]);
            table.string("title").length(300);
            table.text("url");
            table.text("summary");
            table.text("markdown").nullable();
            table.timestamp("published_at").nullable();
            table.timestamp("fetched_at").use_current();
            table.string("content_hash").length(64).unique();
            table.timestamps();

            table.index(["asset_id", "fetched_at"]);
        })
        .await?;

    // A role do MCP é criada à parte (`deploy/postgres/init-ro.sql`); só concede se ela existir.
    tx.query(
        "DO $$ BEGIN \
             IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'patrimonio_ro') THEN \
                 GRANT SELECT ON public.news_items TO patrimonio_ro; \
             END IF; \
         END $$",
    )
    .statement()
    .await?;
    Ok(())
}
