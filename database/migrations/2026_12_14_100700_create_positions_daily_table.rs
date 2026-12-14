use laravel::db::Transaction;

/// Derivado (recalculável, nunca editado): posição após cada data com evento.
/// `account_id` nulo = posição consolidada no CPF, que é onde vale o preço médio da Receita.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("positions_daily", |table| {
            table.id();
            table.foreign_id("asset_id").constrained().cascade_on_delete();
            table.foreign_id("account_id").nullable().constrained().cascade_on_delete();
            table.date("on_date");
            table.decimal("quantity", 28, 10);
            table.decimal("total_cost", 20, 8);
            table.decimal("avg_price", 20, 8);
            table.timestamps();
        })
        .await?;

    tx.query(
        "CREATE UNIQUE INDEX positions_daily_asset_account_date_unique \
         ON positions_daily (asset_id, coalesce(account_id, 0), on_date)",
    )
    .statement()
    .await?;

    Ok(())
}
