//! Jobs da fila (o framework descobre sozinho; basta declarar o módulo).

pub mod recalculate_positions;
mod sync_quotes;

pub use sync_quotes::{SyncBrapiQuotes, SyncCoinGeckoQuotes, SyncPtaxRates};
pub mod sync_okx;

pub use recalculate_positions::RecalculatePositions;
pub use sync_okx::SyncOkx;
