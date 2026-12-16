use laravel::db::Transaction;

use crate::schema::{audit, editable_columns};

/// Ciclos/faturas mensais de cartão de crédito.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("credit_card_statements", |table| {
            table.id();
            table.foreign_id("account_id").constrained().restrict_on_delete();
            table.char("cycle_month").length(7);
            table.date("period_start").nullable();
            table.date("period_end").nullable();
            table.date("due_date").nullable();
            table.date("issued_on").nullable();
            table.decimal("reported_total", 20, 2).nullable();
            table.decimal("computed_total", 20, 2).default(0);
            table.char("currency").length(3).default("BRL");
            editable_columns(table);

            table.index(["account_id", "cycle_month"]);
        })
        .await?;

    tx.query(
        "CREATE UNIQUE INDEX credit_card_statements_account_cycle_unique \
         ON credit_card_statements (account_id, cycle_month) WHERE deleted_at IS NULL",
    )
    .statement()
    .await?;

    audit(tx, "credit_card_statements").await
}
