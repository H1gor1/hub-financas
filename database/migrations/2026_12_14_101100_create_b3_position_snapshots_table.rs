use laravel::db::Transaction;

/// Foto da Posição B3 de uma data. Só é comparada com a posição calculada; nunca altera lançamentos.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("b3_position_snapshots", |table| {
            table.id();
            table.foreign_id("import_batch_id").constrained().cascade_on_delete();
            table.date("snapshot_on");
            table.enumeration("sheet", ["stocks", "etf", "funds", "fixed_income"]);
            table.string("code").length(40);
            table.decimal("quantity", 28, 10);
            table.decimal("close_price", 20, 8).nullable();
            table.decimal("market_value", 20, 8).nullable();
            table.timestamps();

            table.index(["snapshot_on", "code"]);
        })
        .await
}
