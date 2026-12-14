# Fase 1 — Modelo de dados, importação B3, lançamentos e preço médio — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Sistema rodando no servidor (atrás do Authelia) com cadastro de instituições/contas/ativos, lançamentos editáveis com auditoria, importação idempotente das planilhas da B3 com prévia e fila de revisão, e preço médio/lucro realizado pela regra da Receita.

**Architecture:** Regras de negócio puras em crates sem IO (`crates/domain`, `crates/importers`), testáveis sem banco. O app Laravel for Rust (raiz do repo) só orquestra: rotas, models, jobs, páginas Inertia/Vue. Uma imagem roda `web`, `worker` e `scheduler`.

**Tech Stack:** Rust (edition 2024), `laravel-rust = "=0.3.0"`, `rust_decimal`, `calamine`, `sha2`, `rust_xlsxwriter`; PostgreSQL 18; Redis 8; Vue 3 + TypeScript + Inertia v3 (adaptador Vue) + Vite + Tailwind 4; AG Grid Community; Podman Quadlet; GitHub Actions `ubuntu-24.04-arm` → GHCR.

**Spec:** `docs/superpowers/specs/2026-12-14-patrimonio-design.md`

## Global Constraints

- `laravel-rust` fixado em `=0.3.0` no `Cargo.toml` e no `Cargo.lock` commitado. MSRV do app: Rust 1.99.
- Dinheiro em `rust_decimal::Decimal` / `numeric(20,8)`; quantidades `numeric(28,10)`. **Nunca `f64` para dinheiro.**
- Datas de negócio `date` em America/Sao_Paulo; timestamps `timestamptz`.
- Toda tabela editável tem `origin`, `manually_edited`, `locked_fields text[]`, `deleted_at`. Importação **nunca** altera campo listado em `locked_fields`.
- Linha de importação não reconhecida vai para a fila de revisão; nada é descartado em silêncio.
- Identificadores de código e valores de enum no banco em inglês (`buy`, `sell`, `dividend`…); textos de interface em pt-BR (R$ 1.234,56 · 12,3% · dd/mm/aaaa). Registrar em `docs/decisions.md`.
- Repo público: nenhum segredo, `.env`, planilha real ou dump no Git. Fixtures são fictícias e geradas em código.
- Nada pode usar o nome/porta do container `portfolio` (127.0.0.1:8080). Portas: web `127.0.0.1:8090`, Authelia `127.0.0.1:9091`.
- Visual: sem roxo/violeta, gradiente, glow, sombra pesada, glassmorphism, emoji como ícone; bordas 1px; números `tabular-nums` à direita; variação com sinal +/−.
- Código didático: o usuário é dev Laravel PHP aprendendo Laravel for Rust. Módulos pequenos com uma responsabilidade; quando houver equivalente direto no Laravel PHP, um comentário de uma linha apontando (ex.: `// equivalente a FormRequest no Laravel PHP`).

## Review Focus

- Reimportar o **mesmo arquivo** duas vezes → segunda prévia mostra 100% `duplicate`, confirmar não cria nada. (Task 8)
- Duas linhas **idênticas legítimas** no mesmo dia (duas compras iguais) → viram dois lançamentos, não um. (Task 2)
- Reimportar linha cujo lançamento foi **editado à mão** → campos travados preservados, linha marcada `manual_conflict`. (Task 8)
- **Venda maior que a posição** (planilha incompleta) → não quebra o recálculo; vira erro visível no ativo. (Task 1, Task 7)
- Planilha com **cabeçalho em outra ordem / coluna extra / "-" em preço** → ainda é lida corretamente. (Task 2, Task 3)

---

## File Structure

```
Cargo.toml                         # workspace: ".", "crates/domain", "crates/importers"
crates/domain/src/
  lib.rs
  ledger/mod.rs                    # re-exports
  ledger/event.rs                  # LedgerEvent
  ledger/position.rs               # Position + apply()
  ledger/realized.rs               # RealizedGain
crates/importers/src/
  lib.rs
  xlsx.rs                          # abrir planilha, achar cabeçalho por nome, ler células
  normalize.rs                     # "R$ 1.234,56" / "-" / "dd/mm/aaaa" → tipos
  b3/mod.rs
  b3/movement.rs                   # Movimentação → Vec<ParsedRow<MovementRow>>
  b3/movement_kind.rs              # "Transferência - Liquidação" → MovementKind
  b3/position.rs                   # Posição (4 abas) → Vec<PositionRow>
  hash.rs                          # key_hash / content_hash / ocorrência
src/ (app gerado pelo `laravel new`, nomes exatos confirmados na Task 4)
  models/…  http/controllers/…  jobs/recalculate_positions.rs  services/import/…
  http/middleware/trusted_proxy_auth.rs
database/migrations/…
resources/js/  app.ts  pages/*.vue  components/grid/*.vue  lib/format.ts
deploy/quadlet/  patrimonio-*.{container,network,volume}
deploy/shared/auth/  auth-authelia.container  configuration.yml.example  users.yml.example
deploy/caddy/patrimonio.caddy
deploy/postgres/postgresql.conf
Containerfile  .github/workflows/build.yml  .env.example  .gitignore
README.md  docs/decisions.md
```

---

### Task 0: Ambiente local (ação do usuário)

O Fedora tem Rust 1.95; o framework exige 1.99. Sem Podman e sem CLI do Laravel.

- [ ] **Step 1:** usuário instala: `curl --proto '=https' -sSf https://sh.rustup.rs | sh` (toolchain stable ≥ 1.99), `sudo dnf install -y podman`, CLI `curl -fsSL https://laravel.com/install.sh | sh`.
- [ ] **Step 2:** verificar: `rustc --version` ≥ 1.99, `podman --version`, `laravel --version`.
- [ ] **Step 3:** Postgres e Redis de desenvolvimento: `podman run -d --name patrimonio-dev-db -e POSTGRES_PASSWORD=dev -p 127.0.0.1:55432:5432 docker.io/library/postgres:18-alpine` e `podman run -d --name patrimonio-dev-redis -p 127.0.0.1:56379:6379 docker.io/library/redis:8-alpine`.

Tasks 1–3 rodam já com Rust 1.95 (não dependem do framework).

---

### Task 1: Crate `domain` — posição, preço médio e lucro realizado

**Files:**
- Create: `Cargo.toml` (workspace), `crates/domain/Cargo.toml`, `crates/domain/src/lib.rs`, `crates/domain/src/ledger/{mod,event,position,realized}.rs`
- Test: `crates/domain/tests/average_price.rs`

**Interfaces:**
- Produces:
  ```rust
  pub enum LedgerEvent {
      Buy { qty: Decimal, unit_price: Decimal, fees: Decimal },
      Sell { qty: Decimal, unit_price: Decimal, fees: Decimal },
      Split { factor: Decimal },          // desdobramento 1:2 → factor 2
      ReverseSplit { factor: Decimal },   // grupamento 10:1 → factor 0.1
      Bonus { qty: Decimal, unit_cost: Decimal },
      SetPosition { qty: Decimal, avg_price: Decimal }, // saldo_inicial e ajuste_posicao
  }
  pub struct Position { pub qty: Decimal, pub total_cost: Decimal }
  impl Position { pub fn avg_price(&self) -> Decimal /* 0 se qty == 0 */ }
  pub struct RealizedGain { pub qty: Decimal, pub net_proceeds: Decimal, pub cost: Decimal, pub result: Decimal }
  pub enum LedgerError { SellExceedsPosition { held: Decimal, sold: Decimal }, NonPositive(&'static str) }
  pub fn apply(pos: &Position, ev: &LedgerEvent) -> Result<(Position, Option<RealizedGain>), LedgerError>
  ```

- [ ] **Step 1: Testes com valores conhecidos** em `crates/domain/tests/average_price.rs`:

```rust
// compra 100 @ 10,00 + custos 5,00 → PM 10,05
// compra 50 @ 13,00 + custos 2,50 → custo 1.657,50 / 150 = PM 11,05
#[test] fn buy_includes_fees_in_weighted_average() { /* assert avg == dec!(11.05) */ }
// venda 60 @ 15,00 − custos 3,00 → receita 897,00; custo 663,00; resultado 234,00; qtd 90; PM continua 11,05
#[test] fn sell_keeps_average_and_realizes_gain() {}
// após a venda: desdobramento fator 2 → qtd 180, PM 5,525, custo total inalterado 994,50
#[test] fn split_scales_qty_and_price_keeping_total_cost() {}
// grupamento fator 0,1 sobre 180 @ 5,525 → qtd 18, PM 55,25
#[test] fn reverse_split() {}
// bonificação 18 ações a custo 4,00 sobre 180 @ 5,525 → custo 1.066,50 / 198
#[test] fn bonus_adds_qty_at_attributed_cost() { /* avg == dec!(1066.50) / dec!(198) */ }
// venda de 200 tendo 90 → Err(SellExceedsPosition { held: 90, sold: 200 })
#[test] fn sell_more_than_held_is_error() {}
// SetPosition { qty: 10, avg_price: 20 } → total_cost 200, sem RealizedGain
#[test] fn set_position_overrides() {}
// vender tudo → qty 0, total_cost 0, avg_price() == 0
#[test] fn selling_everything_zeroes_position() {}
```

- [ ] **Step 2:** `cargo test -p domain` → FAIL (não compila).
- [ ] **Step 3:** implementar `apply`. Custo da venda = `qty_vendida × PM atual` (PM não muda); `result = qty × unit_price − fees − cost`. Qtd/preço ≤ 0 em Buy/Sell → `NonPositive`.
- [ ] **Step 4:** `cargo test -p domain` → PASS.
- [ ] **Step 5:** commit `feat(domain): preço médio e lucro realizado pela regra da Receita`.

---

### Task 2: Importador da Movimentação B3

**Files:**
- Create: `crates/importers/{Cargo.toml,src/lib.rs,src/xlsx.rs,src/normalize.rs,src/hash.rs,src/b3/mod.rs,src/b3/movement.rs,src/b3/movement_kind.rs}`
- Test: `crates/importers/tests/b3_movement.rs`, `crates/importers/tests/support/mod.rs` (gera xlsx fictício com `rust_xlsxwriter` em dev-dependency)

**Interfaces:**
- Produces:
  ```rust
  pub enum Direction { In, Out }                       // "Credito"/"Debito"
  pub enum MovementKind { Settlement, Dividend, Jcp, FiiIncome, Split, ReverseSplit, Bonus, Unknown(String) }
  pub struct MovementRow {
      pub direction: Direction, pub date: NaiveDate, pub kind: MovementKind,
      pub raw_kind: String, pub ticker: Option<String>, pub product: String,
      pub qty: Option<Decimal>, pub unit_price: Option<Decimal>, pub amount: Option<Decimal>,
  }
  pub struct ParsedRow<T> { pub line: usize, pub key_hash: String, pub content_hash: String, pub raw: BTreeMap<String,String>, pub result: Result<T, RowError> }
  pub fn parse_movements(bytes: &[u8]) -> Result<Vec<ParsedRow<MovementRow>>, ImportError>
  pub fn normalize::decimal_br(s: &str) -> Result<Option<Decimal>, RowError>  // "1.234,56" → 1234.56; "-"/"" → None
  pub fn normalize::date_br(s: &str) -> Result<NaiveDate, RowError>          // "dd/mm/aaaa"; também célula de data do Excel
  ```
- Mapeamento (`movement_kind.rs`): "Transferência - Liquidação" → `Settlement` (Credito = compra, Debito = venda, resolvido no app); "Dividendo" → `Dividend`; "Juros Sobre Capital Próprio" → `Jcp`; "Rendimento" → `FiiIncome`; "Desdobro" → `Split`; "Grupamento" → `ReverseSplit`; "Bonificação em Ativos" → `Bonus`; qualquer outro → `Unknown(texto)`. Comparação sem acento/caixa.
- Ticker: prefixo de `Produto` antes de `" - "` (ex.: `"ABCD3 - EMPRESA FICTICIA S.A."` → `ABCD3`).
- Hash: `key_hash = sha256(data|movimentação|produto|entrada_saida|ocorrência)`; `content_hash = sha256(key|qtd|preço|valor)`. `ocorrência` = índice (1, 2…) entre linhas com a mesma chave base no arquivo, na ordem do arquivo.

- [ ] **Step 1: Testes**:
  - `parses_known_columns_in_any_order` — cabeçalho embaralhado + coluna extra "Instituição" → campos corretos.
  - `dash_means_missing_price` — `Preço unitário = "-"` → `unit_price == None`, linha OK.
  - `identical_rows_get_distinct_key_hashes` — duas compras idênticas → `key_hash` diferentes, mesmo conteúdo base.
  - `same_file_twice_yields_same_hashes` — determinismo.
  - `unknown_kind_is_kept_not_dropped` — "Leilão de Fração" → `MovementKind::Unknown("Leilão de Fração")`.
  - `bad_date_is_row_error_not_file_error` — linha com data inválida → `result = Err`, demais linhas OK.
  - `missing_required_column_is_file_error` — sem "Movimentação" → `Err(ImportError::MissingColumn("Movimentação"))`.
- [ ] **Step 2:** `cargo test -p importers` → FAIL.
- [ ] **Step 3:** implementar; `xlsx.rs` usa `calamine::open_workbook_auto_from_rs`, primeira aba, cabeçalho localizado por nome normalizado.
- [ ] **Step 4:** `cargo test -p importers` → PASS.
- [ ] **Step 5:** commit `feat(importers): leitura da Movimentação B3 com hash idempotente`.

---

### Task 3: Importador da Posição B3

**Files:**
- Create: `crates/importers/src/b3/position.rs`
- Test: `crates/importers/tests/b3_position.rs`

**Interfaces:**
- Produces:
  ```rust
  pub enum PositionSheet { Stocks, Etf, Funds, FixedIncome }   // abas Acoes, ETF, Fundo de Investimento, Renda Fixa
  pub struct PositionRow { pub sheet: PositionSheet, pub code: String, pub qty: Decimal, pub close_price: Option<Decimal>, pub market_value: Option<Decimal> }
  pub fn parse_positions(bytes: &[u8]) -> Result<Vec<ParsedRow<PositionRow>>, ImportError>
  ```
- Colunas: "Código de Negociação", "Quantidade", "Preço de Fechamento", "Valor Atualizado". Aba ausente = ignorada; linha de total (código vazio) = ignorada e contada em `skipped_totals`.

- [ ] **Step 1: Testes**: `reads_all_four_sheets`, `missing_sheet_is_fine`, `total_row_is_skipped`, `fixed_income_without_close_price`.
- [ ] **Step 2–4:** FAIL → implementar → PASS (`cargo test -p importers`).
- [ ] **Step 5:** commit `feat(importers): leitura da Posição B3`.

---

### Task 4: Spike — app Laravel for Rust com Vue (GATE)

**Files:** app gerado na raiz por `laravel new` (nome do pacote `patrimonio`), `resources/js/app.ts`, `resources/js/pages/Home.vue`, `resources/views/app.html`, `vite.config.ts`, `package.json`, `resources/css/app.css`, `docs/decisions.md`.

- [ ] **Step 1:** gerar o app num diretório temporário (`laravel new patrimonio --rust`), mover para a raiz sem sobrescrever `crates/` e `docs/`; adicionar `crates/*` ao workspace; fixar `laravel-rust = "=0.3.0"`.
- [ ] **Step 2:** trocar React por Vue: remover `react`, `@inertiajs/react`; adicionar `vue`, `@inertiajs/vue3` (v3), `@vitejs/plugin-vue`; `app.ts` com `createInertiaApp` resolvendo `./pages/**/*.vue`; ajustar o `vite(...)` do `app.html` para `app.ts` e `.vue`. SSR continua desligado.
- [ ] **Step 3:** teste do framework: `GET /` (rota temporária) responde 200 com componente Inertia `Home`; `GET /up` → 200.
- [ ] **Step 4:** `cargo test` + `npm run build` → PASS; abrir no navegador e ver a página Vue.
- [ ] **Step 5:** registrar em `docs/decisions.md`: layout gerado, nomes reais das APIs (rotas, models, migrações, jobs, testes) que as Tasks 5–11 vão usar.
- [ ] **GATE:** se o Vue não funcionar, **parar e consultar o usuário**. Não trocar de framework por conta própria.
- [ ] **Step 6:** commit `chore: app Laravel for Rust com Inertia + Vue`.

> As Tasks 5–11 citam conceitos (model, migration, controller, job, teste HTTP) e não a sintaxe exata da 0.3.0; o implementador usa os nomes registrados na Task 4.

---

### Task 5: Migrações, models e auditoria

**Files:** `database/migrations/*` (uma por tabela), `database/migrations/*_audit_triggers.sql` (ou migração equivalente), `src/models/{institution,account,asset,transaction,import_batch,import_row,b3_position_snapshot,audit_log,job_run,setting}.rs`, `database/seeders/demo.rs` (dados fictícios).

Tabelas e colunas exatamente como no §5 do spec para: `institutions`, `accounts`, `assets`, `fixed_income_terms`, `transactions`, `manual_valuations`, `positions_daily`, `realized_gains`, `import_batches`, `import_rows`, `b3_position_snapshots`, `settings`, `audit_log`, `job_runs`. Enum de `transactions.kind`: `buy, sell, dividend, jcp, fii_income, contribution, withdrawal, transfer_out, transfer_in, fee, split, reverse_split, bonus, balance_adjustment, interest, initial_balance, position_adjustment`. Índice único parcial em `transactions(import_key_hash) where deleted_at is null`.

Auditoria por trigger Postgres `AFTER UPDATE OR DELETE OR INSERT` nas tabelas editáveis, gravando uma linha por campo alterado; o ator vem de `current_setting('app.actor', true)` e a origem de `current_setting('app.origin', true)`, setados pelo app em cada transação.

- [ ] **Step 1: Testes** (teste de integração com banco de dev): `migrations_run_clean`, `update_writes_audit_row_per_changed_field` (altera `unit_price` e `notes` → 2 linhas com antigo/novo, ator e origem), `soft_delete_is_audited`, `demo_seeder_runs_twice_without_duplicates`.
- [ ] **Step 2–4:** FAIL → implementar → PASS.
- [ ] **Step 5:** commit `feat: modelo de dados da fase 1 com auditoria`.

---

### Task 6: Instituições, contas e ativos (telas + API)

**Files:** `src/http/controllers/{institutions,accounts,assets}.rs`, `src/http/requests/*.rs` (validação), `resources/js/pages/{Accounts/Index,Assets/Index}.vue`, `resources/js/components/grid/DataGrid.vue` (AG Grid com tema próprio), `resources/js/lib/format.ts`, `resources/css/app.css` (tokens: neutros, 1 cor de destaque, claro/escuro).

- **`format.ts`**: `formatBRL(v: string): string` (`"1234.5"` → `"R$ 1.234,50"`), `formatPct(v: string, digits = 1)` (`"0.123"` → `"12,3%"`), `formatSigned(v)` (sempre com `+`/`−`), `formatDate(iso)` → `dd/mm/aaaa`. Valores chegam como string decimal (nunca number) do backend.
- **`DataGrid.vue`**: props `rows`, `columns`, `editable`; emite `cell-change {id, field, oldValue, newValue}`; teclado/undo do AG Grid ligados (`undoRedoCellEditing`); colunas numéricas alinhadas à direita com `tabular-nums`.

- [ ] **Step 1: Testes**: backend `create_account_requires_institution`, `editing_marks_field_locked_and_manual`; frontend (Vitest) `format.spec.ts` com os exemplos acima e `formatSigned("-0.05") === "−5,0%"`.
- [ ] **Step 2–4:** FAIL → implementar → PASS (`cargo test`, `npx vitest run`).
- [ ] **Step 5:** commit `feat: cadastro de instituições, contas e ativos`.

---

### Task 7: Lançamentos e recálculo de posições

**Files:** `src/http/controllers/transactions.rs`, `src/services/ledger.rs` (converte `transactions` → `LedgerEvent`), `src/jobs/recalculate_positions.rs`, `resources/js/pages/Transactions/Index.vue`.

**Interfaces:**
- Consumes: `domain::ledger::apply` (Task 1).
- Produces: job `RecalculatePositions { asset_id: i64, from: NaiveDate }` — recalcula `positions_daily` e `realized_gains` do ativo **somando todas as contas** (PM por CPF) a partir de `from`; despachado em todo create/update/delete de lançamento.

- Conversão: `buy` → `Buy`, `sell` → `Sell`, `split` → `Split{factor: ratio}`, `reverse_split` → `ReverseSplit{factor: ratio}`, `bonus` → `Bonus`, `initial_balance`/`position_adjustment` → `SetPosition`; demais tipos não mexem na posição. Ordem: `trade_date`, depois `id`.
- `LedgerError` não aborta o job: grava `job_runs` com erro e marca o ativo com `ledger_error` (texto) exibido na tela.

- [ ] **Step 1: Testes**: `editing_past_buy_recalculates_avg` (mesmos números da Task 1 via HTTP + job síncrono), `avg_price_spans_accounts` (compra na conta A e na B → um PM só), `sell_exceeding_sets_ledger_error_and_job_succeeds_partially`, `edit_from_grid_sets_locked_field_and_audit`.
- [ ] **Step 2–4:** FAIL → implementar → PASS.
- [ ] **Step 5:** commit `feat: lançamentos editáveis e recálculo de preço médio`.

---

### Task 8: Fluxo de importação B3 (upload → prévia → confirmar) e fila de revisão

**Files:** `src/services/import/{mod,preview,apply,classify}.rs`, `src/http/controllers/imports.rs`, `resources/js/pages/Imports/{Index,Preview,Review}.vue`.

**Interfaces:**
- Consumes: `importers::b3::{parse_movements, parse_positions}` (Tasks 2–3).
- Produces: `classify(row, existing: Option<&Transaction>) -> RowAction` com `RowAction = New | Changed { fields: Vec<String> } | Duplicate | Unrecognized | Error(String) | ManualConflict { locked: Vec<String> }`.

Regras: mesmo `key_hash` + mesmo `content_hash` → `Duplicate`; mesmo `key_hash`, conteúdo diferente → `Changed` (só campos não travados; se algum alterado está em `locked_fields` → `ManualConflict`, aplica os não travados); chave nova → `New`; `MovementKind::Unknown` → `Unrecognized` (fila de revisão, onde o usuário escolhe o tipo ou ignora explicitamente). Arquivo com `sha256` já confirmado → aviso na prévia, não bloqueio. Posição B3 → `b3_position_snapshots` + relatório de divergência (qtd B3 vs qtd calculada por ticker), nunca altera lançamentos. Confirmação aplica tudo numa transação de banco e despacha `RecalculatePositions` por ativo afetado (data mínima).

- [ ] **Step 1: Testes**: `reimport_same_file_is_all_duplicate`, `two_identical_buys_create_two_transactions`, `changed_row_respects_locked_fields` (editar `unit_price` à mão, reimportar com preço diferente → preço manual mantido, linha `ManualConflict`), `unknown_kind_goes_to_review_queue`, `resolving_review_item_creates_transaction_with_origin_import_b3`, `position_import_reports_divergence`.
- [ ] **Step 2–4:** FAIL → implementar → PASS.
- [ ] **Step 5:** commit `feat: importação B3 idempotente com prévia e revisão`.

---

### Task 8b: Saldo de contas como lançamentos (pedido do usuário, 14/12 18:45)

**Files:** `src/services/balances.rs`, `src/http/handlers/account_balances.rs`, ajustes em `Accounts/Index.vue`.

- Saldo da conta (dinheiro, sem ativo) = soma de `initial_balance + contribution + interest + dividend/jcp/fii_income creditados − withdrawal − fee ± balance_adjustment ± sell/buy liquidados na conta` — na fase 1: `initial_balance`, `contribution`, `withdrawal`, `balance_adjustment`.
- "Informar saldo" na primeira vez cria `initial_balance`; depois, a tela oferece "Entrada", "Saída" e "Ajustar ao saldo real" (cria `balance_adjustment` com a diferença, positiva ou negativa). Nunca edita um número de saldo.
- Testes: `first_balance_creates_initial_balance`, `setting_real_balance_creates_adjustment_with_difference`, `balance_is_sum_of_cash_transactions`.
- Commit: `feat: saldo das contas como histórico de lançamentos`.

---

### Task 8c: Aplicar `docs/design.md` às telas existentes

- Tokens de `docs/design.md` §6 em `resources/css/app.css` (topo `hero` preto, `data-theme` + `patrimonio-theme` no `localStorage` aplicado antes da primeira pintura), Inter variável, barra superior com cápsulas (Visão geral, Carteira, Lançamentos, Contas, Importar), botão de tema e olho (modo privacidade).
- Grade AG Grid com as cores `canvas/ink/divider/row-hover`; listas e diálogos conforme §4; adaptação §5.
- Commit: `style: painel segue o guia docs/design.md`.

---

### Task 9: Tela Carteira e exportação CSV/XLSX

**Files:** `src/http/controllers/portfolio.rs`, `src/services/export.rs` (`rust_xlsxwriter`), `resources/js/pages/Portfolio/Index.vue`.

Colunas: ativo, classe, conta(s), quantidade, PM, custo total, último preço (B3 Posição por enquanto), valor, resultado (R$ e %, com sinal). Celular: primeira coluna fixa e rolagem horizontal. Botão "modo privado" (troca montantes por `••••`, persistido em `localStorage`). Export: `GET /portfolio/export.{csv,xlsx}` com números como número (não texto) no XLSX e `;` + vírgula decimal no CSV.

- [ ] **Step 1: Testes**: `xlsx_export_has_numeric_cells`, `csv_uses_semicolon_and_decimal_comma`, Vitest `privacy_mode_masks_amounts`.
- [ ] **Step 2–4:** FAIL → implementar → PASS.
- [ ] **Step 5:** commit `feat: tela de carteira com exportação`.

---

### Task 10: Autenticação via Authelia (proxy confiável)

**Files:** `src/http/middleware/trusted_proxy_auth.rs`, `.env.example` (`AUTH_PROXY_SECRET=`, `AUTH_ALLOWED_USER=`).

Middleware em todas as rotas exceto `/up`: exige header `X-Proxy-Secret` igual a `AUTH_PROXY_SECRET` (comparação em tempo constante) **e** `Remote-User` igual a `AUTH_ALLOWED_USER`; senão 401. O usuário vira o `app.actor` da auditoria.

- [ ] **Step 1: Testes**: `missing_secret_is_401`, `wrong_user_is_401`, `valid_headers_pass_and_set_actor`, `up_is_public`.
- [ ] **Step 2–4:** FAIL → implementar → PASS.
- [ ] **Step 5:** commit `feat: autenticação por Authelia via proxy confiável`.

---

### Task 11: Empacotamento, deploy e README da fase 1

**Files:** `Containerfile`, `.github/workflows/build.yml`, `deploy/quadlet/{patrimonio-internal.network,patrimonio-egress.network,patrimonio-db.volume,patrimonio-redis.volume,patrimonio-storage.volume,patrimonio-db.container,patrimonio-redis.container,patrimonio-web.container,patrimonio-worker.container,patrimonio-scheduler.container}`, `deploy/postgres/postgresql.conf`, `deploy/shared/auth/{auth-authelia.container,configuration.yml.example,users.yml.example}`, `deploy/caddy/patrimonio.caddy`, `.env.example`, `.gitignore`, `README.md`, `docs/decisions.md`.

Valores fixos (do spec §4):
- Limites (`[Service] MemoryMax/CPUQuota` + `PodmanArgs=--memory`): db 512M/50%, redis 96M/20%, web 256M/50%, worker 384M/80%, scheduler 64M/10%, authelia 128M/25%.
- `postgresql.conf`: `shared_buffers=128MB`, `effective_cache_size=256MB`, `work_mem=4MB`, `maintenance_work_mem=32MB`, `max_connections=20`, `random_page_cost=1.1`, `wal_compression=on`, `jit=off`, cada um com comentário do porquê.
- Redis: `--maxmemory 64mb --maxmemory-policy noeviction --appendonly yes --appendfsync everysec`.
- `patrimonio-internal.network` com `Internal=true`; db e redis só nela; web/worker/scheduler nas duas.
- Volumes com `:Z`. Segredos via `Secret=` (podman secrets) para senha do banco e `AUTH_PROXY_SECRET`.
- Containerfile multi-stage: estágio Node (build Vite) + estágio Rust (`cargo build --release --locked`) + runtime `debian:trixie-slim` não-root com binário, `public/`, `resources/views/`; `HEALTHCHECK` em `/up`.
- CI: `runs-on: ubuntu-24.04-arm`, `cargo test --workspace --locked`, `npx vitest run`, build e push `ghcr.io/<owner>/patrimonio:{sha,latest}` só em `main`; cache do cargo.
- Caddy: `patrimonio.higorlino.dev` e `auth.higorlino.dev`, `forward_auth 127.0.0.1:9091 { uri /api/authz/forward-auth; copy_headers Remote-User Remote-Groups Remote-Email Remote-Name }`, `request_header -Remote-*` antes, `header_up X-Proxy-Secret {env.PATRIMONIO_PROXY_SECRET}`.
- README fase 1 (passo a passo para ESTE servidor): `dnf install git`, drop-in `Delegate=cpu cpuset io memory pids`, SELinux (`:Z`, `setsebool -P httpd_can_network_connect 1` para o Caddy fazer proxy), firewalld 80/443 + security list da VCN, DNS (A de `patrimonio`, `auth` → IP público), podman secrets, copiar Quadlets, `systemctl --user daemon-reload/start`, `import /etc/caddy/sites/*.caddy` + `caddy validate` + `systemctl reload caddy`, migração (`patrimonio migrate --force` via `podman exec`), como desfazer sem tocar no `portfolio`.

- [ ] **Step 1:** CI verde no GitHub (testes + imagem arm64 publicada).
- [ ] **Step 2:** no servidor, seguindo só o README: `systemctl --user status patrimonio-*` ativos, `curl -s 127.0.0.1:8090/up` → 200, `https://patrimonio.higorlino.dev` pede login do Authelia com TOTP, `portfolio` continua respondendo em `127.0.0.1:8080`.
- [ ] **Step 3:** `podman stats --no-stream` mostra cada container abaixo do limite.
- [ ] **Step 4:** commit `chore: deploy da fase 1 (Quadlet, Authelia, Caddy, CI)`.
