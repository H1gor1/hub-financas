use laravel::db::Transaction;

use crate::schema::{audit, editable_columns};

/// Movimentações bancárias e de cartão de crédito importadas de extratos/faturas ou Pluggy.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("bank_movements", |table| {
            table.id();
            table.foreign_id("account_id").constrained().restrict_on_delete();
            table
                .foreign_id("statement_id")
                .nullable()
                .references("credit_card_statements")
                .null_on_delete();
            table.foreign_id("import_batch_id").nullable().constrained().null_on_delete();
            table.enumeration("source", ["file", "pluggy", "manual"]).default("file");
            table.enumeration(
                "kind",
                [
                    "income",
                    "expense",
                    "transfer_in",
                    "transfer_out",
                    "card_purchase",
                    "card_payment",
                    "card_refund",
                    "iof",
                    "fee",
                    "interest",
                    "adjustment",
                ],
            );
            table.date("posted_on");
            table.decimal("amount", 20, 2);
            table.char("currency").length(3).default("BRL");
            table.decimal("original_amount", 20, 2).nullable();
            table.char("original_currency").length(3).nullable();
            table.decimal("fx_rate", 20, 6).nullable();
            table.string("external_id").length(191).nullable();
            table.text("description_original");
            table.text("description_normalized");
            table.string("category").length(64).nullable();
            table.small_integer("installment_number").nullable();
            table.small_integer("installment_total").nullable();
            table.boolean("is_internal_transfer").default(false);
            table.uuid("transfer_group_id").nullable();
            table.string("counterparty").length(191).nullable();
            table.string("dedupe_key").length(64);
            table.string("content_hash").length(64).nullable();
            table.text("notes").nullable();
            editable_columns(table);

            table.index(["account_id", "posted_on"]);
            table.index(["statement_id", "posted_on"]);
            table.index("transfer_group_id");
        })
        .await?;

    tx.query(
        "CREATE UNIQUE INDEX bank_movements_dedupe_key_unique \
         ON bank_movements (dedupe_key) WHERE deleted_at IS NULL",
    )
    .statement()
    .await?;

    tx.schema()
        .alter("import_rows", |table| {
            table
                .foreign_id("bank_movement_id")
                .nullable()
                .references("bank_movements")
                .null_on_delete();
        })
        .await?;

    audit(tx, "bank_movements").await
}
