# Decisões

Registro curto de decisões de detalhe (as grandes estão em `docs/superpowers/specs/`).

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | Identificadores de código e enums do banco em inglês (`buy`, `sell`…); interface em pt-BR. | Padrão do ecossistema Rust/Laravel; tradução fica só na camada de apresentação. |
| 14/12/2026 | Regras de negócio em crates puros (`crates/domain`, `crates/importers`), sem banco nem rede. | Testes rápidos e o app Laravel for Rust fica só como orquestração (como Actions/Services no Laravel PHP). |
| 14/12/2026 | `Position` guarda custo total, não preço médio. | O PM é sempre `custo / qtd`; evita acumular arredondamento a cada evento. |
| 14/12/2026 | Hash de importação = chave (data, tipo, produto, entrada/saída, nº da ocorrência) + conteúdo (qtd, preço, valor). | Distingue linha duplicada, alterada e duas operações idênticas legítimas no mesmo dia. |
| 14/12/2026 | Abas desconhecidas da Posição B3 são listadas em `ignored_sheets`. | Nada é descartado em silêncio. |
| 14/12/2026 | Fixtures de teste geradas em código (`rust_xlsxwriter`), nenhum .xlsx no repo. | Repo público; planilhas reais estão no `.gitignore`. |
| 14/12/2026 | App gerado com `laravel new patrimonio --rust` (CLI 0.5.5); a raiz é o pacote `patrimonio` (lib `app`) e também o workspace com `crates/*`. `laravel-rust = "=0.3.0"`. | Versão exata porque o framework é beta 0.x. Feature `sqs` removida (não usamos AWS). |
| 14/12/2026 | React do starter trocado por Vue 3 (`@inertiajs/vue3`, `@vitejs/plugin-vue`, `vue-tsc`). Root view chama `vite("resources/js/app.ts", "resources/js/pages/" ~ page.component ~ ".vue")`, sem `vite_react_refresh()`. | O framework só documenta React, mas o helper `vite()` aceita qualquer entrada, o plugin `@inertiajs/vite` resolve `.vue` e `assert_inertia().component()` procura `.tsx` **ou** `.vue`. Verificado com teste e no navegador. |
| 14/12/2026 | O `Decimal` do framework (`laravel::numeric::Decimal`, sobre `BigDecimal`) é usado nos models; os crates puros usam `rust_decimal`. A conversão é feita na fronteira (app) via texto. | Crates de domínio continuam sem depender do framework; a conversão por string não perde dígitos. |
| 14/12/2026 | Dev local: Postgres em `127.0.0.1:55432` (`patrimonio-dev-db`, banco `patrimonio` e `patrimonio_test`) e Redis em `127.0.0.1:56379` (`patrimonio-dev-redis`), via Podman. Testes leem `.env.testing` (fora do Git). | Portas altas para não colidir com nada da máquina; nomes com prefixo `patrimonio`. |

## Nomes reais da API do Laravel for Rust 0.3.0 (usados nas Tasks 5–11)

Docs embutidas: `node .agents/skills/writing-laravel-rust-apps/scripts/docs-path.mjs` (com `CARGO_HOME` apontando para onde o crate foi baixado).

| Conceito (Laravel PHP) | Laravel for Rust 0.3.0 | Onde |
|---|---|---|
| `bootstrap/app.php` | `Application::configure()` com `.with_migrations`, `.with_auth`, `.with_routing(.web/.api/.health("/up"))`, `.with_middleware` | `src/app.rs` |
| `routes/web.php` | `pub fn routes(route: &mut Router)` + `route.get("/", handler)` | `src/routes/web.rs` |
| Controller | funções `async fn` em `src/http/handlers/<recurso>.rs` (`index`, `show`, `store`…) | `src/http/handlers/` |
| `Inertia::render` | `inertia::render("Home", props! { chave => valor })` → `Page` | handlers |
| `HandleInertiaRequests` | `impl inertia::Middleware` (`share`, `error_page`) | `src/http/middleware/` |
| Middleware | `#[middleware] async fn x(request: Request, next: Next) -> Response` | `src/http/middleware/mod.rs` |
| Migration | arquivo `database/migrations/AAAA_MM_DD_HHMMSS_nome.rs` com `pub async fn migrate(tx: &mut Transaction<'_>)`; `tx.schema().create(...)`; SQL bruto com `db::query!` (triggers) | `database/migrations/` |
| Eloquent model | `#[model] pub struct X { ... }`; factory `#[factory(X)]` no mesmo arquivo | `src/models/` |
| Decimal | `laravel::numeric::Decimal` ↔ `NUMERIC` | models |
| Job | `#[derive(Queueable)]` + `#[job]` | `src/jobs/` |
| Scheduler | `#[schedule::tasks] fn schedule(schedule: &mut Schedule)` | `src/console/mod.rs` |
| Seeder | `#[seeder(default)] pub async fn database()` | `database/seeders/mod.rs` |
| Teste HTTP | `#[laravel::test] async fn t(app: Application)` + `app.get("/").await.assert_ok().assert_inertia().component("Home")` | `tests/` |
| Comandos | `cargo run -- migrate`, `cargo run -- key:generate`, `cargo run -- queue:work`, `laravel route:list` | — |
