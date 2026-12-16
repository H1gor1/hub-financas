//! Peças de schema repetidas nas migrações (como um trait/macro de Blueprint no Laravel PHP).

use laravel::db::schema::Blueprint;
use laravel::db::{AssertSqlSafe, Transaction};

/// De onde veio um registro. Regra: o que é `manual` vence o que é importado.
pub const ORIGINS: [&str; 8] = [
    "import_b3",
    "import_cotahist",
    "import_okx",
    "import_statement",
    "import_pluggy",
    "manual",
    "api",
    "system",
];

/// Colunas de toda tabela editável: origem, marca de edição manual, campos travados e exclusão lógica.
///
/// `locked_fields` é um array JSON com os nomes das colunas editadas à mão;
/// a importação nunca altera uma coluna listada ali.
pub fn editable_columns(table: &mut Blueprint) {
    table.enumeration("origin", ORIGINS).default("manual");
    table.boolean("manually_edited").default(false);
    table.jsonb("locked_fields").default("[]");
    table.soft_deletes();
    table.timestamps();
}

/// Liga o trigger de auditoria (definido na migração do `audit_log`) a uma tabela.
/// `table` é sempre um nome fixo escrito na migração (nunca entrada do usuário).
pub async fn audit(tx: &mut Transaction<'_>, table: &'static str) -> laravel::Result<()> {
    let sql = format!(
        "CREATE TRIGGER {table}_audit AFTER INSERT OR UPDATE OR DELETE ON {table} \
         FOR EACH ROW EXECUTE FUNCTION audit_row_change()"
    );
    tx.query(AssertSqlSafe(sql)).statement().await?;
    Ok(())
}
