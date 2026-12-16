SELECT coalesce(json_agg(t), '[]')::text FROM (
    SELECT t.id, t.trade_date, t.account_id, c.name AS account, a.symbol, t.kind,
           t.quantity, t.unit_price, t.gross_amount, t.currency, t.fees, t.taxes_withheld
    FROM transactions t JOIN accounts c ON c.id = t.account_id LEFT JOIN assets a ON a.id = t.asset_id
    WHERE t.deleted_at IS NULL AND ($1::text IS NULL OR upper(a.symbol) = upper($1))
        AND ($2::bigint IS NULL OR t.account_id = $2)
        AND ($3::date IS NULL OR t.trade_date >= $3::date)
        AND ($4::date IS NULL OR t.trade_date <= $4::date)
    ORDER BY t.trade_date DESC, t.id DESC LIMIT $5 OFFSET $6
) t
