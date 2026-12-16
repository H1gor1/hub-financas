//! Carteira: a posição atual de cada ativo, com o último preço conhecido.
//!
//! Por enquanto o preço vem só da Posição B3 importada; as cotações automáticas entram na fase 2.

use std::collections::BTreeMap;

use laravel::db;
use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use serde::Serialize;

use crate::services::logos;

/// Uma linha da carteira (posição consolidada no CPF).
#[derive(Clone, Debug, Serialize)]
pub struct Holding {
    pub asset_id: i64,
    pub symbol: String,
    pub name: String,
    pub class: String,
    pub logo_url: Option<String>,
    /// Contas onde o ativo está custodiado, separadas por vírgula.
    pub accounts: String,
    pub quantity: Decimal,
    pub avg_price: Decimal,
    pub total_cost: Decimal,
    pub last_price: Option<Decimal>,
    pub price_on: Option<Date>,
    pub price_source: Option<String>,
    pub market_value: Option<Decimal>,
    pub result: Option<Decimal>,
    /// Fração (0.1 = 10%), como o `formatPct` do front espera.
    pub result_pct: Option<Decimal>,
}

/// Totais do topo da página. Só somam ativos com preço; o custo dos sem preço fica à parte.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Summary {
    pub total_cost: Decimal,
    pub market_value: Decimal,
    pub result: Decimal,
    pub result_pct: Option<Decimal>,
    pub unpriced_cost: Decimal,
}

pub async fn holdings() -> laravel::Result<Vec<Holding>> {
    // Cada lateral avalia um ativo e preserva o snapshot B3 como último recurso.
    let today = crate::services::quotes::local_date(laravel::now().timestamp())?;
    let rows = db::query!(
        "WITH latest AS ( \
             SELECT DISTINCT ON (asset_id) asset_id, on_date, quantity, total_cost, avg_price \
             FROM positions_daily \
             WHERE account_id IS NULL \
             ORDER BY asset_id, on_date DESC \
         )
         SELECT a.id, a.symbol, a.name, a.class::text AS class, a.logo_path,
                total.quantity, total.avg_price, total.total_cost,
                COALESCE(quote.brl, snapshot.close_price) AS close_price,
                COALESCE(quote.on_date, snapshot.snapshot_on) AS price_on,
                COALESCE(quote.source, CASE WHEN snapshot.close_price IS NOT NULL THEN 'b3_snapshot' END) AS price_source,
                coalesce(( \
                    SELECT string_agg(acc.name, ', ' ORDER BY acc.name) \
                    FROM positions_daily per_account JOIN accounts acc ON acc.id = per_account.account_id \
                    WHERE per_account.asset_id = total.asset_id \
                      AND per_account.on_date = total.on_date AND per_account.quantity > 0 \
                ), '') AS accounts \
         FROM latest total \
         JOIN assets a ON a.id = total.asset_id \
         LEFT JOIN LATERAL (
             SELECT on_date, source, brl FROM market_prices_brl
             WHERE asset_id = a.id AND on_date <= {today}
             ORDER BY on_date DESC, source_priority, live DESC, quote_time DESC
             LIMIT 1
         ) quote ON true
         LEFT JOIN LATERAL (
             SELECT s.close_price, s.snapshot_on
             FROM b3_position_snapshots s
             WHERE quote.brl IS NULL AND upper(s.code) = upper(a.symbol) AND s.close_price IS NOT NULL
             ORDER BY s.snapshot_on DESC, s.id DESC LIMIT 1
         ) snapshot ON true
         WHERE total.quantity > 0 AND a.deleted_at IS NULL \
         ORDER BY a.class, a.symbol"
    )
    .select()
    .await?;

    rows.into_iter()
        .map(|row| {
            let quantity: Decimal = row.try_get("quantity")?;
            let total_cost = row.try_get::<Decimal>("total_cost")?.round(2);
            let avg_price: Decimal = row.try_get("avg_price")?;
            let last_price: Option<Decimal> = row.try_get("close_price")?;
            let market_value = last_price
                .as_ref()
                .map(|price| (quantity.clone() * price.clone()).round(2));
            let result = market_value.as_ref().map(|value| value.clone() - total_cost.clone());

            let asset_id: i64 = row.try_get("id")?;
            let class: String = row.try_get("class")?;
            let logo_path: Option<String> = row.try_get("logo_path")?;
            let logo_url = if matches!(class.as_str(), "fixed_income" | "cdi_box") {
                None
            } else {
                logos::url_for(asset_id, logo_path.as_deref())
            };

            Ok(Holding {
                asset_id,
                symbol: row.try_get("symbol")?,
                name: row.try_get("name")?,
                class,
                logo_url,
                accounts: row.try_get("accounts")?,
                result_pct: result.as_ref().and_then(|result| fraction(result, &total_cost)),
                quantity: quantity.normalized(),
                avg_price: avg_price.normalized(),
                total_cost,
                last_price: last_price.map(|price| price.normalized()),
                price_on: row.try_get("price_on")?,
                price_source: row.try_get("price_source")?,
                market_value,
                result,
            })
        })
        .collect()
}

pub fn summarize(holdings: &[Holding]) -> Summary {
    let mut summary = Summary::default();
    for holding in holdings {
        match &holding.market_value {
            Some(value) => {
                summary.total_cost = summary.total_cost.clone() + holding.total_cost.clone();
                summary.market_value = summary.market_value.clone() + value.clone();
            }
            None => summary.unpriced_cost = summary.unpriced_cost.clone() + holding.total_cost.clone(),
        }
    }
    summary.result = summary.market_value.clone() - summary.total_cost.clone();
    summary.result_pct = fraction(&summary.result, &summary.total_cost);
    summary
}

/// Um ativo dentro de uma conta (ex.: BTC na "OKX Pay"), avaliado pela última cotação.
#[derive(Clone, Debug, Serialize)]
pub struct AccountHolding {
    pub account_id: i64,
    pub asset_id: i64,
    pub symbol: String,
    pub name: String,
    pub class: String,
    pub logo_url: Option<String>,
    pub quantity: Decimal,
    pub market_value: Option<Decimal>,
}

/// Posição de cada conta no último dia recalculado de cada ativo.
pub async fn by_account() -> laravel::Result<Vec<AccountHolding>> {
    let prices = latest_prices().await?;
    let rows = db::query!(
        "WITH latest AS (
             SELECT asset_id, max(on_date) AS on_date FROM positions_daily
             WHERE account_id IS NULL GROUP BY asset_id
         )
         SELECT p.account_id, p.quantity, a.id, a.symbol, a.name, a.class::text AS class, a.logo_path
         FROM positions_daily p
         JOIN latest l ON l.asset_id = p.asset_id AND l.on_date = p.on_date
         JOIN assets a ON a.id = p.asset_id
         WHERE p.account_id IS NOT NULL AND p.quantity > 0 AND a.deleted_at IS NULL
         ORDER BY p.account_id, a.symbol"
    )
    .select()
    .await?;

    rows.into_iter()
        .map(|row| {
            let asset_id: i64 = row.try_get("id")?;
            let quantity: Decimal = row.try_get("quantity")?;
            let class: String = row.try_get("class")?;
            let logo_path: Option<String> = row.try_get("logo_path")?;
            Ok(AccountHolding {
                account_id: row.try_get("account_id")?,
                asset_id,
                symbol: row.try_get("symbol")?,
                name: row.try_get("name")?,
                logo_url: (!matches!(class.as_str(), "fixed_income" | "cdi_box"))
                    .then(|| logos::url_for(asset_id, logo_path.as_deref()))
                    .flatten(),
                class,
                market_value: prices
                    .get(&asset_id)
                    .map(|(price, _)| (quantity.clone() * price.clone()).round(2).normalized()),
                quantity: quantity.normalized(),
            })
        })
        .collect()
}

/// Última cotação conhecida em reais (e data) para cada ativo ativo, com a mesma precedência da Carteira.
pub async fn latest_prices() -> laravel::Result<BTreeMap<i64, (Decimal, Date)>> {
    let today = crate::services::quotes::local_date(laravel::now().timestamp())?;
    let rows = db::query!(
        "SELECT a.id,
                COALESCE(quote.brl, snapshot.close_price) AS close_price,
                COALESCE(quote.on_date, snapshot.snapshot_on) AS price_on
         FROM assets a
         LEFT JOIN LATERAL (
             SELECT on_date, brl FROM market_prices_brl
             WHERE asset_id = a.id AND on_date <= {today}
             ORDER BY on_date DESC, source_priority, live DESC, quote_time DESC
             LIMIT 1
         ) quote ON true
         LEFT JOIN LATERAL (
             SELECT s.close_price, s.snapshot_on
             FROM b3_position_snapshots s
             WHERE quote.brl IS NULL AND upper(s.code) = upper(a.symbol) AND s.close_price IS NOT NULL
             ORDER BY s.snapshot_on DESC, s.id DESC LIMIT 1
         ) snapshot ON true
         WHERE a.deleted_at IS NULL
           AND COALESCE(quote.brl, snapshot.close_price) IS NOT NULL"
    )
    .select()
    .await?;

    let mut out = BTreeMap::new();
    for row in rows {
        let id: i64 = row.try_get("id")?;
        let price: Decimal = row.try_get("close_price")?;
        let on_date: Date = row.try_get("price_on")?;
        out.insert(id, (price.normalized(), on_date));
    }
    Ok(out)
}

fn fraction(part: &Decimal, whole: &Decimal) -> Option<Decimal> {
    (!whole.is_zero()).then(|| (part.clone() / whole.clone()).round(6).normalized())
}
