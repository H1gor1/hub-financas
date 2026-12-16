use laravel::db::Transaction;

/// Stablecoins atreladas ao dólar (USDT, USDC, USDG) ganham um último recurso: 1 USD × PTAX do dia.
/// Fica com a menor prioridade, então só vale no dia em que a fonte cripto não trouxe cotação.
/// `CREATE OR REPLACE` mantém as colunas e o GRANT da role somente leitura do MCP.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.query(
        "CREATE OR REPLACE VIEW market_prices_brl AS
         SELECT candidate.asset_id, candidate.on_date, candidate.source, candidate.quote_time, candidate.live,
                CASE candidate.source WHEN 'manual' THEN 0 WHEN 'cotahist' THEN 1
                     WHEN 'brapi' THEN 2 WHEN 'coingecko' THEN 3 WHEN 'usd_peg' THEN 5 ELSE 4 END AS source_priority,
                candidate.amount * CASE WHEN candidate.currency = 'USD' THEN fx.rate ELSE 1 END AS brl
         FROM (
             SELECT p.asset_id, p.on_date, p.source::text AS source, p.close AS amount, p.currency,
                    p.fetched_at AS quote_time, false AS live
             FROM prices p
             UNION ALL
             SELECT i.asset_id, ((COALESCE(i.market_time, i.fetched_at) AT TIME ZONE 'UTC')
                     AT TIME ZONE 'America/Sao_Paulo')::date,
                    i.source::text, i.price, i.currency, COALESCE(i.market_time, i.fetched_at), true
             FROM intraday_quotes i
             UNION ALL
             SELECT a.id, f.on_date, 'ptax', f.rate, 'BRL', f.fetched_at, false
             FROM assets a CROSS JOIN fx_rates f
             WHERE a.class = 'currency' AND upper(a.symbol) = 'USD'
               AND f.base = 'USD' AND f.quote = 'BRL' AND f.source = 'ptax'
             UNION ALL
             SELECT a.id, f.on_date, 'usd_peg', f.rate, 'BRL', f.fetched_at, false
             FROM assets a CROSS JOIN fx_rates f
             WHERE a.class = 'crypto' AND upper(a.symbol) IN ('USDT', 'USDC', 'USDG')
               AND f.base = 'USD' AND f.quote = 'BRL' AND f.source = 'ptax'
         ) candidate
         LEFT JOIN LATERAL (
             SELECT rate FROM fx_rates f
             WHERE candidate.currency = 'USD' AND f.base = 'USD' AND f.quote = 'BRL' AND f.source = 'ptax'
               AND f.on_date <= candidate.on_date AND f.rate > 0
             ORDER BY f.on_date DESC LIMIT 1
         ) fx ON true
         WHERE candidate.amount > 0 AND (candidate.currency = 'BRL' OR fx.rate IS NOT NULL)",
    )
    .statement()
    .await?;
    Ok(())
}
