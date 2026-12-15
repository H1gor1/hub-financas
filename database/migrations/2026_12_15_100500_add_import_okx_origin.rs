use laravel::db::Transaction;

use crate::schema::ORIGINS;

const EDITABLE_TABLES: [&str; 6] = [
    "institutions",
    "accounts",
    "assets",
    "fixed_income_terms",
    "transactions",
    "manual_valuations",
];

/// Adiciona a origem `import_okx` nas tabelas editáveis já criadas na Fase 1 (migração forward-only).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    for table_name in EDITABLE_TABLES {
        tx.schema()
            .alter(table_name, |table| {
                table.enumeration("origin", ORIGINS).default("manual").change();
            })
            .await?;
    }

    Ok(())
}
