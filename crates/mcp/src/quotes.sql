SELECT coalesce(json_agg(q), '[]')::text FROM (
    SELECT a.symbol, p.on_date, p.brl, p.source, p.quote_time, p.live
    FROM market_prices_brl p JOIN assets a ON a.id = p.asset_id
    WHERE a.deleted_at IS NULL AND ($1::text IS NULL OR upper(a.symbol) = upper($1))
        AND p.on_date <= (now() AT TIME ZONE 'America/Sao_Paulo')::date
    ORDER BY p.on_date DESC, p.quote_time DESC, a.symbol, p.source_priority LIMIT $2
) q
