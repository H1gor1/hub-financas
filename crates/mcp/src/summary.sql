, ledger AS (
    SELECT c.id, c.name, c.kind, c.excluded_from_net_worth,
           coalesce(sum(CASE t.kind WHEN 'withdrawal' THEN -t.gross_amount ELSE t.gross_amount END), 0) AS balance
    FROM accounts c LEFT JOIN transactions t ON t.account_id = c.id AND t.asset_id IS NULL AND t.deleted_at IS NULL
        AND t.kind IN ('initial_balance','contribution','withdrawal','balance_adjustment')
    WHERE c.deleted_at IS NULL GROUP BY c.id
), bank AS (
    -- Conta com extrato usa o extrato; cartão inclui parcelas futuras (dívida já assumida).
    SELECT m.account_id, coalesce(sum(m.amount) FILTER (WHERE m.status = 'posted' OR a.kind = 'credit_card'), 0) AS balance
    FROM bank_movements m JOIN accounts a ON a.id = m.account_id
    WHERE m.deleted_at IS NULL GROUP BY m.account_id
), balances AS (
    SELECT l.id, l.name, l.kind::text AS kind, coalesce(b.balance, l.balance) AS balance, l.excluded_from_net_worth
    FROM ledger l LEFT JOIN bank b ON b.account_id = l.id
), counted AS (
    -- Só o que é do usuário: posições em contas fora do patrimônio saem do valor e do custo.
    SELECT symbol, class, last_price,
           market_value - round(excluded_quantity * last_price, 2) AS market_value,
           total_cost - round(excluded_quantity * avg_price, 2) AS total_cost,
           round(excluded_quantity * last_price, 2) AS excluded_value
    FROM holdings
), totals AS (
    SELECT coalesce(sum(market_value), 0) AS market_value,
           coalesce(sum(total_cost) FILTER (WHERE last_price IS NOT NULL), 0) AS total_cost,
           coalesce(sum(total_cost) FILTER (WHERE last_price IS NULL), 0) AS unpriced_cost,
           coalesce(json_agg(symbol ORDER BY symbol) FILTER (WHERE last_price IS NULL), '[]') AS unpriced,
           (SELECT coalesce(sum(balance), 0) FROM balances WHERE kind <> 'credit_card' AND NOT excluded_from_net_worth) AS cash,
           (SELECT coalesce(sum(balance), 0) FROM balances WHERE kind = 'credit_card' AND NOT excluded_from_net_worth) AS card_debt,
           (SELECT coalesce(sum(balance), 0) FROM balances WHERE excluded_from_net_worth)
               + coalesce(sum(excluded_value), 0) AS set_aside
    FROM counted
)
SELECT row_to_json(report)::text FROM (
    SELECT *, market_value + cash + card_debt AS total, market_value - total_cost AS result,
           round(100 * (market_value - total_cost) / nullif(total_cost, 0), 4) AS result_pct,
           (SELECT coalesce(json_agg(b ORDER BY id), '[]') FROM balances b) AS accounts,
           (SELECT coalesce(json_object_agg(class, value), '{}') FROM (
               SELECT class, sum(market_value) AS value FROM counted GROUP BY class
           ) classes) AS by_class
    FROM totals
) report
