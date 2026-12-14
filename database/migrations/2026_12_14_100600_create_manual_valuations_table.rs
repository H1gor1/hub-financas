use laravel::db::Transaction;

use crate::schema::{audit, editable_columns};

/// Valor informado à mão para ativos sem cotação ("outros", previdência, imóvel...).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("manual_valuations", |table| {
            table.id();
            table.foreign_id("asset_id").constrained().cascade_on_delete();
            table.foreign_id("account_id").nullable().constrained().null_on_delete();
            table.date("valued_on");
            table.decimal("amount", 20, 8);
            table.char("currency").length(3).default("BRL");
            table.text("notes").nullable();
            editable_columns(table);

            table.index(["asset_id", "valued_on"]);
        })
        .await?;

    audit(tx, "manual_valuations").await
}
