use laravel::prelude::*;
use serde::{Deserialize, Serialize};

/// De onde veio um registro (coluna `origin`). Quando há conflito, `Manual` vence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    ImportB3,
    ImportCotahist,
    ImportOkx,
    ImportStatement,
    ImportPluggy,
    Manual,
    Api,
    System,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::ImportB3 => "import_b3",
            Origin::ImportCotahist => "import_cotahist",
            Origin::ImportOkx => "import_okx",
            Origin::ImportStatement => "import_statement",
            Origin::ImportPluggy => "import_pluggy",
            Origin::Manual => "manual",
            Origin::Api => "api",
            Origin::System => "system",
        }
    }
}
