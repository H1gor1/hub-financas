use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("prices", |table| {
            table.id();
            table.foreign_id("asset_id").constrained().cascade_on_delete();
            table.date("on_date");
            table.decimal("open", 20, 8).nullable();
            table.decimal("high", 20, 8).nullable();
            table.decimal("low", 20, 8).nullable();
            table.decimal("close", 20, 8);
            table.big_integer("volume").nullable();
            table.char("currency").length(3);
            table.enumeration("source", ["manual", "cotahist", "brapi", "coingecko"]);
            table.timestamp("fetched_at");
            table.boolean("historical").default(false);
            table.timestamps();
            table.unique(["asset_id", "on_date", "source"]);
            table.index(["asset_id", "source"]);
        })
        .await?;
    Ok(())
}
