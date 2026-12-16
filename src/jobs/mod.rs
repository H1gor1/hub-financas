//! Jobs da fila (o framework descobre sozinho; basta declarar o módulo).

mod fetch_asset_logo;
pub mod recalculate_positions;
mod sync_news;
mod sync_quotes;

pub use fetch_asset_logo::{FetchAssetLogo, SyncCoinGeckoLogos};
pub use sync_news::SyncNews;
pub use sync_quotes::{SyncBrapiQuotes, SyncCoinGeckoQuotes, SyncPtaxRates};
pub mod sync_okx;
pub mod sync_pluggy;

pub use recalculate_positions::RecalculatePositions;
pub use sync_okx::SyncOkx;
pub use sync_pluggy::SyncPluggy;
