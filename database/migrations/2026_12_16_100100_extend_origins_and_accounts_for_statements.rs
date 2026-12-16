use laravel::db::Transaction;

use crate::schema::ORIGINS;

const TABLES_WITH_ORIGIN: [&str; 8] = [
    "institutions",
    "accounts",
    "assets",
    "fixed_income_terms",
    "transactions",
    "manual_valuations",
    "meal_cards",
    "meal_card_entries",
];

/// Adiciona origens de extratos/Pluggy, tipo `credit_card` e metadados bancários/cartão em `accounts`,
/// e tipo `bank_statement` em `import_batches` (migração forward-only).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    for table_name in TABLES_WITH_ORIGIN {
        tx.schema()
            .alter(table_name, |table| {
                table.enumeration("origin", ORIGINS).default("manual").change();
            })
            .await?;
    }

    tx.schema()
        .alter("accounts", |table| {
            table
                .enumeration(
                    "kind",
                    ["brokerage", "checking", "savings", "crypto", "credit_card", "other"],
                )
                .change();
            table.string("bank_code").length(16).nullable();
            table.string("account_number").length(64).nullable();
            table.small_integer("closing_day").nullable();
            table.small_integer("due_day").nullable();
            table.decimal("credit_limit", 20, 2).nullable();
        })
        .await?;

    tx.schema()
        .alter("import_batches", |table| {
            table
                .enumeration("kind", ["b3_position", "b3_movement", "cotahist", "bank_statement"])
                .change();
        })
        .await
}
