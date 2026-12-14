use laravel::db::Transaction;

use crate::schema::audit;

/// Configurações chave/valor (metas, taxa Bazin, reserva de cota da brapi...).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("settings", |table| {
            table.id();
            table.string("key").length(100).unique();
            table.jsonb("value");
            table.timestamps();
        })
        .await?;

    audit(tx, "settings").await
}
