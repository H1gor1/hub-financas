use laravel::db::Transaction;

/// Derivado: lucro/prejuízo de cada venda (base do relatório de IR).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("realized_gains", |table| {
            table.id();
            table.foreign_id("transaction_id").constrained().cascade_on_delete();
            table.foreign_id("asset_id").constrained().cascade_on_delete();
            table.date("sold_on");
            table.decimal("quantity", 28, 10);
            table.decimal("net_proceeds", 20, 8);
            table.decimal("cost", 20, 8);
            table.decimal("result", 20, 8);
            table.string("tax_category").length(30).nullable();
            table.boolean("is_day_trade").default(false);
            table.timestamps();

            table.unique("transaction_id");
            table.index(["asset_id", "sold_on"]);
        })
        .await
}
