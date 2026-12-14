use laravel::db::Transaction;

use crate::schema::{audit, editable_columns};

/// Condições de renda fixa e caixinhas CDI (1:1 com `assets`).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("fixed_income_terms", |table| {
            table.id();
            table.foreign_id("asset_id").constrained().cascade_on_delete();
            table.enumeration("indexer", ["cdi", "ipca", "prefixed"]);
            // % do CDI (ex.: 1.02 = 102%) ou taxa anual (ex.: 0.065 = 6,5% a.a.)...
            table.decimal("rate", 20, 8);
            table.date("maturity_on").nullable();
            table.enumeration("tax_regime", ["regressive", "exempt"]).default("regressive");
            table.boolean("has_iof").default(true);
            editable_columns(table);

            table.unique("asset_id");
        })
        .await?;

    audit(tx, "fixed_income_terms").await
}
