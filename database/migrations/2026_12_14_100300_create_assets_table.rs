use laravel::db::Transaction;

use crate::schema::{audit, editable_columns};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("assets", |table| {
            table.id();
            table.string("symbol").length(40).unique();
            table.string("name");
            table.enumeration(
                "class",
                ["stock", "fii", "etf", "bdr", "fixed_income", "cdi_box", "crypto", "currency", "other"],
            );
            table.char("currency").length(3).default("BRL");
            table.string("sector").nullable();
            table.string("cnpj").length(18).nullable();
            table.string("cvm_code").length(10).nullable();
            // Bancos e seguradoras: EV/EBITDA e Altman Z não se aplicam (n/a)...
            table.boolean("is_financial").default(false);
            table.enumeration("price_source", ["brapi", "coingecko", "cdi_calc", "manual", "none"]).default("none");
            table.string("tax_category").length(30).nullable();
            // Último erro do recálculo de posição (ex.: venda maior que a posição), exibido na tela do ativo...
            table.text("ledger_error").nullable();
            editable_columns(table);
        })
        .await?;

    audit(tx, "assets").await
}
