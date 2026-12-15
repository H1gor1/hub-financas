use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("api_quota", |table| {
            table.id();
            table.string("provider").length(40);
            table.string("cycle").length(20);
            table.big_integer("used").default(0);
            table.big_integer("limit_total").nullable();
            table.big_integer("remaining").nullable();
            table.timestamp("reset_at").nullable();
            table.timestamp("blocked_until").nullable();
            table.timestamps();
            table.unique(["provider", "cycle"]);
            table.index(["provider", "id"]);
        })
        .await?;
    Ok(())
}
