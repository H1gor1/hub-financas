use laravel::db::Json;
use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use super::Origin;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AssetClass {
    Stock,
    Fii,
    Etf,
    Bdr,
    FixedIncome,
    CdiBox,
    Crypto,
    Currency,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum PriceSource {
    Brapi,
    Coingecko,
    CdiCalc,
    Manual,
    None,
}

#[model]
pub struct Asset {
    pub id: i64,
    pub symbol: String,
    pub name: String,
    pub class: AssetClass,
    #[default]
    pub currency: String,
    pub sector: Option<String>,
    pub cnpj: Option<String>,
    pub cvm_code: Option<String>,
    #[default]
    pub is_financial: bool,
    #[default]
    pub price_source: PriceSource,
    pub tax_category: Option<String>,
    pub ledger_error: Option<String>,
    #[serde(skip)]
    pub logo_path: Option<String>,
    pub logo_source: Option<String>,
    pub logo_fetched_at: Option<Timestamp>,
    #[default]
    pub origin: Origin,
    #[default]
    pub manually_edited: bool,
    #[default]
    pub locked_fields: Json<Vec<String>>,
    pub deleted_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

/// Ativo serializado para telas Inertia com a URL local da logo (nunca o caminho interno em disco).
#[derive(Clone, Debug, Serialize)]
pub struct AssetItem {
    #[serde(flatten)]
    pub asset: Asset,
    pub logo_url: Option<String>,
}

impl From<Asset> for AssetItem {
    fn from(asset: Asset) -> Self {
        let logo_url = crate::services::logos::supports_logo(asset.class)
            .then(|| crate::services::logos::url_for(asset.id, asset.logo_path.as_deref()))
            .flatten();
        Self { asset, logo_url }
    }
}
