use laravel::db::Transaction;

/// Adiciona vínculos Pluggy em `accounts` e `credit_card_statements`, e status `posted`/`pending`
/// em `bank_movements` (migração forward-only).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("accounts", |table| {
            table.string("pluggy_account_id").length(64).nullable();
        })
        .await?;

    tx.query(
        "CREATE UNIQUE INDEX accounts_pluggy_account_id_unique \
         ON accounts (pluggy_account_id) WHERE deleted_at IS NULL AND pluggy_account_id IS NOT NULL",
    )
    .statement()
    .await?;

    tx.schema()
        .alter("credit_card_statements", |table| {
            table.string("external_id").length(128).nullable();
        })
        .await?;

    tx.schema()
        .alter("bank_movements", |table| {
            table.enumeration("status", ["posted", "pending"]).default("posted");
        })
        .await
}
