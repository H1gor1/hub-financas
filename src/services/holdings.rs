//! Carteira cripto com saldo informado à mão (ex.: OKX Pay, que a API da OKX não expõe).
//!
//! Cada envio grava um `position_adjustment` que leva a posição da conta à quantidade informada.
//! O ajuste define a quantidade final (não soma), então repetir o mesmo saldo não duplica nada.

use laravel::db;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::validation::invalid;

use crate::audit;
use crate::jobs::{RecalculatePositions, SyncCoinGeckoLogos, SyncCoinGeckoQuotes};
use crate::models::{Account, Asset, AssetClass, Origin, PriceSource, Transaction, TransactionKind};

pub const NOTE: &str = "Saldo informado à mão";

/// O que o usuário viu no app da carteira: quanto tem da moeda e, se souber, quanto pagou.
pub struct Reported {
    pub symbol: String,
    pub quantity: Decimal,
    pub total_cost: Option<Decimal>,
}

/// Grava o ajuste e agenda recálculo e cotação. `None` quando o saldo informado já é o atual.
pub async fn report(account: &Account, reported: Reported, actor: &str) -> laravel::Result<Option<Transaction>> {
    let (asset, created) = find_or_create_asset(&reported.symbol, actor).await?;
    let held = held_quantity(account.id, asset.id).await?;
    let last = last_manual_report(account.id, asset.id).await?;
    let same_cost = match (&reported.total_cost, &last) {
        (None, _) => true,
        (Some(cost), Some(last)) => last.gross_amount.as_ref() == Some(&cost.round(2)),
        (Some(_), None) => false,
    };
    if held == reported.quantity && same_cost {
        return Ok(None);
    }

    let unit_price = unit_price(asset.id, &reported).await?;
    let difference = reported.quantity.clone() - held.clone();
    let sign = if difference > Decimal::default() { "+" } else { "" };
    let notes = format!(
        "{NOTE}: {} {} (antes {}, diferença {sign}{})",
        reported.quantity.normalized(),
        asset.symbol,
        held.normalized(),
        difference.normalized()
    );
    let today = super::quotes::local_date(laravel::now().timestamp())?;
    let gross_amount = reported
        .total_cost
        .clone()
        .unwrap_or_else(|| reported.quantity.clone() * unit_price.clone())
        .round(2);

    let entry = db::transaction(async |tx| {
        audit::set_actor(tx, actor, Origin::Manual).await?;
        create!(Transaction {
            account_id: account.id,
            asset_id: asset.id,
            kind: TransactionKind::PositionAdjustment,
            trade_date: today,
            quantity: reported.quantity.clone(),
            unit_price: unit_price.round(8),
            gross_amount,
            currency: "BRL",
            notes,
            origin: Origin::Manual,
        })
        .await
    })
    .await?;

    RecalculatePositions { asset_id: asset.id }.dispatch().await?;
    SyncCoinGeckoQuotes.dispatch().await?;
    if created {
        SyncCoinGeckoLogos.dispatch().await?;
    }
    Ok(Some(entry))
}

/// Reaproveita o ativo pelo símbolo (inclusive o que veio da OKX); cria cripto cotada no CoinGecko.
async fn find_or_create_asset(symbol: &str, actor: &str) -> laravel::Result<(Asset, bool)> {
    let symbol = symbol.trim().to_uppercase();
    let existing = Asset::query()
        .filter(db::raw!("upper(symbol) = {symbol}"))
        .order_by(Asset::deleted_at.desc())
        .first()
        .await?;
    if let Some(mut asset) = existing {
        if asset.class != AssetClass::Crypto {
            invalid!(symbol => format!("{symbol} já está cadastrado e não é cripto."));
        }
        if asset.deleted_at.is_some() {
            db::transaction(async |tx| {
                audit::set_actor(tx, actor, Origin::Manual).await?;
                update!(asset { deleted_at: None }).await
            })
            .await?;
        }
        return Ok((asset, false));
    }

    let asset = db::transaction(async |tx| {
        audit::set_actor(tx, actor, Origin::Manual).await?;
        create!(Asset {
            name: known_name(&symbol).unwrap_or(&symbol),
            symbol: &symbol,
            class: AssetClass::Crypto,
            currency: "USD",
            price_source: PriceSource::Coingecko,
            origin: Origin::Manual,
        })
        .await
    })
    .await?;
    Ok((asset, true))
}

fn known_name(symbol: &str) -> Option<&'static str> {
    match symbol {
        "BTC" => Some("Bitcoin"),
        "ETH" => Some("Ethereum"),
        "USDT" => Some("Tether"),
        "USDC" => Some("USD Coin"),
        "SOL" => Some("Solana"),
        _ => None,
    }
}

/// Quantidade atual na conta. O último saldo informado vale mesmo antes do recálculo terminar.
async fn held_quantity(account_id: i64, asset_id: i64) -> laravel::Result<Decimal> {
    if let Some(last) = last_entry(account_id, asset_id).await?
        && last.kind == TransactionKind::PositionAdjustment
        && let Some(quantity) = last.quantity
    {
        return Ok(quantity);
    }
    let rows = db::query!(
        "SELECT p.quantity FROM positions_daily p
         WHERE p.asset_id = {asset_id} AND p.account_id = {account_id}
           AND p.on_date = (SELECT max(on_date) FROM positions_daily
                            WHERE asset_id = {asset_id} AND account_id IS NULL)"
    )
    .select()
    .await?;
    match rows.first() {
        Some(row) => Ok(row.try_get("quantity")?),
        None => Ok(Decimal::default()),
    }
}

async fn last_entry(account_id: i64, asset_id: i64) -> laravel::Result<Option<Transaction>> {
    Transaction::query()
        .filter(
            Transaction::account_id.eq(account_id)
                & Transaction::asset_id.eq(asset_id)
                & Transaction::deleted_at.is_null(),
        )
        .order_by(Transaction::trade_date.desc())
        .order_by(Transaction::id.desc())
        .first()
        .await
}

async fn last_manual_report(account_id: i64, asset_id: i64) -> laravel::Result<Option<Transaction>> {
    Ok(last_entry(account_id, asset_id)
        .await?
        .filter(|entry| entry.kind == TransactionKind::PositionAdjustment && entry.origin == Origin::Manual))
}

/// Preço médio do saldo: o custo informado; sem ele, o PM atual do ativo ou a última cotação.
/// O custo só afeta o resultado (lucro/prejuízo); o patrimônio usa sempre a cotação.
async fn unit_price(asset_id: i64, reported: &Reported) -> laravel::Result<Decimal> {
    if let Some(cost) = &reported.total_cost
        && reported.quantity > Decimal::default()
    {
        return Ok(cost.clone() / reported.quantity.clone());
    }
    let rows = db::query!(
        "SELECT avg_price FROM positions_daily
         WHERE asset_id = {asset_id} AND account_id IS NULL AND avg_price > 0
         ORDER BY on_date DESC LIMIT 1"
    )
    .select()
    .await?;
    if let Some(row) = rows.first() {
        return row.try_get("avg_price");
    }
    let prices = super::portfolio::latest_prices().await?;
    Ok(prices
        .get(&asset_id)
        .map(|(price, _)| price.clone())
        .unwrap_or_default())
}
