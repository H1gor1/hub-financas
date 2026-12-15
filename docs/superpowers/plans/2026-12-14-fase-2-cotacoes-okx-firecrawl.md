# Fase 2 — Cotações (brapi/CoinGecko), OKX somente leitura, Firecrawl/SearXNG (WireGuard) e MCP — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Automatizar cotações e histórico diário de ativos B3 (brapi.dev) e cripto/USD (CoinGecko + PTAX), integrar leitura idempotente da OKX (API v5 read-only), ligar o notebook `serverlocal` via WireGuard puro para rodar Firecrawl + SearXNG em usos concretos de notícias/RI com fallback gracioso, e (opcional/modular) publicar o servidor MCP somente leitura (`rmcp`) para consultas via Claude Code.

**Architecture:** Novos clientes HTTP puros em `crates/providers` (sem banco; testáveis com servidor mock local `wiremock`/`axum` ou fixtures JSON) seguindo a separação da Fase 1. O app Laravel for Rust orquestra migrações, models, jobs agendados (`patrimonio-scheduler` + `patrimonio-worker`), controle de cota e telas mínimas de status/notícias/sincronização. O notebook `serverlocal` roda Docker Compose isolado atrás do túnel WireGuard (`10.77.0.1` VM ⇄ `10.77.0.2` notebook). O servidor MCP roda como binário separado (`crates/mcp`) conectado com role PostgreSQL `patrimonio_ro` (somente `SELECT`) e sem acesso à rede de saída.

**Tech Stack:** Rust (edition 2024, MSRV 1.99), `laravel-rust = "=0.3.0"`, `reqwest` (rustls, sem OpenSSL), `hmac` + `sha2` + `base64` (assinatura OKX), `rust_decimal`, `rmcp` (v3, `transport-streamable-http-server`) + `axum 0.8`; PostgreSQL 18 + Redis 8; WireGuard (`wireguard-tools`); Docker Compose no notebook Debian 13 (Firecrawl GHCR + SearXNG GHCR).

**Spec:** `docs/superpowers/specs/2026-12-14-patrimonio-design.md` e `docs/decisions.md` (seção "Fase 2 — rede até o notebook").

**Fora do escopo deste plano (em paralelo por outros agentes):**
- UX da Visão geral, gráficos (ECharts) e adaptação mobile (Astra).
- Módulo de cartão alimentação (Sol).

---

## Referências verificadas (documentação atual)

- **brapi.dev — Docs, autenticação, cotação, histórico e limites:**
  - https://brapi.dev/docs
  - https://brapi.dev/docs/autenticacao
  - https://brapi.dev/docs/acoes
  - https://brapi.dev/docs/limites
  - Resumo verificado: plano gratuito = **1.000 req/mês**, **1 ativo/req**, **1 req simultânea**, delay ~30 min, histórico até **3 meses** (`range=3mo&interval=1d`), sem dividendos/câmbio/cripto. Header preferencial: `Authorization: Bearer <token>`. Headers de cota/limite: `RateLimit-Limit`, `RateLimit-Remaining`, `RateLimit-Reset`, `Retry-After`, `X-Brapi-Concurrency-Limit`. Sandbox sem token aceita apenas `PETR4`, `MGLU3`, `VALE3`, `ITUB4` (20 req/min/IP). Suporta ações, FIIs, ETFs, BDRs e índices (`^BVSP`, `IFIX`, onde OHLC intradiário pode vir `null`). A rota v1 `GET /api/quote/{ticker}?range=...&interval=1d` retorna `regularMarketPrice`/`regularMarketTime` **e** `historicalDataPrice` na mesma chamada (economiza cota frente à v2 separada `/api/v2/stocks/quote` + `/api/v2/stocks/historical`).
- **OKX API v5 — Autenticação, permissões e endpoints somente leitura:**
  - https://www.okx.com/docs-v5/en/
  - Assinatura: `OK-ACCESS-KEY`, `OK-ACCESS-TIMESTAMP` (ISO-8601 UTC com ms, tolerância 30 s — erro `50102`), `OK-ACCESS-PASSPHRASE`, `OK-ACCESS-SIGN = Base64(HMAC-SHA256(secret, timestamp + method + requestPath + body))`.
  - Verificação de permissão: `GET /api/v5/account/config` → campo `perm` (`"read_only"`, `"trade"`, `"withdraw"`).
  - Saldos: `GET /api/v5/account/balance` (trading, 10 req/2s), `GET /api/v5/asset/balances` (funding, 6 req/s), `GET /api/v5/finance/savings/balance` (Simple Earn), `GET /api/v5/asset/asset-valuation` (1 req/2s).
  - Histórico: `GET /api/v5/trade/fills-history` (últimos 3 meses, 10 req/2s), `GET /api/v5/account/bills` (7 dias, 5 req/2s), `GET /api/v5/account/bills-archive` (3 meses, 5 req/2s), `GET /api/v5/asset/deposit-history` (6 req/s), `GET /api/v5/asset/withdrawal-history` (6 req/s). Erro de rate limit: código `50011`.
- **CoinGecko Demo API:**
  - https://docs.coingecko.com/reference/introduction
  - https://docs.coingecko.com/reference/simple-price
  - https://docs.coingecko.com/reference/coins-id-market-chart
  - Resumo verificado: base `https://api.coingecko.com/api/v3`, header `x-cg-demo-api-key: <chave>`. Plano Demo gratuito: **10.000 chamadas/mês**, **100 req/min**, histórico `market_chart` limitado aos últimos **365 dias** (acima de 90 dias, pontos diários às 00:00 UTC). Suporta `vs_currencies=brl,usd` (plural em `simple/price`) e `vs_currency=brl` (singular em `market_chart`).
- **Firecrawl self-hosted & SearXNG:**
  - https://docs.firecrawl.dev/contributing/self-host
  - https://github.com/firecrawl/firecrawl/blob/main/docker-compose.yaml
  - https://docs.firecrawl.dev/api-reference/endpoint/scrape
  - https://docs.firecrawl.dev/api-reference/endpoint/search
  - https://docs.searxng.org/admin/installation-docker.html
  - https://docs.searxng.org/admin/settings/settings.html
  - Resumo verificado: Firecrawl self-hosted usa `ghcr.io/firecrawl/firecrawl`, `ghcr.io/firecrawl/playwright-service`, `ghcr.io/firecrawl/nuq-postgres`, `rabbitmq` e `redis`, com `USE_DB_AUTHENTICATION=false` (sem auth própria → obrigatório restringir ao túnel WireGuard) e `SEARXNG_ENDPOINT=http://searxng:8080`. SearXNG (`ghcr.io/searxng/searxng`) desabilita JSON por padrão; exige `search.formats: [html, json]` e `limiter: false` no `settings.yml`. API v2: `POST /v2/scrape` e `POST /v2/search` com `formats: [{ type: "markdown" }]` e `onlyMainContent: true`.
- **WireGuard no Oracle Linux 9 (UEK) e Debian 13:**
  - https://docs.oracle.com/en/operating-systems/oracle-linux/9/network/network-ConfiguringWireGuard.html
  - https://wiki.debian.org/WireGuard
  - Resumo verificado: o kernel UEK do Oracle Linux 9 inclui o módulo `wireguard` nativamente (`dnf install -y wireguard-tools`); Debian 13 inclui `wireguard-tools` no repositório padrão.
- **MCP Rust SDK (`rmcp`):**
  - https://github.com/modelcontextprotocol/rust-sdk
  - https://docs.rs/rmcp
  - Resumo verificado: crate `rmcp` (v3, features `server`, `macros`, `transport-streamable-http-server`) expõe `StreamableHttpService` como serviço Tower montável em `axum::Router::nest_service("/mcp", service)`.

---

## Global Constraints

- Manter todas as restrições da Fase 1: `laravel-rust = "=0.3.0"`, MSRV 1.99, dinheiro/preços em `Decimal` (nunca `f64`), edição manual vence importação (`locked_fields`), repo público sem segredos/dados reais, nada na porta `8080` ou com nome `portfolio`, zero custo na Oracle/GitHub/APIs.
- **Falha externa nunca derruba o sistema:** brapi fora do ar, cota esgotada, OKX indisponível ou notebook `serverlocal` offline → registra em `job_runs` (status + erro legível) e segue.
- **OKX estritamente somente leitura:** o código do cliente `providers::okx` **não implementa** nenhum endpoint de ordem, saque, transferência ou configuração de conta; e antes de qualquer leitura valida `GET /api/v5/account/config` exigindo `perm == "read_only"` (recusa se contiver `trade` ou `withdraw`).
- **Notebook `serverlocal` (5,7 GiB RAM, i5-2450M sem AVX2, Wi-Fi, sem bateria):** todas as imagens vêm prontas do GHCR/Docker Hub com tag/digest fixos (nunca compilar no notebook, nunca usar `:latest`), limites rígidos de memória somando ≤ 3,8 GiB, concorrência 1–2, sem LLM local/AVX2; Firecrawl publicado **apenas** no IP do túnel (`10.77.0.2:3002`), SearXNG **sem porta publicada** (só rede interna do Docker).
- **Segurança da rede WireGuard:** VM escuta UDP `51820` (`10.77.0.1/24`), notebook disca com `PersistentKeepalive = 25` (`10.77.0.2/24`). Na VM, interface `wg0` fica na zona `drop` do `firewalld` (bloqueia conexões novas vindas do notebook; permite apenas respostas `ESTABLISHED,RELATED` a requisições iniciadas pela VM).
- **MCP somente leitura garantido pelo banco:** binário separado com role `patrimonio_ro` (`SELECT` apenas nas tabelas de leitura), sem acesso a `patrimonio-egress`, autenticado por `Authorization: Bearer` (comparação constante do hash SHA-256) e rate limit no Caddy.

## Review Focus

- **Orçamento brapi.dev:** rodar `SyncBrapiQuotes` com 1 ativo/req sequencial, nunca paralelo; atualizar `api_quota` pelos headers `RateLimit-*`; interromper execução automática quando `remaining <= brapi_monthly_reserve`; falha em 1 ticker não interrompe os demais. (Tasks 1–3)
- **Prioridade de preço na Carteira:** `manual > cotahist > brapi > coingecko > b3_position_snapshots` (sem quebrar o fallback da Fase 1). (Task 2, Task 3)
- **Segurança OKX:** teste automatizado provando que chave com `perm = "read_only,trade"` ou `"read_only,withdraw"` é recusada antes de ler saldos/fills; reimportar os mesmos fills/bills gera 0 duplicatas e preserva `locked_fields`. (Task 5)
- **Resiliência do túnel/Firecrawl:** quando `10.77.0.2:3002` não responde (notebook desligado), o job termina limpo em poucos segundos (timeout de conexão 4 s), grava aviso em `job_runs` e não afeta cotações nem UI. (Task 7)
- **Isolamento MCP:** `patrimonio_ro` não consegue executar `INSERT`/`UPDATE`/`DELETE` nem ler `sessions`; requisição sem Bearer válido retorna `401`. (Task 8)

---

## File Structure

```text
Cargo.toml                                     # workspace += "crates/providers", ("crates/mcp" na Task 8)
crates/providers/
  Cargo.toml                                   # reqwest (rustls), serde, rust_decimal, hmac, sha2, base64, thiserror
  src/
    lib.rs                                     # traits QuoteProvider, CryptoPriceProvider, ExchangeReader, ScraperClient
    http.rs                                    # cliente base com timeouts, retry com backoff e respeito a Retry-After
    brapi.rs                                   # cliente brapi.dev (v1 /api/quote/{ticker} + leitura de RateLimit-*)
    coingecko.rs                               # cliente CoinGecko Demo (/simple/price + /coins/{id}/market_chart)
    okx.rs                                     # cliente OKX v5 read-only (HMAC-SHA256, check perm, balances/fills/bills)
    firecrawl.rs                               # cliente Firecrawl v2 (/v2/scrape, /v2/search) + resumo extrativo
  tests/
    brapi.rs  coingecko.rs  okx.rs  firecrawl.rs
database/migrations/
  2026_12_15_100100_create_prices_table.rs
  2026_12_15_100200_create_intraday_quotes_table.rs
  2026_12_15_100300_create_api_quota_table.rs
  2026_12_15_100400_create_news_tables.rs      # news_sources + news_items
src/
  models/{price,news}.rs                       # Price, IntradayQuote, ApiQuota, NewsSource, NewsItem
  config/services.rs                           # seções Brapi, CoinGecko, Okx, Firecrawl
  services/
    quotes/{mod,brapi,coingecko}.rs            # grava prices/intraday_quotes/api_quota, respeita reserva e prioridade
    okx_sync.rs                                # importa fills/bills com origin=api + relatório de conciliação de saldo
    news_sync.rs                               # busca/scrape via Firecrawl, deduplica content_hash, resumo extrativo
    portfolio.rs                               # passa a ler preço mais recente (prices/intraday_quotes → fallback B3)
  jobs/
    sync_brapi_quotes.rs
    sync_coingecko_quotes.rs
    sync_okx.rs
    sync_news.rs
  console/mod.rs                               # agenda jobs (America/Sao_Paulo)
  http/handlers/
    quotes.rs                                  # POST /quotes/refresh ("Atualizar agora" com aviso de cota)
    okx.rs                                     # GET/POST /integrations/okx (conciliação e sincronização)
    news.rs                                    # GET /news + CRUD de news_sources + POST /news/refresh
    status.rs                                  # GET /status (job_runs, api_quota, saúde do notebook Firecrawl)
resources/js/pages/
  News/Index.vue
  Status/Index.vue
deploy/
  notebook/
    docker-compose.yml                         # Firecrawl GHCR + SearXNG (limites 5,7 GiB, bind 10.77.0.2:3002)
    .env.example
    searxng/settings.yml.example
  wireguard/
    vm-wg0.conf.example                        # Oracle Linux 9 (10.77.0.1/24, ListenPort 51820)
    notebook-wg0.conf.example                  # Debian 13 (10.77.0.2/24, PersistentKeepalive=25)
  postgres/
    init-ro.sql                                # role patrimonio_ro (SELECT apenas nas tabelas de domínio)
  quadlet/
    patrimonio-mcp.container                   # (Task 8) 96M/25%, 127.0.0.1:8091, só rede interna
  caddy/patrimonio.caddy                       # bloco /mcp* (bearer + rate limit, sem Authelia) na Task 8
crates/mcp/                                    # (Task 8) binário patrimônio-mcp com rmcp v3 + sqlx/tokio-postgres RO
```

---

### Task 1: Crate `providers` — cliente brapi.dev com controle de cota

**Files:**
- Create: `crates/providers/Cargo.toml`, `crates/providers/src/lib.rs`, `crates/providers/src/http.rs`, `crates/providers/src/brapi.rs`
- Modify: `Cargo.toml` (adicionar `"crates/providers"` ao workspace)
- Test: `crates/providers/tests/brapi.rs`

**Interfaces:**
```rust
pub struct QuoteBar {
    pub on_date: NaiveDate,
    pub open: Option<Decimal>,
    pub high: Option<Decimal>,
    pub low: Option<Decimal>,
    pub close: Decimal,
    pub volume: Option<i64>,
}
pub struct BrapiQuote {
    pub symbol: String,
    pub currency: String,
    pub regular_market_price: Decimal,
    pub regular_market_time: Option<DateTime<Utc>>,
    pub history: Vec<QuoteBar>,
}
pub struct QuotaSnapshot {
    pub limit: Option<i64>,
    pub remaining: Option<i64>,
    pub reset_at: Option<DateTime<Utc>>,
}
pub enum ProviderError {
    Unauthorized,
    QuotaExceeded { reset_at: Option<DateTime<Utc>> },
    RateLimited { retry_after_secs: u64, concurrency_limit: Option<u32> },
    NotFound(String),
    Http(String),
    Decode(String),
}
impl BrapiClient {
    pub fn new(base_url: String, token: String) -> Self;
    /// Busca 1 ticker por vez (`GET /api/quote/{ticker}?range={range}&interval=1d`).
    pub async fn fetch_ticker(&self, ticker: &str, range: BrapiRange) -> Result<(BrapiQuote, QuotaSnapshot), ProviderError>;
}
```

- [ ] **Step 1: Testes com servidor HTTP mock local (`axum` ou `wiremock`)** em `crates/providers/tests/brapi.rs`:
  - `sends_bearer_token_and_parses_quote_and_history` — envia `Authorization: Bearer ...` (nunca na query string), lê `regularMarketPrice`, `regularMarketTime` e `historicalDataPrice` (incluindo barra de índice com `open/high/low = null`).
  - `reads_ratelimit_headers_into_quota_snapshot` — lê `RateLimit-Limit: 1000`, `RateLimit-Remaining: 842`, `RateLimit-Reset`.
  - `retries_once_on_429_respecting_retry_after` — devolve `429` com `Retry-After: 0` e `X-Brapi-Concurrency-Limit: 1`, depois `200` → sucesso.
  - `returns_not_found_for_unknown_ticker_without_retrying` — `404` retorna `ProviderError::NotFound` imediatamente.
  - `returns_unauthorized_on_401_and_quota_exceeded_on_402` — erros terminais que abortam o lote.
- [ ] **Step 2:** `cargo test -p providers` → FAIL.
- [ ] **Step 3:** implementar `BrapiClient` sobre `reqwest` (com `rustls-tls`, timeout de conexão 10 s, timeout total 20 s). Sem paralelismo interno; 1 ticker por chamada (`range=5d` para diário, `range=3mo` para backfill inicial).
- [ ] **Step 4:** `cargo test -p providers` → PASS.
- [ ] **Step 5:** commit `feat(providers): cliente brapi.dev com histórico e leitura de cota`.

---

### Task 2: Tabelas de mercado (`prices`, `intraday_quotes`, `api_quota`) e integração na Carteira

**Files:**
- Create: `database/migrations/2026_12_15_100100_create_prices_table.rs`, `database/migrations/2026_12_15_100200_create_intraday_quotes_table.rs`, `database/migrations/2026_12_15_100300_create_api_quota_table.rs`, `src/models/price.rs`
- Modify: `src/models/mod.rs`, `src/services/portfolio.rs`
- Test: `tests/prices.rs`

**Schema:**
- `prices`: `id`, `asset_id` (FK cascade), `on_date` (`date`), `open/high/low` (`numeric(20,8)` nullable), `close` (`numeric(20,8)`), `volume` (`bigint` nullable), `currency` (`char(3)`), `source` (enum: `manual`, `cotahist`, `brapi`, `coingecko`), `fetched_at` (`timestamp`), timestamps. Índice único `(asset_id, on_date, source)`.
- `intraday_quotes`: `id`, `asset_id` (FK unique cascade), `price` (`numeric(20,8)`), `currency` (`char(3)`), `source` (enum), `market_time` (`timestamp` nullable), `fetched_at` (`timestamp`), timestamps.
- `api_quota`: `id`, `provider` (`varchar(40)`), `cycle` (`varchar(20)`, ex.: `"2026-12"`), `used` (`bigint`), `limit_total` (`bigint` nullable), `remaining` (`bigint` nullable), `reset_at` (`timestamp` nullable), timestamps. Índice único `(provider, cycle)`.

**Regra de prioridade de preço em `portfolio::holdings()`:**
1. Preço mais recente por data/prioridade: entre `intraday_quotes` (se mais novo ou igual à última data de `prices`) e `prices` (prioridade na mesma data: `manual > cotahist > brapi > coingecko`).
2. Fallback: se não houver linha em `intraday_quotes` nem `prices`, mantém a consulta atual de `b3_position_snapshots` (compatível 100% com a Fase 1).

- [ ] **Step 1: Testes** em `tests/prices.rs`:
  - `portfolio_prefers_brapi_quote_over_older_b3_snapshot` — ativo com snapshot B3 antigo e `intraday_quotes` mais novo usa o preço novo e mostra a data correta.
  - `price_source_priority_manual_beats_cotahist_and_brapi` — duas linhas em `prices` na mesma data (`brapi` e `manual`) → `manual` vence.
  - `portfolio_falls_back_to_b3_snapshot_when_no_quote_exists` — regressão da Fase 1.
- [ ] **Step 2:** `cargo test --test prices` → FAIL.
- [ ] **Step 3:** criar migrations, models e atualizar `src/services/portfolio.rs`.
- [ ] **Step 4:** `cargo test --test prices --test portfolio` → PASS.
- [ ] **Step 5:** commit `feat: tabelas de preços, cotação intradiária e controle de cota`.

---

### Task 3: Job agendado de cotações B3 (`SyncBrapiQuotes`) e "Atualizar agora"

**Files:**
- Create: `src/services/quotes/mod.rs`, `src/services/quotes/brapi.rs`, `src/jobs/sync_brapi_quotes.rs`, `src/http/handlers/quotes.rs`
- Modify: `src/config/services.rs` (seção `Brapi { token, base_url }`), `src/services/mod.rs`, `src/jobs/mod.rs`, `src/http/handlers/mod.rs`, `src/routes/web.rs`, `src/console/mod.rs`, `.env.example`, `deploy/quadlet/patrimonio-{web,worker,scheduler}.container`
- Test: `tests/brapi_sync.rs`

**Comportamento e orçamento (plano gratuito 1.000 req/mês):**
- **Seleção de ativos:** `assets` ativos (`deleted_at IS NULL`), com `price_source = 'brapi'`, que tenham posição atual `quantity > 0` em `positions_daily` (não gasta cota com ativo já vendido/zerado!).
- **Execução estritamente sequencial** (1 ticker por vez, pausa curta de 250 ms entre chamadas, respeitando o limite de 1 req simultânea).
- **Backfill inteligente:** se o ativo ainda não tem nenhum registro em `prices`, pede `range=3mo&interval=1d` (1 requisição só traz até 3 meses de histórico + preço atual!); nas execuções seguintes, pede `range=5d&interval=1d`.
- **Reserva de cota:** lê `settings` chave `brapi_monthly_reserve` (padrão `200`).
  - No job agendado (`force = false`): antes de cada chamada, se `api_quota.remaining <= reserve`, interrompe o lote com aviso em `job_runs` (*"Reserva mensal atingida"*).
  - No botão "Atualizar agora" (`POST /quotes/refresh`, `force = true` com confirmação quando abaixo da reserva): executa sob demanda e exibe na resposta quantas requisições restam no ciclo.
- **Fallback em falha:**
  - `NotFound` / `Http` / `Decode` / `RateLimited` após retry → grava no array `failed_symbols` de `job_runs.stats`, mantém o último preço conhecido e **segue para o próximo ativo**.
  - `Unauthorized` / `QuotaExceeded` → encerra o lote imediatamente, grava `error` em `job_runs` (job termina sem loop infinito de retries).
- **Agendamento (`src/console/mod.rs`):** `SyncBrapiQuotes { force: false }` em dias úteis (seg–sex) às **08:30** (`America/Sao_Paulo`). Com 15–20 ativos em carteira = ~330–440 req/mês (sobram ~560–670 req/mês para "Atualizar agora" e índices).

- [ ] **Step 1: Testes** em `tests/brapi_sync.rs` (com `BrapiClient` apontando para servidor mock local):
  - `syncs_only_held_brapi_assets_and_records_quota` — ignora ativo vendido (`qty == 0`) e ativo `price_source = coingecko`; grava `prices`, `intraday_quotes` e `api_quota`.
  - `first_sync_requests_3mo_and_subsequent_requests_5d` — verifica parâmetro `range` enviado ao mock.
  - `one_failing_ticker_is_logged_and_remaining_tickers_succeed` — 1º ticker retorna `500`/`404`, 2º retorna `200` → 2º é gravado e `job_runs` registra a falha parcial.
  - `scheduled_sync_stops_when_monthly_reserve_reached` — com `remaining = 200` e `reserve = 200`, `force = false` não consome cota.
  - `manual_refresh_route_dispatches_job` — `POST /quotes/refresh` com `queue::fake()` despacha `SyncBrapiQuotes`.
- [ ] **Step 2:** `cargo test --test brapi_sync` → FAIL.
- [ ] **Step 3:** implementar `services/quotes/brapi.rs`, `jobs/sync_brapi_quotes.rs`, `handlers/quotes.rs`, rota e agendamento.
- [ ] **Step 4:** `cargo test --test brapi_sync` → PASS.
- [ ] **Step 5:** commit `feat: sincronização agendada de cotações B3 via brapi.dev com controle de cota`.

---

### Task 4: Cotações de cripto (CoinGecko Demo) e conversão USD→BRL

**Files:**
- Create: `crates/providers/src/coingecko.rs`, `crates/providers/tests/coingecko.rs`, `src/services/quotes/coingecko.rs`, `src/jobs/sync_coingecko_quotes.rs`
- Modify: `crates/providers/src/lib.rs`, `src/config/services.rs` (seção `CoinGecko { api_key, base_url }`), `src/console/mod.rs`, `src/jobs/mod.rs`
- Test: `crates/providers/tests/coingecko.rs`, `tests/coingecko_sync.rs`

**Detalhes da API verificados:**
- Header `x-cg-demo-api-key: <COINGECKO_API_KEY>`, base `https://api.coingecko.com/api/v3`.
- Mapeamento símbolo → ID CoinGecko em `crates/providers/src/coingecko.rs` (tabela padrão: `BTC` → `bitcoin`, `ETH` → `ethereum`, `USDT` → `tether`, `USDC` → `usd-coin`, `SOL` → `solana`, sobrescrevível via `settings` JSON `coingecko_ids`).
- **Cotação atual (1 chamada para todas as criptos juntas):** `GET /api/v3/simple/price?ids=bitcoin,tether&vs_currencies=brl,usd&include_last_updated_at=true` → grava preço em `BRL` em `intraday_quotes` e fechamento do dia em `prices` (`source = coingecko`).
- **Backfill diário (1 chamada por cripto sem histórico):** `GET /api/v3/coins/{id}/market_chart?vs_currency=brl&days=365` (limite máximo do plano Demo = 365 dias, 1 ponto/dia).
- **Custo mensal:** ~30 chamadas/mês (1×/dia às 08:35 America/Sao_Paulo) frente ao limite de **10.000/mês** (0,3% da cota).
- **Dólar (`USD`):** se o usuário tiver ativo `USD` (`AssetClass::Currency`), consultar `tether` em `brl` como proxy ou adicionar `fx_rates` via BCB PTAX (`olinda.bcb.gov.br`, gratuito e sem chave) — ver dúvida #2 ao final.

- [ ] **Step 1: Testes** (`crates/providers/tests/coingecko.rs` e `tests/coingecko_sync.rs`):
  - `sends_demo_api_key_header_and_parses_brl_usd_prices`
  - `backfills_up_to_365_days_from_market_chart`
  - `handles_429_and_unknown_symbol_without_aborting_other_assets`
- [ ] **Step 2–4:** FAIL → implementar → PASS.
- [ ] **Step 5:** commit `feat: cotações de cripto via CoinGecko Demo API`.

---

### Task 5: OKX API v5 — cliente somente leitura, importação idempotente e conciliação

> **GATE antes de codar:** conforme `docs/superpowers/specs/2026-12-14-patrimonio-design.md` §12a-2, confirmar o **"sim" explícito** do usuário para cadastrar uma chave de API somente leitura da OKX (com IP whitelist na VM) como Podman secret.

**Files:**
- Create: `crates/providers/src/okx.rs`, `crates/providers/tests/okx.rs`, `src/services/okx_sync.rs`, `src/jobs/sync_okx.rs`, `src/http/handlers/okx.rs`
- Modify: `crates/providers/src/lib.rs`, `src/config/services.rs` (`Okx { api_key, secret_key, passphrase, base_url }`), `src/routes/web.rs`, `src/console/mod.rs`, `deploy/quadlet/patrimonio-{web,worker,scheduler}.container`
- Test: `crates/providers/tests/okx.rs`, `tests/okx_sync.rs`

**Segurança e endpoints (estritamente somente leitura):**
- Assinatura em `crates/providers/src/okx.rs`:
  - `timestamp = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ")`
  - `prehash = format!("{timestamp}{method}{request_path}{body}")` (`method` é **sempre `"GET"`** neste cliente!)
  - `sign = BASE64(HMAC-SHA256(secret_key, prehash))`
  - Headers: `OK-ACCESS-KEY`, `OK-ACCESS-SIGN`, `OK-ACCESS-TIMESTAMP`, `OK-ACCESS-PASSPHRASE`.
- **Trava obrigatória (`verify_read_only()`):** chama `GET /api/v5/account/config`, lê `data[0].perm`. Se o conjunto de permissões separadas por vírgula contiver qualquer valor diferente de `"read_only"` (ex.: `"trade"` ou `"withdraw"`), retorna `Err(OkxError::UnsafeKeyPermissions(perm))` e **aborta imediatamente** antes de consultar qualquer outro endpoint.
- **Endpoints de saldo (para conciliação, nunca gravação automática):**
  - `GET /api/v5/account/balance` (trading)
  - `GET /api/v5/asset/balances` (funding)
  - `GET /api/v5/finance/savings/balance` (Simple Earn)
  - `GET /api/v5/asset/asset-valuation` (avaliação consolidada)
- **Endpoints de histórico (importação idempotente, janela até 3 meses):**
  - `GET /api/v5/trade/fills-history` (trades spot BTC-USDT / BTC-USD: `tradeId`, `instId`, `side`, `fillPx`, `fillSz`, `fee`, `feeCcy`, `ts`)
  - `GET /api/v5/asset/deposit-history` (`depId`, `ccy`, `amt`, `state`, `ts` — só `state == "2"` concluído)
  - `GET /api/v5/asset/withdrawal-history` (`wdId`, `ccy`, `amt`, `fee`, `state`, `ts` — só `state == "2"` concluído)
  - `GET /api/v5/account/bills` + `GET /api/v5/account/bills-archive` (ajustes/rendimentos/taxas não cobertos por fills)
- **Mapeamento para `transactions` e idempotência:**
  - `origin = Origin::Api` (já existe em `src/models/origin.rs`).
  - `import_key_hash = SHA-256("okx:" + account_id + ":" + tipo + ":" + external_id)` (ex.: `tradeId`, `depId`, `wdId`, `billId`).
  - Respeita `locked_fields`, não recria lançamento excluído à mão (`deleted_at IS NOT NULL`) e dispara `RecalculatePositions` por ativo afetado — reaproveitando exatamente a disciplina da importação B3.
  - Histórico anterior a 3 meses: o usuário informa `initial_balance` na data de corte (ou importa CSV da OKX futuramente).
- **Conciliação:** compara `saldo da API (trading + funding + earn)` com a posição/saldo calculado no sistema por moeda (`BTC`, `USDT`, `USD`) e devolve divergências como **sugestão** de `balance_adjustment`/`position_adjustment` — nunca aplica sozinho.
- **Rate limit:** respeita 1 req/2s no `asset-valuation` e ≤ 5 req/2s em `fills-history`/`bills-archive` (erro OKX `code == "50011"` aciona backoff exponencial).

- [ ] **Step 1: Testes** (`crates/providers/tests/okx.rs` e `tests/okx_sync.rs`):
  - `signs_get_request_with_known_hmac_vector` — valida `OK-ACCESS-SIGN` contra vetor conhecido da doc OKX.
  - `rejects_api_key_with_trade_or_withdraw_permission` — `perm: "read_only,trade"` e `perm: "read_only,withdraw"` retornam `Err(UnsafeKeyPermissions)` e não chamam `/balance` nem `/fills-history`.
  - `accepts_strict_read_only_key_and_imports_fills_idempotently` — rodar duas vezes importa 1× só, mantém `origin = api`, preserva campos em `locked_fields` e recalcula PM do `BTC`.
  - `reconciliation_reports_balance_difference_without_modifying_ledger` — saldo OKX ≠ calculado → relatório de divergência sem criar lançamento automático.
  - `missing_okx_secrets_skips_scheduled_job_cleanly` — sem chave configurada, job não falha nem polui alertas.
- [ ] **Step 2–4:** FAIL → implementar → PASS.
- [ ] **Step 5:** commit `feat: integração OKX v5 somente leitura com conciliação`.

---

### Task 6: Rede WireGuard (VM Oracle ⇄ `serverlocal`) e stack Firecrawl + SearXNG no notebook

**Files:**
- Create:
  - `deploy/wireguard/vm-wg0.conf.example`
  - `deploy/wireguard/notebook-wg0.conf.example`
  - `deploy/notebook/docker-compose.yml`
  - `deploy/notebook/.env.example`
  - `deploy/notebook/searxng/settings.yml.example`
- Modify: `README.md` (nova seção: "Túnel WireGuard e Firecrawl no notebook `serverlocal`")

**Topologia WireGuard (`10.77.0.0/24`, UDP `51820` já aberta na Security List da OCI):**
- **VM Oracle (`10.77.0.1/24`, Oracle Linux 9 UEK):**
  - `sudo dnf install -y wireguard-tools` (módulo kernel já vem no UEK).
  - `deploy/wireguard/vm-wg0.conf.example`: `Address = 10.77.0.1/24`, `ListenPort = 51820`, `[Peer]` com `AllowedIPs = 10.77.0.2/32` (sem `Endpoint` fixo: notebook atrás de NAT/CGNAT disca para a VM).
  - `firewalld`: abre `51820/udp` na zona pública; adiciona interface `wg0` à zona `drop` (`firewall-cmd --permanent --zone=drop --add-interface=wg0`). Consequência: o notebook consegue fazer handshake e responder conexões abertas pela VM (`ESTABLISHED,RELATED`), mas **não consegue iniciar conexão para nenhuma porta da VM** (SSH, Caddy, app, banco).
- **Notebook `serverlocal` (`10.77.0.2/24`, Debian 13, Wi-Fi, sem bateria):**
  - `sudo apt install -y wireguard-tools`.
  - `deploy/wireguard/notebook-wg0.conf.example`: `Address = 10.77.0.2/24`, `[Peer]` com `Endpoint = <IP_PUBLICO_VM>:51820`, `AllowedIPs = 10.77.0.1/32`, `PersistentKeepalive = 25`.
  - Firewall no notebook (`ufw`/`nftables`): aceita TCP `3002` em `wg0` apenas de `10.77.0.1`; nega o resto em `wg0`.
  - Drop-in systemd em `docker.service` (`After=wg-quick@wg0.service`, `Wants=wg-quick@wg0.service`) + `net.ipv4.ip_nonlocal_bind=1` (ou `restart: unless-stopped`) para que, após queda de energia (sem bateria), o bind em `10.77.0.2:3002` suba sem erro mesmo se o Wi-Fi demorar para conectar.
  - **Regra de segurança da troca (`docs/decisions.md:161`):** só desativar o Tailscale do notebook depois de confirmar `ping -c 3 10.77.0.2` e `curl http://10.77.0.2:3002/test` a partir da VM!

**Docker Compose mínimo no notebook (`deploy/notebook/docker-compose.yml` — teto ≤ 3,8 GiB de 5,7 GiB RAM, sem AVX2):**
Todas as imagens em versão/digest fixo (preenchidos e testados no notebook na execução da Task; nunca `:latest`):

| Serviço | Imagem (fixar tag/digest) | Memória máx. | Rede / Porta | Notas para 5,7 GiB e i5 sem AVX2 |
|---|---|---|---|---|
| `api` | `ghcr.io/firecrawl/firecrawl:<tag>` | `1024M` | `10.77.0.2:3002:3002` | `USE_DB_AUTHENTICATION=false`, `NUM_WORKERS_PER_QUEUE=1`, `CRAWL_CONCURRENT_REQUESTS=2`, `MAX_CONCURRENT_JOBS=2`, `SEARXNG_ENDPOINT=http://searxng:8080` |
| `playwright-service` | `ghcr.io/firecrawl/playwright-service:<tag>` | `1536M` | só rede `firecrawl` | `MAX_CONCURRENT_PAGES=2`, `shm_size: 512m` |
| `nuq-postgres` | `ghcr.io/firecrawl/nuq-postgres:<tag>` | `384M` | só rede `firecrawl` | Fila NuQ do Firecrawl |
| `rabbitmq` | `rabbitmq:3.13-alpine` | `384M` | só rede `firecrawl` | Sem plugin `-management` (economiza RAM) |
| `redis` | `redis:8-alpine` | `192M` | só rede `firecrawl` | `--maxmemory 128mb --maxmemory-policy allkeys-lru` |
| `searxng` | `ghcr.io/searxng/searxng:<tag>` | `256M` | só rede `firecrawl` | **Sem porta publicada**; `settings.yml` com `formats: [html, json]` e `limiter: false` |
| **Total teto** | | **3.776 MiB (~3,7 GiB)** | | Folga de ~2 GiB para Debian 13 + cache |

- [ ] **Step 1:** escrever os arquivos de exemplo de WireGuard, `deploy/notebook/docker-compose.yml`, `.env.example`, `searxng/settings.yml.example` e a seção passo a passo no `README.md` (incluindo verificação de `docker compose config`, teste de isolamento no `wg0`, e critério para desligar o Tailscale).
- [ ] **Step 2:** validar sintaxe com `docker compose -f deploy/notebook/docker-compose.yml --env-file deploy/notebook/.env.example config` (sem subir containers) e conferir que nenhuma porta é publicada em `0.0.0.0` nem fora de `10.77.0.2:3002`.
- [ ] **Step 3:** teste real no notebook + VM (ação assistida com o usuário): `wg show` mostra handshake ativo; da VM `curl -sf http://10.77.0.2:3002/v2/scrape ...` retorna Markdown; do notebook `curl -m 3 http://10.77.0.1:8090/up` dá timeout/drop.
- [ ] **Step 4:** commit `chore(deploy): WireGuard e compose do Firecrawl + SearXNG para o notebook`.

---

### Task 7: Cliente Firecrawl, usos concretos de notícias/RI e tela de Status

**Files:**
- Create:
  - `crates/providers/src/firecrawl.rs`, `crates/providers/tests/firecrawl.rs`
  - `database/migrations/2026_12_15_100400_create_news_tables.rs`
  - `src/models/news.rs`
  - `src/services/news_sync.rs`
  - `src/jobs/sync_news.rs`
  - `src/http/handlers/news.rs`, `src/http/handlers/status.rs`
  - `resources/js/pages/News/Index.vue`, `resources/js/pages/Status/Index.vue`
- Modify: `crates/providers/src/lib.rs`, `src/config/services.rs` (`Firecrawl { base_url }`), `src/routes/web.rs`, `src/console/mod.rs`, `resources/js/layouts/AppLayout.vue`
- Test: `crates/providers/tests/firecrawl.rs`, `tests/news_sync.rs`, `tests/status.rs`

**Usos concretos e baratos do Firecrawl + SearXNG no Patrimônio (sem LLM, sem contorno de bloqueio):**
1. **Monitoramento de notícias e fatos relevantes dos ativos em carteira (`POST /v2/search` via SearXNG):**
   - Para cada ativo com `quantity > 0` (máx. 1 busca por ativo por rodada, sequencial, `limit: 3`, `scrapeOptions: { formats: [{ type: "markdown" }], onlyMainContent: true }`), consulta termos objetivos (ex.: `"{symbol}" (dividendo OR "fato relevante" OR balanço OR rendimento)`).
   - Extrai título, URL, data (quando presente), Markdown limpo e gera **resumo extrativo** em Rust (lead + 2 primeiros parágrafos, truncado em ~400 caracteres — custo zero de LLM/GPU).
   - Deduplica por `content_hash = SHA-256(normalized_url)` em `news_items`.
2. **Leitura de páginas públicas de RI e informes de FIIs cadastradas pelo usuário (`POST /v2/scrape`):**
   - O usuário pode cadastrar URLs em `news_sources` (ex.: página de comunicados/RI de uma ação ou página pública de relatórios de um FII da carteira), com `min_interval_hours` (padrão 12 h).
   - O job faz `POST /v2/scrape` (`onlyMainContent: true`, `formats: [{ type: "markdown" }]`), guarda snapshot Markdown quando o conteúdo mudar (`content_hash`) e registra `last_ok_at` / `last_error` na fonte.
3. **Resiliência e transparência (`Status/Index.vue`):**
   - Timeout de conexão curto (**4 s**) e timeout de leitura (**45 s** por scrape): se `serverlocal` estiver desligado ou sem Wi-Fi, o job detecta em 4 s, grava `"notebook Firecrawl indisponível"` em `job_runs` (sem marcar erro crítico de infraestrutura que cause retry infinito) e encerra limpo.
   - Tela `/status` exibe: últimos `job_runs` (cotações, OKX, notícias, recálculo), consumo de cota `api_quota` (brapi: usadas/restantes/reserva) e estado da última conexão com o Firecrawl no notebook.
   - Agendamento: `SyncNews` às **07:00** e **18:00** (`America/Sao_Paulo`), além de botão manual em `/news`.

- [ ] **Step 1: Testes** (`crates/providers/tests/firecrawl.rs`, `tests/news_sync.rs`, `tests/status.rs`):
  - `scrape_extracts_markdown_and_builds_extractive_summary`
  - `search_deduplicates_news_items_by_content_hash`
  - `unreachable_firecrawl_records_graceful_status_in_job_runs` — mock fechado/porta recusada → job termina sem erro fatal e grava aviso em `job_runs`.
  - `status_page_renders_quotas_and_recent_job_runs` — `GET /status` retorna Inertia `Status/Index` com `quotas` e `runs`.
- [ ] **Step 2–4:** FAIL → implementar → PASS.
- [ ] **Step 5:** commit `feat: notícias e RI via Firecrawl/SearXNG com tela de status`.

---

### Task 8 (Opcional / Modular nesta fase): Servidor MCP somente leitura (`patrimonio-mcp`)

> **Avaliação de pertinência na Fase 2:** na spec (§11), o MCP está previsto para a Fase 6, mas ao fim da Task 7 o banco já concentra posições, PM, saldos, lançamentos, cotações/histórico (B3 + cripto + OKX) e notícias — tudo o que dá utilidade real ao Claude Code. Como é um binário separado e pequeno (~300 linhas com `rmcp` v3), pode fechar a Fase 2 sem risco para o app principal **ou** ser adiado para a Fase 6 conforme decisão do usuário (ver dúvida #1).

**Files:**
- Create:
  - `crates/mcp/Cargo.toml`, `crates/mcp/src/main.rs`, `crates/mcp/src/tools.rs`, `crates/mcp/src/auth.rs`
  - `deploy/postgres/init-ro.sql` (cria role `patrimonio_ro` com `GRANT SELECT` apenas em `institutions`, `accounts`, `assets`, `transactions`, `positions_daily`, `realized_gains`, `prices`, `intraday_quotes`, `b3_position_snapshots`, `news_items`, `api_quota`, `job_runs`; **sem** `sessions`, `users` ou escrita)
  - `deploy/quadlet/patrimonio-mcp.container` (`MemoryMax=96M`, `CPUQuota=25%`, `PublishPort=127.0.0.1:8091:8091`, **somente** `Network=patrimonio-internal.network`, sem rede `egress`)
- Modify: `Cargo.toml` (workspace += `"crates/mcp"`), `Containerfile` (alvo opcional ou segundo binário `patrimonio-mcp`), `deploy/caddy/patrimonio.caddy` (rota `patrimonio.higorlino.dev/mcp*` sem Authelia, apontando para `127.0.0.1:8091`, com limite de taxa), `.github/workflows/ci.yml`
- Test: `crates/mcp/tests/readonly_and_auth.rs`

**Ferramentas MCP iniciais (todas somente leitura):**
- `portfolio_summary` — patrimônio total, custo, resultado (R$ e %), ativos sem preço e saldo em dinheiro das contas.
- `portfolio_holdings` — lista de ativos com contas, quantidade, PM, custo, último preço, data e resultado.
- `asset_detail(symbol)` — histórico recente de preços (`prices`), últimos lançamentos e notícias (`news_items`) do ativo.
- `recent_transactions(limit, symbol?, account?)` — consulta paginada de lançamentos não excluídos.
- `system_status` — último status dos jobs (`job_runs`) e cota restante (`api_quota`).

**Segurança:**
- Middleware Axum exige `Authorization: Bearer <token>` comparado em tempo constante via `Sha256::digest` + `subtle::ConstantTimeEq` contra o segredo `MCP_BEARER_TOKEN` (Podman secret `patrimonio-mcp-token`).
- Conexão Postgres usa exclusivamente `DATABASE_RO_URL` com role `patrimonio_ro` + `SET default_transaction_read_only = on`.

- [ ] **Step 1: Testes** em `crates/mcp/tests/readonly_and_auth.rs`:
  - `missing_or_wrong_bearer_returns_401`
  - `valid_bearer_lists_and_calls_portfolio_tools`
  - `readonly_role_rejects_write_and_cannot_read_sessions`
- [ ] **Step 2–4:** FAIL → implementar → PASS.
- [ ] **Step 5:** commit `feat(mcp): servidor MCP somente leitura com rmcp e role patrimonio_ro`.

---

## Pendências do usuário (tokens, chaves e ações antes da execução)

Nenhum item abaixo gera cobrança:

1. **brapi.dev (para Task 3):** criar conta no plano gratuito em https://brapi.dev/dashboard, gerar o token de API e guardar no cofre local (em produção vira Podman secret `patrimonio-brapi-token`; em dev vai no `.env` como `BRAPI_TOKEN`).
2. **CoinGecko Demo (para Task 4):** criar conta gratuita em https://www.coingecko.com/en/developers/dashboard, gerar uma chave **Demo API** (`x-cg-demo-api-key`) e guardar como `COINGECKO_API_KEY` (em produção: Podman secret `patrimonio-coingecko-key`).
3. **OKX API v5 (para Task 5 — somente após seu "sim" explícito):**
   - Criar API Key v5 na OKX com permissão **exclusivamente `Read`** (desmarcar `Trade` e `Withdraw`).
   - Restringir a chave por **IP Whitelist** ao IPv4 público fixo da VM Oracle.
   - Guardar `API Key`, `Secret Key` e `Passphrase` como Podman secrets (`patrimonio-okx-api-key`, `patrimonio-okx-secret-key`, `patrimonio-okx-passphrase`).
4. **WireGuard + Notebook `serverlocal` (para Task 6):**
   - Confirmar acesso SSH à VM Oracle (Linux 9) e ao notebook `serverlocal` (Debian 13) para gerar os pares de chaves `wg genkey` diretamente em cada máquina (chaves privadas nunca entram no Git).
   - Manter o Tailscale ligado no notebook até validar o ping e o Firecrawl pelo túnel `10.77.0.2:3002`.
5. **MCP (se executar Task 8 nesta fase):** gerar token aleatório (`openssl rand -hex 32`) como Podman secret `patrimonio-mcp-token` e cadastrar a URL `https://patrimonio.higorlino.dev/mcp` com header `Authorization: Bearer ...` no Claude Code.

---

## Dúvidas em aberto que precisam de resposta do usuário

1. **OKX com chave API somente leitura:** a spec (§12a-2) registrou pendência porque a regra inicial dizia "nunca logar em corretora com credenciais do usuário". Você confirma o **"sim" explícito** para usar chave OKX **só Read + IP Whitelist** na Fase 2?
2. **Dólar (`USD`) na OKX — conversão para BRL:** prefere cotar o dólar via **BCB PTAX** (oficial do Banco Central, gratuito e sem chave, útil depois para IR) ou usar **CoinGecko (`tether`/USD em BRL)** na Fase 2 e deixar BCB SGS/Olinda (CDI + PTAX + Selic + IPCA) juntos na etapa de renda fixa/caixinhas?
3. **Frequência do brapi.dev:** 1 rodada diária em dias úteis às **08:30** (~330–440 req/mês para 15–20 ativos, sobrando ~600 req/mês para "Atualizar agora") está boa, ou prefere também uma rodada às **18:30** (fechamento no mesmo dia, ~660–880 req/mês)?
4. **Escopo do servidor MCP (Task 8):** prefere entregar o MCP mínimo somente leitura já no fechamento da **Fase 2** (para consultar carteira, cotações e notícias no Claude Code imediatamente) ou manter o MCP na **Fase 6** como na spec original? (E confirmar se o Duet aceita header estático `Authorization: Bearer` ou exige OAuth.)
5. **Sub-rede do WireGuard:** `docs/decisions.md:160` citou `10.8.0.2` como exemplo e a spec §4 usa `10.77.0.1` (VM) ⇄ `10.77.0.2` (notebook). Confirma padronizar em **`10.77.0.0/24`** (evita colisão com VPNs comuns em `10.8.0.0/24`)?

## Decisões do usuário (14/12/2026, 22:32)

- OKX: chave **somente leitura** confirmada; o app recusa chave sem `perm == read_only`.
- Conversão USD→BRL: **PTAX do Banco Central**.
- brapi: **uma vez por dia** (08:30, horário de São Paulo).
- Servidor MCP (Task 8): **incluir** nesta fase.
- Sub-rede WireGuard: **10.77.0.0/24** (VM 10.77.0.1, notebook 10.77.0.2); não colide com a LAN de casa 192.168.100.0/24.
