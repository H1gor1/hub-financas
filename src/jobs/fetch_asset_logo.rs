use laravel::queue::{Queueable, job};

use crate::services::logos;
use crate::services::quotes::coingecko;

/// Baixa e armazena localmente a logo de um ativo a partir de uma URL da allowlist.
/// Falhas são registradas e o ativo segue exibindo iniciais — nunca derruba a aplicação.
#[derive(Queueable)]
pub struct FetchAssetLogo {
    pub asset_id: i64,
    pub url: String,
    pub source: String,
}

#[job(tries = 1)]
impl FetchAssetLogo {
    async fn handle(self) -> laravel::Result<()> {
        match logos::fetch_and_store(self.asset_id, &self.url, &self.source).await {
            Ok(_) => {}
            Err(error) => {
                logos::mark_cooldown(&logos::asset_cooldown_key(self.asset_id)).await;
                tracing::warn!(
                    asset_id = self.asset_id,
                    source = %self.source,
                    error = %error,
                    "falha ao baixar logo do ativo; mantendo iniciais"
                );
            }
        }
        Ok(())
    }
}

/// Consulta `/coins/markets` em lote apenas para criptos sem logo (ou vencida) e despacha o download.
#[derive(Queueable)]
pub struct SyncCoinGeckoLogos;

#[job(tries = 1, timeout = 10.minutes())]
impl SyncCoinGeckoLogos {
    async fn handle(self) -> laravel::Result<()> {
        coingecko::sync_logos().await
    }
}
