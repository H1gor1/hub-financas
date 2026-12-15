use laravel::queue::{Queueable, job};

use crate::services::quotes::{brapi, coingecko, ptax};

#[derive(Queueable)]
pub struct SyncBrapiQuotes {
    pub force: bool,
}

#[job(tries = 1, timeout = 20.minutes())]
impl SyncBrapiQuotes {
    async fn handle(self) -> laravel::Result<()> {
        brapi::sync(self.force).await
    }
}

#[derive(Queueable)]
pub struct SyncCoinGeckoQuotes;

#[job(tries = 1, timeout = 20.minutes())]
impl SyncCoinGeckoQuotes {
    async fn handle(self) -> laravel::Result<()> {
        coingecko::sync().await
    }
}

#[derive(Queueable)]
pub struct SyncPtaxRates;

#[job(tries = 1)]
impl SyncPtaxRates {
    async fn handle(self) -> laravel::Result<()> {
        ptax::sync().await
    }
}
