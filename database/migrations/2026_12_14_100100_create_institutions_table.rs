use laravel::db::Transaction;

use crate::schema::{audit, editable_columns};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("institutions", |table| {
            table.id();
            table.string("name");
            table.enumeration("kind", ["bank", "br_broker", "foreign_broker", "exchange", "wallet", "other"]);
            table.char("country").length(2).default("BR");
            table.text("notes").nullable();
            editable_columns(table);
        })
        .await?;

    audit(tx, "institutions").await
}
