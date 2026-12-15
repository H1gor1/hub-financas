//! Carteira: a posição atual de cada ativo, com o último preço conhecido.
//!
//! Por enquanto o preço vem só da Posição B3 importada; as cotações automáticas entram na fase 2.

use laravel::db;
use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use serde::Serialize;

/// Uma linha da carteira (posição consolidada no CPF).
#[derive(Clone, Debug, Serialize)]
pub struct Holding {
    pub asset_id: i64,
    pub symbol: String,
    pub name: String,
    pub class: String,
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
         SELECT a.id, a.symbol, a.name, a.class::text AS class,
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
             SELECT candidate.on_date, candidate.source,
                    candidate.amount * CASE WHEN candidate.currency = 'USD' THEN fx.rate ELSE 1 END AS brl
             FROM (
                 SELECT p.on_date, p.source::text AS source, p.close AS amount, p.currency,
                        p.fetched_at AS quote_time, 0 AS live
                 FROM prices p WHERE p.asset_id = a.id
                 UNION ALL
                 SELECT ((COALESCE(i.market_time, i.fetched_at) AT TIME ZONE 'UTC')
                         AT TIME ZONE 'America/Sao_Paulo')::date,
                        i.source::text, i.price, i.currency, COALESCE(i.market_time, i.fetched_at), 1
                 FROM intraday_quotes i WHERE i.asset_id = a.id
                 UNION ALL
                 SELECT f.on_date, 'ptax', f.rate, 'BRL', f.fetched_at, 0
                 FROM fx_rates f WHERE a.class = 'currency' AND upper(a.symbol) = 'USD'
                   AND f.base = 'USD' AND f.quote = 'BRL'
             ) candidate
             LEFT JOIN LATERAL (
                 SELECT rate FROM fx_rates f
                 WHERE candidate.currency = 'USD' AND f.base = 'USD' AND f.quote = 'BRL'
                   AND f.on_date <= candidate.on_date AND f.rate > 0
                 ORDER BY f.on_date DESC LIMIT 1
             ) fx ON true
             WHERE candidate.on_date <= {today} AND candidate.amount > 0
               AND (candidate.currency = 'BRL' OR fx.rate IS NOT NULL)
             ORDER BY candidate.on_date DESC,
                      CASE candidate.source WHEN 'manual' THEN 0 WHEN 'cotahist' THEN 1
                           WHEN 'brapi' THEN 2 WHEN 'coingecko' THEN 3 ELSE 4 END,
                      candidate.live DESC, candidate.quote_time DESC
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

            Ok(Holding {
                asset_id: row.try_get("id")?,
                symbol: row.try_get("symbol")?,
                name: row.try_get("name")?,
                class: row.try_get("class")?,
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

fn fraction(part: &Decimal, whole: &Decimal) -> Option<Decimal> {
    (!whole.is_zero()).then(|| (part.clone() / whole.clone()).round(6).normalized())
}
