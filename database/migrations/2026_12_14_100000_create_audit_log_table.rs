use laravel::db::Transaction;

/// Trilha de auditoria: uma linha por campo alterado, preenchida por trigger do Postgres.
///
/// O app informa quem e de onde veio a mudança com `set_config('app.actor'|'app.origin', ..., true)`
/// no início da transação (ver `src/audit.rs`). Assim nenhuma escrita escapa da auditoria,
/// nem as feitas por SQL direto.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("audit_log", |table| {
            table.id();
            table.string("table_name").length(63);
            table.big_integer("record_id");
            table.enumeration("action", ["insert", "update", "soft_delete", "restore", "delete"]);
            table.string("field").length(63).nullable();
            table.jsonb("old_value").nullable();
            table.jsonb("new_value").nullable();
            table.string("actor");
            table.string("origin").length(20);
            table.timestamp("created_at").use_current();

            table.index(["table_name", "record_id"]);
        })
        .await?;

    tx.query(AUDIT_FUNCTION).statement().await?;

    Ok(())
}

const AUDIT_FUNCTION: &str = r#"
CREATE FUNCTION audit_row_change() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    who text := coalesce(nullif(current_setting('app.actor', true), ''), 'system');
    source text := coalesce(nullif(current_setting('app.origin', true), ''), 'system');
    old_row jsonb;
    new_row jsonb;
    changed text;
    kind text;
BEGIN
    IF TG_OP = 'INSERT' THEN
        INSERT INTO audit_log (table_name, record_id, action, new_value, actor, origin)
        VALUES (TG_TABLE_NAME, NEW.id, 'insert', to_jsonb(NEW), who, source);
        RETURN NEW;
    END IF;

    IF TG_OP = 'DELETE' THEN
        INSERT INTO audit_log (table_name, record_id, action, old_value, actor, origin)
        VALUES (TG_TABLE_NAME, OLD.id, 'delete', to_jsonb(OLD), who, source);
        RETURN OLD;
    END IF;

    old_row := to_jsonb(OLD);
    new_row := to_jsonb(NEW);

    FOR changed IN SELECT key FROM jsonb_each(new_row) LOOP
        CONTINUE WHEN changed = 'updated_at';
        CONTINUE WHEN old_row -> changed IS NOT DISTINCT FROM new_row -> changed;

        kind := CASE
            WHEN changed = 'deleted_at' AND new_row ->> changed IS NOT NULL THEN 'soft_delete'
            WHEN changed = 'deleted_at' THEN 'restore'
            ELSE 'update'
        END;

        INSERT INTO audit_log (table_name, record_id, action, field, old_value, new_value, actor, origin)
        VALUES (TG_TABLE_NAME, NEW.id, kind, changed, old_row -> changed, new_row -> changed, who, source);
    END LOOP;

    RETURN NEW;
END
$$
"#;
