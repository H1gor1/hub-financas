, balances AS (
    SELECT c.id, c.name, coalesce(sum(CASE t.kind WHEN 'withdrawal' THEN -t.gross_amount ELSE t.gross_amount END), 0) AS balance
    FROM accounts c LEFT JOIN transactions t ON t.account_id = c.id AND t.asset_id IS NULL AND t.deleted_at IS NULL
        AND t.kind IN ('initial_balance','contribution','withdrawal','balance_adjustment')
    WHERE c.deleted_at IS NULL GROUP BY c.id
), totals AS (
    SELECT coalesce(sum(market_value), 0) AS market_value,
           coalesce(sum(total_cost) FILTER (WHERE last_price IS NOT NULL), 0) AS total_cost,
           coalesce(sum(total_cost) FILTER (WHERE last_price IS NULL), 0) AS unpriced_cost,
           coalesce(json_agg(symbol ORDER BY symbol) FILTER (WHERE last_price IS NULL), '[]') AS unpriced,
           (SELECT coalesce(sum(balance), 0) FROM balances) AS cash
    FROM holdings
)
SELECT row_to_json(report)::text FROM (
    SELECT *, market_value + cash AS total, market_value - total_cost AS result,
           round(100 * (market_value - total_cost) / nullif(total_cost, 0), 4) AS result_pct,
           (SELECT coalesce(json_agg(b ORDER BY id), '[]') FROM balances b) AS accounts,
           (SELECT coalesce(json_object_agg(class, value), '{}') FROM (
               SELECT class, sum(market_value) AS value FROM holdings GROUP BY class
           ) classes) AS by_class
    FROM totals
) report
