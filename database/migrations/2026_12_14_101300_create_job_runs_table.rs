use laravel::db::Transaction;

/// Histórico de execução dos jobs (última vez que deu certo / errado), lido pela página Status.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("job_runs", |table| {
            table.id();
            table.string("job").length(100);
            table.timestamp("started_at").use_current();
            table.timestamp("finished_at").nullable();
            table.enumeration("status", ["running", "succeeded", "failed"]).default("running");
            table.text("error").nullable();
            table.jsonb("stats").default("{}");

            table.index(["job", "started_at"]);
        })
        .await
}
