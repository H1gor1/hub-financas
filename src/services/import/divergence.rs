//! Compara a Posição B3 com a posição calculada pelos lançamentos. Só informa; nunca corrige.

use serde::Serialize;
use serde_json::Value;

use crate::models::{Asset, ImportRow, PositionDaily};

#[derive(Debug, Serialize)]
pub struct Divergence {
    pub code: String,
    pub b3_quantity: String,
    /// `None` = o ativo não tem lançamentos (ou nem está cadastrado).
    pub computed_quantity: Option<String>,
    pub matches: bool,
}

pub async fn report(rows: &[ImportRow]) -> laravel::Result<Vec<Divergence>> {
    let mut report = Vec::new();

    for row in rows {
        let Some(parsed) = &row.parsed else { continue };
        let (Some(code), Some(b3_quantity)) = (text(parsed, "code"), text(parsed, "quantity")) else {
            continue;
        };

        let computed = computed_quantity(&code).await?;
        let matches = computed.as_deref().map(number) == Some(number(&b3_quantity));
        report.push(Divergence {
            code,
            b3_quantity,
            computed_quantity: computed,
            matches,
        });
    }
    Ok(report)
}

async fn computed_quantity(code: &str) -> laravel::Result<Option<String>> {
    let Some(asset) = Asset::query().filter(Asset::symbol.eq(code)).first().await? else {
        return Ok(None);
    };
    let latest = PositionDaily::query()
        .filter(PositionDaily::asset_id.eq(asset.id) & PositionDaily::account_id.is_null())
        .order_by(PositionDaily::on_date.desc())
        .first()
        .await?;
    Ok(latest.map(|position| number(&position.quantity.to_string()).to_string()))
}

fn text(parsed: &Value, key: &str) -> Option<String> {
    parsed.get(key).and_then(Value::as_str).map(str::to_string)
}

fn number(text: &str) -> rust_decimal::Decimal {
    text.parse::<rust_decimal::Decimal>().unwrap_or_default().normalize()
}
