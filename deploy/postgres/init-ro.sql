-- Executar uma vez, após as migrações, com psql -1 -v ON_ERROR_STOP=1.
CREATE ROLE patrimonio_ro LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
ALTER ROLE patrimonio_ro SET default_transaction_read_only = on;
ALTER ROLE patrimonio_ro SET statement_timeout = '5s';
GRANT USAGE ON SCHEMA public TO patrimonio_ro;
GRANT SELECT ON public.accounts, public.assets, public.transactions, public.positions_daily,
    public.market_prices_brl, public.b3_position_snapshots, public.api_quota, public.job_runs,
    public.bank_movements
    TO patrimonio_ro;

DO $$
BEGIN
    IF to_regclass('public.news_items') IS NOT NULL THEN
        GRANT SELECT ON public.news_items TO patrimonio_ro;
    END IF;
    IF to_regclass('public.mcp_tokens') IS NOT NULL THEN
        GRANT SELECT (id, prefix, token_hash, expires_at, revoked_at) ON public.mcp_tokens TO patrimonio_ro;
    END IF;
END $$;
