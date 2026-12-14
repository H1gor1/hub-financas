mod demo;

use laravel::db::seeder;

pub use demo::demo;

/// `laravel db:seed` roda este seeder; em produção não há dados de exemplo.
#[seeder(default, without_events)]
pub async fn database() -> laravel::Result<()> {
    demo().await
}
