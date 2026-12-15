use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("intraday_quotes", |table| {
            table.id();
            table.foreign_id("asset_id").unique().constrained().cascade_on_delete();
            table.decimal("price", 20, 8);
            table.char("currency").length(3);
            table.enumeration("source", ["manual", "cotahist", "brapi", "coingecko"]);
            table.timestamp("market_time").nullable();
            table.timestamp("fetched_at");
            table.timestamps();
        })
        .await?;
    Ok(())
}
