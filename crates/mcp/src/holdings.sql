WITH latest AS (
    SELECT DISTINCT ON (asset_id) asset_id, on_date, quantity, total_cost, avg_price
    FROM positions_daily WHERE account_id IS NULL ORDER BY asset_id, on_date DESC
), priced AS (
    SELECT a.symbol, a.name, a.class::text AS class, p.quantity, p.avg_price, round(p.total_cost, 2) AS total_cost,
           coalesce(q.brl, b.close_price) AS last_price, coalesce(q.on_date, b.snapshot_on) AS price_on,
           coalesce(q.source, CASE WHEN b.close_price IS NOT NULL THEN 'b3_snapshot' END) AS price_source,
           (SELECT json_agg(json_build_object('id', c.id, 'name', c.name, 'quantity', d.quantity,
                                              'excluded_from_net_worth', c.excluded_from_net_worth) ORDER BY c.id)
            FROM positions_daily d JOIN accounts c ON c.id = d.account_id
            WHERE d.asset_id = a.id AND d.on_date = p.on_date AND d.quantity > 0) AS accounts,
           -- Quantidade em contas fora do patrimônio (ex.: guardada para outra pessoa).
           (SELECT coalesce(sum(d.quantity), 0)
            FROM positions_daily d JOIN accounts c ON c.id = d.account_id
            WHERE d.asset_id = a.id AND d.on_date = p.on_date AND c.excluded_from_net_worth) AS excluded_quantity
    FROM latest p JOIN assets a ON a.id = p.asset_id
    LEFT JOIN LATERAL (
        SELECT brl, on_date, source FROM market_prices_brl
        WHERE asset_id = a.id AND on_date <= (now() AT TIME ZONE 'America/Sao_Paulo')::date
        ORDER BY on_date DESC, source_priority, live DESC, quote_time DESC LIMIT 1
    ) q ON true
    LEFT JOIN LATERAL (
        SELECT close_price, snapshot_on FROM b3_position_snapshots
        WHERE q.brl IS NULL AND upper(code) = upper(a.symbol) AND close_price IS NOT NULL
        ORDER BY snapshot_on DESC, id DESC LIMIT 1
    ) b ON true
    WHERE p.quantity > 0 AND a.deleted_at IS NULL
), holdings AS (
    SELECT *, round(quantity * last_price, 2) AS market_value FROM priced
)
