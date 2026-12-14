use laravel::db::Transaction;

use crate::schema::{audit, editable_columns};

/// O livro-razão: toda movimentação, importada ou manual. Posições e lucros são derivados daqui.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("transactions", |table| {
            table.id();
            table.foreign_id("account_id").constrained().restrict_on_delete();
            table.foreign_id("asset_id").nullable().constrained().restrict_on_delete();
            table.enumeration(
                "kind",
                [
                    "buy",
                    "sell",
                    "dividend",
                    "jcp",
                    "fii_income",
                    "contribution",
                    "withdrawal",
                    "transfer_out",
                    "transfer_in",
                    "fee",
                    "split",
                    "reverse_split",
                    "bonus",
                    "balance_adjustment",
                    "interest",
                    "initial_balance",
                    "position_adjustment",
                ],
            );
            table.date("trade_date");
            table.date("settlement_date").nullable();
            table.decimal("quantity", 28, 10).nullable();
            table.decimal("unit_price", 20, 8).nullable();
            table.decimal("gross_amount", 20, 8).nullable();
            table.decimal("fees", 20, 8).default(0);
            table.decimal("taxes_withheld", 20, 8).default(0);
            table.char("currency").length(3).default("BRL");
            table.decimal("fx_rate", 20, 8).nullable();
            table.uuid("transfer_group_id").nullable();
            // Fator de desdobramento/grupamento (1:2 → 2; 10:1 → 0,1)...
            table.decimal("ratio", 28, 10).nullable();
            table.string("import_key_hash").length(64).nullable();
            table.string("import_content_hash").length(64).nullable();
            table.text("notes").nullable();
            editable_columns(table);

            table.index(["asset_id", "trade_date"]);
            table.index(["account_id", "trade_date"]);
        })
        .await?;

    // Mesma linha da B3 não vira dois lançamentos; uma exclusão lógica libera a chave...
    tx.query(
        "CREATE UNIQUE INDEX transactions_import_key_hash_unique ON transactions (import_key_hash) \
         WHERE deleted_at IS NULL",
    )
    .statement()
    .await?;

    audit(tx, "transactions").await
}
