use laravel::db::Transaction;

/// Um upload de planilha: fica em `preview` até o usuário confirmar ou descartar.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("import_batches", |table| {
            table.id();
            table.enumeration("kind", ["b3_position", "b3_movement", "cotahist"]);
            // Conta onde os lançamentos da Movimentação vão cair (a planilha da B3 não diz)...
            table.foreign_id("account_id").nullable().constrained().null_on_delete();
            table.string("file_name");
            table.string("file_sha256").length(64);
            table.enumeration("status", ["preview", "confirmed", "discarded"]).default("preview");
            // Contagem por ação (new, changed, duplicate...) e abas ignoradas...
            table.jsonb("summary").default("{}");
            table.string("created_by");
            table.timestamps();
        })
        .await
}
