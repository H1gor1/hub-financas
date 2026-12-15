use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("assets", |table| {
            table.string("logo_path").length(255).nullable();
            table.string("logo_source").length(30).nullable();
            table.timestamp("logo_fetched_at").nullable();
        })
        .await
}
