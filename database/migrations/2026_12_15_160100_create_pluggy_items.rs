use laravel::db::Transaction;

pub async fn migrate(tx:&mut Transaction<'_>)->laravel::Result<()> {
    tx.schema().create("pluggy_items",|table|{
        table.id();
        table.string("item_id").length(36).unique();
        table.string("institution");
        table.string("status");
        table.timestamp("last_sync").nullable();
    }).await
}
