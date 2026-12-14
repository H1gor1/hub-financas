use laravel::db::Transaction;

use crate::schema::{audit, editable_columns};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("accounts", |table| {
            table.id();
            table.foreign_id("institution_id").constrained().restrict_on_delete();
            table.string("name");
            table.char("currency").length(3).default("BRL");
            table.enumeration("kind", ["brokerage", "checking", "savings", "crypto", "other"]);
            table.text("notes").nullable();
            editable_columns(table);
        })
        .await?;

    audit(tx, "accounts").await
}
