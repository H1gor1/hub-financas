use laravel::db::Transaction;

/// Adiciona `pluggy_transaction_id` dedicado em `bank_movements` para persistir o vínculo
/// com a transação da Pluggy mesmo quando `external_id` já guarda o FITID/REFERENCE_ID do arquivo.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("bank_movements", |table| {
            table.string("pluggy_transaction_id").length(128).nullable();
        })
        .await?;

    tx.query(
        "CREATE INDEX bank_movements_account_pluggy_tx_idx \
         ON bank_movements (account_id, pluggy_transaction_id) \
         WHERE pluggy_transaction_id IS NOT NULL",
    )
    .statement()
    .await?;

    // Backfill para lançamentos já importados exclusivamente do Pluggy
    tx.query(
        "UPDATE bank_movements \
         SET pluggy_transaction_id = external_id \
         WHERE source = 'pluggy' AND external_id IS NOT NULL AND pluggy_transaction_id IS NULL",
    )
    .statement()
    .await?;

    Ok(())
}
