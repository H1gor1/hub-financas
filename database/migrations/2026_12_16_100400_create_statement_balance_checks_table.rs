use laravel::db::Transaction;

/// Registro de conferência de saldo por extrato/fatura ou sincronização Pluggy.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("statement_balance_checks", |table| {
            table.id();
            table.foreign_id("account_id").constrained().restrict_on_delete();
            table.foreign_id("import_batch_id").nullable().constrained().null_on_delete();
            table.enumeration("source", ["file", "pluggy", "manual"]).default("file");
            table.date("period_start").nullable();
            table.date("period_end").nullable();
            table.date("as_of_date");
            table.decimal("opening_balance", 20, 2).nullable();
            table.decimal("reported_balance", 20, 2);
            table.decimal("computed_balance", 20, 2);
            table.decimal("difference", 20, 2);
            table.text("notes").nullable();
            table.timestamps();

            table.index(["account_id", "as_of_date"]);
        })
        .await
}
