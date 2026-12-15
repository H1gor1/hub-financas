use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("fx_rates", |table| {
            table.id();
            table.char("base").length(3);
            table.char("quote").length(3);
            table.date("on_date");
            table.decimal("rate", 20, 8);
            table.enumeration("source", ["ptax"]);
            table.timestamp("fetched_at");
            table.timestamps();
            table.unique(["base", "quote", "on_date", "source"]);
        })
        .await?;
    Ok(())
}
