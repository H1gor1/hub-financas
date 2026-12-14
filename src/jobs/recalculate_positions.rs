use laravel::model::{create, update};
use laravel::queue::{Queueable, job};
use serde_json::json;

use crate::models::{JobRun, JobStatus};
use crate::services::ledger;

/// Recalcula posições e lucros de um ativo. Despachado a cada lançamento criado, editado ou excluído.
#[derive(Queueable)]
pub struct RecalculatePositions {
    pub asset_id: i64,
}

#[job]
impl RecalculatePositions {
    async fn handle(self) -> laravel::Result<()> {
        let mut run = create!(JobRun {
            job: "recalculate_positions"
        })
        .await?;

        // Um lançamento inválido (ex.: venda maior que a posição) não derruba o job:
        // a posição até ali é gravada e o erro fica visível no ativo e na página Status...
        match ledger::recalculate(self.asset_id).await {
            Ok(outcome) => {
                update!(run {
                    status: JobStatus::Succeeded,
                    finished_at: laravel::now(),
                    error: outcome.error,
                    stats: json!({ "asset_id": self.asset_id, "applied": outcome.applied }),
                })
                .await?;
            }
            Err(failure) => {
                update!(run {
                    status: JobStatus::Failed,
                    finished_at: laravel::now(),
                    error: failure.to_string()
                })
                .await?;
                return Err(failure);
            }
        }
        Ok(())
    }
}
