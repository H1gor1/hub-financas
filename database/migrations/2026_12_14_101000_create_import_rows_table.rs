use laravel::db::Transaction;

/// Cada linha lida da planilha, com o que a importação decidiu fazer com ela.
/// Linhas `unrecognized`/`error`/`manual_conflict` formam a fila de revisão.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("import_rows", |table| {
            table.id();
            table.foreign_id("import_batch_id").constrained().cascade_on_delete();
            table.integer("line");
            table.string("key_hash").length(64).nullable();
            table.string("content_hash").length(64).nullable();
            table.jsonb("raw");
            table.jsonb("parsed").nullable();
            table.enumeration(
                "action",
                ["new", "changed", "duplicate", "unrecognized", "error", "manual_conflict"],
            );
            table.foreign_id("transaction_id").nullable().constrained().null_on_delete();
            table.enumeration("review_status", ["not_needed", "pending", "resolved", "ignored"]).default("not_needed");
            table.text("message").nullable();
            table.timestamps();

            table.index(["import_batch_id", "line"]);
            table.index("review_status");
        })
        .await
}
