SELECT coalesce(json_agg(n), '[]')::text FROM (
    SELECT a.symbol, i.kind, i.title, i.url, i.summary, i.published_at, i.fetched_at
    FROM news_items i
    LEFT JOIN assets a ON a.id = i.asset_id
    WHERE $1::text IS NULL OR upper(a.symbol) = upper($1::text)
    ORDER BY coalesce(i.published_at, i.fetched_at) DESC, i.id DESC
    LIMIT $2
) n
