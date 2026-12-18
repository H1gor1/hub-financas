//! Compara a Posição B3 com a posição calculada pelos lançamentos. Só informa; nunca corrige.

use std::collections::BTreeMap;

use laravel::db;
use laravel::numeric::Decimal;
use serde::Serialize;

use laravel::time::civil::Date;

use crate::models::{Asset, ImportBatch, ImportRow, Origin, PositionDaily, Transaction};

#[derive(Debug, Serialize)]
pub struct Divergence {
    pub code: String,
    pub b3_quantity: String,
    /// `None` = o ativo não tem lançamentos (ou nem está cadastrado).
    pub computed_quantity: Option<String>,
    pub matches: bool,
    /// Última movimentação importada, quando o calculado é menor que a B3 e a posição é mais nova:
    /// provavelmente falta importar a movimentação a partir dessa data.
    pub missing_since: Option<Date>,
}

pub async fn report(batch: &ImportBatch, rows: &[ImportRow]) -> laravel::Result<Vec<Divergence>> {
    let mut totals = BTreeMap::<String, Decimal>::new();
    for row in rows {
        let Some(parsed) = &row.parsed else { continue };
        let (Some(code), Some(quantity)) = (parsed["code"].as_str(), parsed["quantity"].as_str()) else {
            continue;
        };
        let total = totals.entry(code.trim().to_uppercase()).or_default();
        *total = total.clone() + quantity.parse::<Decimal>()?;
    }

    let position_on = match batch.created_at {
        Some(created_at) => created_at.in_tz("America/Sao_Paulo")?.date(),
        None => laravel::now().in_tz("America/Sao_Paulo")?.date(),
    };
    let last_movement = last_imported_movement().await?.filter(|last| *last < position_on);

    let mut report = Vec::new();
    for (code, quantity) in totals {
        let computed = computed_quantity(&code).await?;
        let behind = computed.clone().unwrap_or_default() < quantity;
        report.push(Divergence {
            code,
            missing_since: last_movement.filter(|_| behind),
            matches: computed.as_ref() == Some(&quantity),
            b3_quantity: quantity.normalized().to_string(),
            computed_quantity: computed.map(|qty| qty.normalized().to_string()),
        });
    }
    Ok(report)
}

async fn computed_quantity(code: &str) -> laravel::Result<Option<Decimal>> {
    let Some(asset) = Asset::query()
        .filter(Asset::deleted_at.is_null())
        .filter(db::raw!("upper(symbol) = {code}"))
        .first()
        .await?
    else {
        return Ok(None);
    };
    let latest = PositionDaily::query()
        .filter(PositionDaily::asset_id.eq(asset.id) & PositionDaily::account_id.is_null())
        .order_by(PositionDaily::on_date.desc())
        .first()
        .await?;
    Ok(latest.map(|position| position.quantity))
}

async fn last_imported_movement() -> laravel::Result<Option<Date>> {
    let last = Transaction::query()
        .filter(Transaction::origin.eq(Origin::ImportB3) & Transaction::deleted_at.is_null())
        .order_by(Transaction::trade_date.desc())
        .first()
        .await?;
    Ok(last.map(|entry| entry.trade_date))
}
