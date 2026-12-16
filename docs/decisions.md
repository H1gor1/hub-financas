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

## Fase 1 — Task 5 (modelo de dados)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | `locked_fields` é `jsonb` (array de nomes de coluna), não `text[]`. | O schema builder e os models do framework suportam JSON nativamente (`Json<Vec<String>>`); `text[]` exigiria SQL bruto e tipo customizado. |
| 14/12/2026 | Timestamps são `timestamp without time zone` gravados em UTC (padrão do framework), não `timestamptz`. | É o que `table.timestamps()` gera; o framework sempre grava e lê em UTC. Datas de negócio continuam `date`. |
| 14/12/2026 | Auditoria por um único trigger genérico `audit_row_change()` (compara `to_jsonb(OLD)` × `to_jsonb(NEW)`), ligado por `schema::audit(tx, "tabela")`. Ator/origem via `audit::set_actor(tx, ...)` (`set_config(..., true)`, vale só na transação). Sem ator: `system`. | Nenhuma escrita escapa, nem SQL direto. `updated_at` não gera linha. Exclusão lógica vira ação `soft_delete`; desfazer vira `restore`. |
| 14/12/2026 | `positions_daily` guarda uma linha por data **com evento**, não por dia corrido; `account_id` nulo = consolidado no CPF. | Mesma informação com muito menos linhas; o gráfico preenche os dias sem evento com a última posição. |
| 14/12/2026 | Colunas comuns de tabela editável (`origin`, `manually_edited`, `locked_fields`, `deleted_at`, timestamps) vêm de `schema::editable_columns(table)`. | Uma regra, um lugar (como um trait de migration no Laravel PHP). |
| 14/12/2026 | Seeder `demo` cria 1 instituição, 1 conta, 1 ativo (`EXMP3`) e 2 compras fictícias; usa `first_or_create`, então pode rodar de novo sem duplicar. | Dados de exemplo sem nada real (repo público). |

## Fase 1 — Task 6 (cadastros e grade)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | Handlers em `src/http/handlers/` (não `controllers/`, como dizia o plano). | É a convenção do framework; o plano foi escrito antes do spike. |
| 14/12/2026 | Exclusão lógica feita à mão (`deleted_at` + filtro `deleted_at.is_null()`). | O Laravel for Rust 0.3.0 não tem `SoftDeletes`. |
| 14/12/2026 | Edição pela grade = `PATCH` só com o campo alterado (`Sometimes<T>`); o handler acrescenta o campo a `locked_fields` e marca `manually_edited` (`actions::manual_edit::lock`). | Uma regra só para "manual vence a importação". |
| 14/12/2026 | Ator da auditoria vem de `http::actor::Actor`, preenchido pelo middleware do Authelia da Task 10. | As rotas protegidas exigem os cabeçalhos do proxy também em desenvolvimento e nos testes. |
| 14/12/2026 | Testes de frontend com o Vitest embutido no `vite-plus` (`npm test` → `vp test run`, import de `vite-plus/test`). | Instalar outro `vitest` conflita com a versão do `vite-plus`. |
| 14/12/2026 | AG Grid Community 37 com `themeQuartz.withParams` ligado às variáveis CSS do app. | Segue claro/escuro sem JS e não fica com a cara padrão. |

## Fase 1 — Task 7 (lançamentos e recálculo)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | `domain::ledger::Book` guarda a posição consolidada no CPF e a quantidade por conta; venda é validada contra a conta onde ocorreu. | Regra da Receita (PM no CPF) sem perder onde o ativo está. Testável sem banco. |
| 14/12/2026 | Saldo inicial / ajuste de posição numa conta retiram o saldo antigo da conta **ao PM do CPF** e põem o novo saldo ao PM informado. | Coerente com venda (não muda o PM do que fica). |
| 14/12/2026 | `RecalculatePositions { asset_id }` recalcula o histórico inteiro do ativo (sem o campo `from` do plano). | Carteira pessoal tem poucos lançamentos por ativo; recálculo total é simples e sem bugs de estado parcial. Otimizar só se ficar lento. |
| 14/12/2026 | Lançamento inválido (ex.: venda > posição) para o recálculo naquele ponto, grava a posição até ali, preenche `assets.ledger_error` e o job termina `succeeded` com `error` preenchido em `job_runs`. Erro de banco marca `failed`. | Erro de dado é visível e não fica tentando de novo; erro de infraestrutura vai para retry. |
| 14/12/2026 | Conta, ativo e tipo de um lançamento não são editáveis na grade (exclua e lance de novo). | Mudar o ativo exigiria recalcular dois ativos; raro e propenso a erro. |
| 14/12/2026 | Grade aceita número digitado no jeito brasileiro ("1.234,56", "R$ 10,5") via `parseDecimalBR`. | Teclado numérico pt-BR. |

## Fase 1 — Task 8 (importação B3)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | **A conta é escolhida no upload da Movimentação** (`import_batches.account_id`). | A planilha da B3 traz a instituição, mas não a conta do sistema; adivinhar pelo nome erraria quando há duas contas na mesma corretora. |
| 14/12/2026 | **Três passos: prévia → confirmar → revisão.** A prévia só grava `import_batches`/`import_rows`; nenhum lançamento muda antes do "Confirmar". | O usuário vê o que vai acontecer (novas, alteradas, já importadas, editadas à mão, para revisar) antes de qualquer gravação. |
| 14/12/2026 | **Idempotência por `key_hash` (data, tipo, produto, entrada/saída + nº da ocorrência) e `content_hash` (quantidade, preço, valor).** Mesmo key + mesmo conteúdo = "já importada"; mesmo key + conteúdo diferente = "alterada". Duas linhas idênticas no mesmo arquivo viram dois lançamentos (a ocorrência entra na chave). | Reimportar o mesmo arquivo não duplica nada, e correção de nota pela corretora atualiza o lançamento em vez de criar outro. |
| 14/12/2026 | **Campo editado à mão (`locked_fields`) nunca é sobrescrito pela importação**; os outros campos da mesma linha recebem o valor novo. | Regra da especificação: edição manual vence a planilha. |
| 14/12/2026 | **Lançamento apagado à mão não é recriado** ao reimportar (a busca pelo `key_hash` inclui os excluídos). | Se o usuário apagou, foi de propósito. |
| 14/12/2026 | **Tipo desconhecido (ex.: "Leilão de Fração") e grupamento vão para a fila de revisão**; o usuário escolhe o tipo (e o ativo, se quiser) ou ignora. | Nunca descartar linha em silêncio nem adivinhar fator de grupamento. |
| 14/12/2026 | **"Desdobro" sem fator vira bonificação a custo zero** das ações recebidas (a planilha traz a quantidade creditada, não a proporção). | Mesmo efeito na quantidade e no custo total; o preço médio cai como num desdobramento. |
| 14/12/2026 | **A Posição B3 só informa divergência** (quantidade da B3 × calculada pelos lançamentos), nunca corrige. A data da foto é o dia de hoje em São Paulo. | A fonte da verdade são os lançamentos; a planilha de posição não traz data. |
| 14/12/2026 | **Ativo novo criado pela importação recebe classe pelo sufixo do código** (11 → FII, 32–39 → BDR, 3–8 → ação). | Bom o bastante para a B3; a classe é editável na tela de ativos. |

## Fase 1 — Task 8b (saldo das contas)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | **Sinais dos lançamentos de dinheiro:** `initial_balance`, `contribution` e `withdrawal` guardam o valor positivo (a saída é subtraída pelo tipo); `balance_adjustment` guarda a diferença já com sinal. | O usuário digita sempre valores positivos em "Entrada" e "Saída"; o ajuste pode ir para os dois lados. |
| 14/12/2026 | **Saldo é calculado em SQL (`SUM` agrupado por conta)** em `services/balances.rs`, considerando só lançamentos sem ativo e não excluídos. | Uma consulta para todas as contas da tela; nada de coluna de saldo para ficar dessincronizada. |
| 14/12/2026 | **"Informar saldo real" igual ao calculado não cria lançamento.** | Evita ajustes de R$ 0,00 no histórico. |
| 14/12/2026 | **Rota `POST /accounts/{account}/balance` como sub-recurso** (`handlers/account_balances.rs`). | Convenção do projeto: operação fora do CRUD vira sub-recurso, não verbo extra no handler de contas. |

## Fase 1 — Task 8c (visual do docs/design.md)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | **Inter variável servida pelo próprio app** (`@fontsource-variable/inter`, licença OFL), não pelo Google Fonts. | Nada sai do servidor para terceiros ao abrir o painel; funciona sem internet. |
| 14/12/2026 | **Tema aplicado por `<script>` inline em `app.html`** antes da primeira pintura; troca e acompanhamento do sistema em `lib/theme.ts`. | Sem "piscar" claro → escuro ao carregar (§1 do guia). |
| 14/12/2026 | **Olho (modo privacidade) salvo em `localStorage` (`patrimonio-hide-values`)** e aplicado pelo `money()` de `lib/privacy.ts`. Com o olho fechado, células de dinheiro da grade não editam. | Editar mostraria o número real; esconder precisa valer em toda tela e sobreviver ao recarregar. |
| 14/12/2026 | **Grades de edição (AG Grid) mantêm linhas compactas**, com as cores do guia; as linhas de 84 px do guia ficam para as listas de leitura (Carteira, importações). | A grade é ferramenta de planilha: linhas altas esconderiam metade dos dados. |
| 14/12/2026 | **Grade com até 12 linhas cresce com o conteúdo; acima disso, altura fixa com rolagem.** | Evita o vazio grande abaixo de tabelas pequenas. |
| 14/12/2026 | **Sem sino nem avatar na barra superior** por enquanto (uso pessoal, sem notificações ainda). Ficam tema e olho. | Não desenhar controles que não fazem nada. |

## Fase 1 — Task 9 (carteira e exportação)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | **Carteira lê a última linha consolidada de `positions_daily` (conta nula) e o último fechamento da Posição B3 pelo código.** Uma consulta só, com `DISTINCT ON`. | O preço médio vale no CPF; cotação automática só chega na fase 2. |
| 14/12/2026 | **Ativo sem preço aparece na lista, mas fica fora do valor e do resultado do topo**; o custo dele é mostrado à parte ("Fora da conta"). | Somar custo como se fosse valor inventaria um resultado zero. |
| 14/12/2026 | **A carteira usa a grade (só leitura), não as linhas de 84 px.** | São 12 colunas; o plano pede primeira coluna fixa e rolagem horizontal no celular. |
| 14/12/2026 | **CSV com BOM UTF-8, `;`, vírgula decimal, sem separador de milhar e datas dd/mm/aaaa; resultado % em pontos percentuais.** | É o que o Excel em pt-BR abre direto, com acentos corretos. |
| 14/12/2026 | **XLSX com números e datas como células numéricas** (formatos `R$`, `0,00%`, `dd/mm/aaaa`); `%` guardado como fração. | Somas, filtros e gráficos funcionam sem converter texto. |
| 14/12/2026 | **Rotas `GET /portfolio/export.csv` e `.xlsx` num sub-recurso `portfolio_exports`.** | Mantém `portfolio` só com `index`, como pede o AGENTS.md. |
| 14/12/2026 | **Modo privado mascara montantes e quantidades, mas não percentuais.** | Percentual não revela quanto dinheiro há. |
| 14/12/2026 | **"Carteira" vira a primeira aba e o destino da marca.** Sem gráfico de evolução por enquanto. | Ainda não há histórico de preços para desenhar a curva (fase 2). |

## Fase 1 — Task 10 (Authelia)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | Middleware global antes da sessão e do CSRF. Só GET e HEAD em `/up` são públicos. Removida a rota de exemplo `/api/version`. | Toda rota nova já exige o proxy. A verificação de saúde funciona mesmo sem credenciais configuradas. |
| 14/12/2026 | O proxy deve substituir `X-Proxy-Secret` e `Remote-User`. O app exige um único valor por header, recusa configuração vazia e compara os hashes SHA-256 do segredo em tempo constante com `subtle`. | Evita ambiguidade nos headers e mantém o tamanho da comparação fixo. |
| 14/12/2026 | O middleware remove o segredo antes de chamar o handler e registra o usuário autorizado como `Actor`. Testes HTTP usam `via_proxy` com credenciais fictícias. | A auditoria recebe o usuário do Authelia. A mesma checagem vale em desenvolvimento, testes e produção. |

## Fase 1 — Task 11 (deploy)

| Decisão | Motivo |
|---|---|
| CI em `ubuntu-24.04-arm`. PRs testam e montam a imagem. Push em `main` publica as tags SHA e `latest` no GHCR com `GITHUB_TOKEN`. | O runner arm64 padrão é oferecido a repositórios públicos. O servidor baixa a versão testada pelo SHA, sem compiladores ou Node. |
| Mantemos o caminho `.github/workflows/ci.yml` e rodamos `npm test`. | Substitui o CI do starter e usa o Vitest fornecido pelo Vite Plus. |
| Runtime Debian slim com UID 10001, assets Vite e Inertia sem SSR. A imagem publicada usa media types Docker e o Quadlet web também declara o check em `/up`. | O Podman em formato OCI padrão descarta o metadado `HEALTHCHECK` do Containerfile. O web fica sondável independentemente do formato usado na build local. |
| As três unidades do app usam `localhost/patrimonio:release`, apontada manualmente para o SHA do GHCR após migração. | A mesma imagem atende web, worker e agendador. A tag local preserva a versão selecionada nos reboots e permite controlar a atualização do esquema. |
| Web, worker e agendador usam as redes interna e de saída. PostgreSQL e Redis usam só a interna. O web publica em `127.0.0.1:8090`. | O Caddy é o ponto de entrada HTTPS. O banco e o Redis ficam acessíveis aos serviços da aplicação pela rede do Podman. |
| PostgreSQL usa role proprietária sem superusuário e credenciais separadas para administração e aplicação. Cache e fila usam Redis em bases lógicas distintas. | A migração pode alterar o esquema com a mesma role usada pelo app. O cache pode ser esvaziado sem apagar jobs. |
| O storage compartilhado entre os três processos do app usa `:z`; montagens exclusivas usam `:Z`. | Um rótulo SELinux privado no volume compartilhado impediria o acesso pelos outros serviços. |
| O Authelia compartilhado é reutilizado. O Quadlet opcional segue o prefixo `patrimonio-` e escuta no loopback da rede do host. O Caddy recebe o segredo por `EnvironmentFile`. | O app tem a única porta publicada pelos Quadlets e o Caddy mantém a integração com o portal compartilhado. |
| 15/12/2026: `remember_me: 30d` no Authelia (antes `-1`). | Com "Lembrar de mim" marcado, o dispositivo fica confiável por 30 dias e o 2FA não é pedido a cada visita; sem marcar, valem os tempos normais de sessão. Já aplicado na VM. |
| Backup lógico em arquivo privado, com cópia criptografada fora da VM e restauração em banco separado. | Usa o disco existente e permite recuperação sem provisionar armazenamento adicional. |
| O Laravel confia no proxy que abriu a conexão com `trust_proxies(["*"])`. | A publicação em loopback atrás de um único Caddy mantém a porta interna e leva em conta o gateway variável do Podman. O app recebe o IP do cliente e o esquema HTTPS encaminhados pelo Caddy. |
| O agendador fica preparado para a próxima fase, com a lista de tarefas vazia. | O comando demonstrativo do starter foi removido junto com seu agendamento. |
| O desenvolvimento usa credenciais locais e os mesmos dois cabeçalhos obrigatórios de produção. O exemplo de ambiente omite as integrações externas sem uso do starter. | A documentação local segue a autenticação da Task 10 e apresenta as variáveis relevantes para rodar o projeto. |

## Fase 1 — revisão final

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | Lançamentos de caixa exigem valor na criação e não aceitam apagar o valor na grade. A soma de valores nulos antigos retorna zero. | O saldo inicial de um ativo continua usando quantidade e preço. Um registro incompleto de caixa não impede abrir as contas. |
| 14/12/2026 | Na Movimentação B3, o app grava `SHA-256(account_id + ":" + key_hash da linha)`. O aviso de arquivo repetido também considera a conta. | Corretoras diferentes podem ter movimentos idênticos. A fórmula muda a identidade das linhas antigas, sem conversão de dados de desenvolvimento antes da primeira implantação. |
| 14/12/2026 | Confirmações e resoluções da fila usam o mesmo bloqueio transacional do PostgreSQL. A confirmação reclassifica cada linha e atualiza as contagens. Cada chave pode ter uma única revisão pendente. | Duas prévias podem ter sido geradas antes de existir um lançamento. Se duas pendências antigas forem resolvidas, ambas apontam para o mesmo lançamento. |
| 14/12/2026 | O domínio e os formulários rejeitam quantidades, preços e custos negativos. Saldo de posição e custo de bonificação aceitam zero. | Permite zerar uma posição e receber bonificação sem custo, preservando o cálculo do preço médio. |
| 14/12/2026 | Movimentação nova restaura o ativo excluído com o mesmo código. A conferência de Posição soma quantidades por código em maiúsculas e considera apenas ativos não excluídos. | O código é único e as quantidades da B3 podem estar distribuídas entre várias corretoras. |
| 14/12/2026 | Após a autenticação, `/` redireciona para `/portfolio`. | A carteira é a tela inicial e reúne a navegação do painel. |

## Correções pós-deploy

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | Na Posição B3, Renda Fixa usa `Código`, `Preço Atualizado CURVA` e `Valor Atualizado CURVA`. Ações, ETF e fundos mantêm as colunas de negociação e fechamento. | A curva acompanha o título mantido até o vencimento com menos oscilação. Quando a B3 informa `-`, o preço ou valor fica ausente, sem recorrer a MTM ou FECHAMENTO. |
| 14/12/2026 | Importar as abas conhecidas com cabeçalho completo. Na prévia, listar as abas ignoradas e indicar a coluna faltante em cada aba incompleta. Recusar o arquivo se nenhuma aba tiver formato válido. | Uma mudança de cabeçalho não impede a conferência das demais posições. O usuário vê o que ficou de fora antes da confirmação. |

## Fase 2 — UX da Visão geral

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | A marca e `/` abrem Visão geral. Investimentos e Transações completam a navegação principal. O menu de reticências reúne Contas, Ativos e Importar. | A primeira tela mostra os quatro maiores investimentos por valor e os quatro lançamentos mais recentes, ordenados por data e depois por ID. |
| 14/12/2026 | Patrimônio total soma o valor de mercado dos ativos com preço e o dinheiro nas contas não excluídas. O custo sem preço aparece separado. | O total deve conferir com Investimentos e com o saldo em dinheiro, calculado pelos lançamentos de caixa. |
| 14/12/2026 | A série usa posições diárias consolidadas, o último preço da Posição B3 disponível até cada data e o caixa acumulado. Se faltar preço, a série usa o custo daquele ativo e sinaliza a estimativa. | A variação compara as pontas da série, incluindo aportes e resgates. Não representa rentabilidade. A estimativa pode terminar acima do total quando há ativos sem preço. |
| 14/12/2026 | O gráfico SVG abre em 6M e recorta os dados por calendário. Mantém o último valor conhecido nas bordas do período, sem criar saldo anterior ao primeiro registro. Os minigráficos exigem dois preços e a variação compara os dois mais recentes. | As importações são esporádicas. Dias sem dados não indicam perda de patrimônio. |
| 14/12/2026 | As telas principais usam listas e formulários. Até 800 px, os cadastros também usam listas e edição em diálogo. A grade é carregada sob demanda no desktop. | Permite consultar e editar sem rolagem lateral. A busca e os filtros de Transações mantêm o limite anterior de 500 lançamentos. |
| 14/12/2026 | O olho mascara dinheiro e quantidades, oculta os gráficos e suas consultas e bloqueia a edição de valores ocultos. Percentuais textuais continuam visíveis. | Evita revelar dados financeiros ao abrir detalhes ou mover o ponteiro. |

## Fase 2 — rede até o notebook (Firecrawl/SearXNG)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | **Firecrawl e SearXNG rodam no notebook `serverlocal` (Debian 13, Docker Compose), ligado à VM Oracle por WireGuard puro, não Tailscale.** A VM é o lado que escuta (1 porta UDP na Security List e no firewall); o notebook inicia o túnel com `PersistentKeepalive`. | Sem conta nem servidor de coordenação de terceiros; a VM tem IP público fixo e o notebook fica atrás de NAT/CGNAT sem abrir porta no roteador. |
| 14/12/2026 | **Firecrawl publicado só no IP do túnel** (ex.: `10.77.0.2:3002`); SearXNG só na rede interna do Docker. `AllowedIPs` e firewall limitam o acesso à VM. | A API do Firecrawl não tem autenticação e a própria doc manda não expô-la fora de rede confiável. |
| 14/12/2026 | **Tailscale do notebook só é desligado depois que o túnel WireGuard funcionar.** | Não perder o acesso remoto no meio da troca. |
| 14/12/2026 | **Notebook limpo** (homelab, OpenBot e WAHA removidos; backups de `nodo`, `pega-oferta` e `Ofertas` guardados fora do repo). Recursos: i5-2450M sem AVX2, 5,7 GiB RAM, ~94 GB livres, sem bateria, só Wi-Fi. | O Firecrawl vai precisar de limites de memória baixos (paralelismo 1–2) e imagens prontas do GHCR com versão fixa, em vez de compilar no notebook. |
| 16/12/2026 | **WireGuard do notebook roda dentro do Docker** (container `wg`, imagem `procustodibus/wireguard` com tag e digest fixos, só `cap_add: NET_ADMIN`, entrypoint próprio com `wg-quick` em vez do OpenRC da imagem). Usa o módulo `wireguard` do kernel Debian 13, carregado sozinho ao criar a interface (sem userspace). O `api` do Firecrawl usa o netns desse container (`network_mode: service:wg`) e não publica porta; o `PostUp` aceita a `3002` só de `10.77.0.1` pela `wg0` (e loopback, para o healthcheck). Chave privada em `~/patrimonio-notebook/wireguard/notebook.key` (600), montada read-only e aplicada por `wg set ... private-key`. | No notebook o `sudo` pede senha e nada deve ser instalado no sistema. Sem porta publicada, nem o host nem a LAN nem os outros containers chegam à API sem autenticação. O container `wg` nunca sai por falha (tenta `wg-quick up` em loop), porque, se ele reiniciar sozinho, o `api` fica preso num netns morto; o healthcheck do `api` confere a `wg0` para isso aparecer como "unhealthy". |
| 16/12/2026 | **Rota dos containers da VM até o túnel:** a `patrimonio-internal` é `internal=true` e fica assim. `patrimonio-web`, `-worker` e `-scheduler` também estão na `patrimonio-egress`; no Podman rootless (netavark + pasta), a conexão para `10.77.0.2` sai como socket do usuário `opc` no host e segue a rota da `wg0` (origem `10.77.0.1`). Banco, Redis e MCP (só `internal`) não alcançam o túnel. Nada novo foi aberto para a internet. | Era a forma mínima: nenhuma rede, rota ou encaminhamento extra, e o worker, que vai chamar o Firecrawl (Task 7), já tem saída. Testado de dentro do `patrimonio-worker` e de um container temporário só na `internal` (`Network unreachable`). |
| 16/12/2026 | **Na VM, `wg0` fica na zona `drop` do firewalld** e `51820/udp` é aberta na zona `public`. O notebook responde a conexões abertas pela VM, mas não consegue iniciar nenhuma (SSH, Caddy, app, banco, nem ping). | Se o notebook (máquina doméstica, com Firecrawl rodando páginas de terceiros) for comprometido, o túnel não vira caminho para a VM de produção. |
| 16/12/2026 | **Imagens do notebook:** `ghcr.io/firecrawl/firecrawl:2.11.967`; `playwright-service` e `nuq-postgres` fixados por digest (o GHCR só publica `latest` e `sha-*`); `rabbitmq:3.13.7-alpine` sem o plugin de gestão; `redis:8.6.10-alpine` com `noeviction` (exigência da fila do Firecrawl); `searxng:2026.12.16-8394d4f5b`. `NUQ_WORKER_COUNT=1` (o padrão sobe 5 processos Node). | Upgrades só trocando a tag e o digest de propósito. Em repouso o stack usou ~1,1 GiB dos 3.712 MiB de teto. |
| 16/12/2026 | **Saída do Firecrawl filtrada no namespace de rede.** O `wg` aplica as regras da API e o `playwright-netns` usa a mesma imagem para aplicar as do Playwright. Os aplicativos esperam pelas regras antes de iniciar. A API tem exceções TCP por IP e porta para os cinco serviços da bridge e pode responder a conexões iniciadas pela VM. Os dois namespaces preservam o DNS do Docker e o acesso público IPv4. | Firecrawl e Playwright resolvem DNS e seguem redirecionamentos durante a raspagem, então a conexão é filtrada pelo endereço de destino no kernel. O SearXNG mantém sua própria saída pública. |
| 16/12/2026 | **Postgres e Redis da CI vêm do espelho público do ECR**, com os mesmos digests das imagens oficiais. | O runner arm64 falhou ao autenticar o pull no Docker Hub antes de iniciar os testes de Rust. |
| 16/12/2026 | **O BuildKit da CI vem do espelho público `mirror.gcr.io`**, com o digest oficial, e usa o mesmo espelho para resolver as referências do Docker Hub durante o build. | O runner falhou ao autenticar o pull do BuildKit no Docker Hub. As três bases do `Containerfile` estão disponíveis no espelho. |

## Pedidos do usuário em 14/12/2026 (18:45)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | **`docs/design.md` é a base visual do painel** (topo preto, Inter, cápsulas, tema claro/escuro por `data-theme` salvo em `patrimonio-theme`, listas sem cartões, olho que oculta valores). Nome do produto continua "Patrimônio". Substitui as regras visuais da especificação onde conflitam: o guia usa violeta (`#696BFF`) como cor de marca e gradiente no preenchimento do gráfico principal. | Pedido explícito do usuário, posterior à especificação. |
| 14/12/2026 | **Saldo de conta é sempre derivado de lançamentos, nunca um número sobrescrito.** O primeiro valor informado vira `initial_balance`; cada mudança depois vira um lançamento novo: `contribution` (entrou), `withdrawal` (saiu) ou, no botão "ajustar ao saldo real", `balance_adjustment` com a diferença. O saldo exibido = soma dos lançamentos sem ativo da conta. | Histórico completo do dinheiro em cada banco; base para lançar compras no cartão no futuro (novo tipo `expense` quando chegar a hora). |

## Fase 2 — Cotações e PTAX

| Decisão | Motivo |
|---|---|
| `crates/providers` descreve os pedidos e decodifica os contratos HTTP sem depender do app. O transporte no app usa o cliente Laravel apoiado em reqwest/rustls. | Os mesmos clientes rodam com HTTP fake nos testes. Números de mercado são lidos do JSON como texto decimal, sem converter para ponto flutuante. |
| brapi v1 consulta um ticker por chamada, a partir das posições consolidadas positivas. Agenda em dias úteis às 08:30 de São Paulo. | A resposta v1 inclui cotação e histórico numa única chamada. O primeiro histórico pede três meses e as próximas rodadas pedem cinco dias. |
| Cada tentativa da brapi é debitada antes de ir à rede. Reserva padrão de 200 em uma cota gratuita de 1.000. A cota local usa o mês civil de São Paulo e recupera os débitos de ciclos legados iniciados no mês. | Tentativas sem resposta também contam. Os cabeçalhos de janela orientam a espera das requisições. A cota local estima apenas o consumo do app e o ciclo do provedor segue a cobrança da conta. O lote automático para na reserva e o botão só a consome com confirmação explícita. |
| Um bloqueio distribuído por provedor impede sobreposição de lotes. Na brapi, há uma única repetição se a espera indicada couber no lote e houver orçamento. | Falhas de ticker preservam os preços já persistidos. Credencial recusada, cota esgotada ou bloqueio ainda vigente encerram as chamadas ao provedor. |
| CoinGecko usa a chave Demo, consulta preços em lote e agenda às 08:35 de São Paulo. IDs padrão são sobrescrevíveis em `settings.coingecko_ids`. | O histórico diário inicial vem de `market_chart` em BRL e distingue amostras históricas de cotações do dia. Pontos seguem a data UTC da API. Se só houver preço em USD, a Carteira aplica a PTAX. |
| A PTAX de venda USD/BRL vem do boletim diário em Olinda e é guardada em `fx_rates`. Agenda às 13:45 de São Paulo em dias úteis. | A Carteira converte com o último boletim disponível na data do preço ou antes dela. Uma posição em USD usa a PTAX diretamente; fins de semana reaproveitam o boletim mais recente. |
| Na mesma data, a Carteira ordena manual, COTAHIST, brapi e CoinGecko. Em empate de fonte prefere a intradiária. A posição B3 importada continua como fallback. | Preserva a precedência manual e o funcionamento da fase anterior durante indisponibilidade ou ausência de dados externos. |

A Carteira e o histórico da Visão geral usam a mesma seleção de cotações em BRL. O gráfico preserva os snapshots B3 anteriores ao primeiro preço de mercado e usa a mesma precedência por fonte para cada data.

Fontes: [brapi v1](https://brapi.dev/docs/acoes) · [Cota brapi](https://brapi.dev/faq/quais-as-limitacoes) · [Cabeçalhos brapi](https://brapi.dev/docs/troubleshooting#erro-429) · [CoinGecko Demo](https://docs.coingecko.com/demo/reference/simple-price) · [Histórico CoinGecko](https://docs.coingecko.com/demo/reference/coins-id-market-chart) · [PTAX do Banco Central](https://dadosabertos.bcb.gov.br/pt_BR/dataset/dolar-americano-usd-todos-os-boletins-diarios).

## Fase 2 — Cartão alimentação

| Decisão | Motivo |
|---|---|
| Cartões e lançamentos ficam em tabelas próprias. | O benefício tem emissor livre, agenda de recarga, categorias e estornos. Mantê-lo separado evita que entre nas contas bancárias, nas importações B3 ou no patrimônio investido. O saldo aparece no próprio módulo. |
| O saldo soma lançamentos em reais. As entradas são imutáveis no app, com origem manual e auditoria pelo mesmo trigger das contas. | Estorno integral vinculado ao gasto original e ajuste pela diferença preservam o histórico. O ajuste usa o saldo de hoje e é omitido quando a diferença é zero. Um bloqueio por cartão serializa as escritas e a unicidade do vínculo impede estorno duplicado. |
| As categorias do MVP são mercado, restaurante, padaria, delivery e outros. Cartão inativo continua consultável. | O cadastro é simples para uso no celular. Reativar o cartão volta a habilitar lançamentos. |
| O mês e a data de hoje usam o fuso de São Paulo. As recargas do mês somam só créditos de recarga. Gastos e categorias abatem estornos de compras do mesmo mês. | O resumo mantém o gasto líquido das compras do mês. Um estorno de compra anterior ainda aumenta o saldo atual. A média usa todos os dias decorridos no mês, incluindo hoje. |
| O dia da recarga é limitado ao último dia do mês. Recargas registradas no mês contam para a meta esperada e a estimativa nunca vira crédito. | O orçamento diário divide o saldo positivo pelos dias de hoje até a próxima data futura de recarga, excluindo o dia da recarga e truncando nos centavos. Se ainda faltar crédito na data prevista ou depois, a projeção aplica o ritmo de gasto até a próxima data futura sem contar com a recarga faltante. |
| Cartão alimentação fica na navegação principal, abreviado para Cartão até 1000 px. Gasto e recarga ficam ao lado do saldo, e o estorno nos detalhes do gasto. | O cartão fica a um toque no celular. Os diálogos seguem as outras telas e pedem para mostrar os valores antes de editar. |

## Fase 2 — Task 5 (OKX somente leitura)

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | **Cliente OKX v5 construído sobre `laravel::http::client::Client` em `src/services/okx/`**, com allowlist HTTPS de hosts oficiais da OKX, redirecionamentos desativados (`Policy::none()` + recusa de 3xx), enum fechado `ReadOnlyEndpoint` (apenas `GET`) e type-state `OkxReadOnlyClient::verify_read_only() -> VerifiedOkxClient` exigindo exatamente 1 registro em `/account/config` com `perm == "read_only"`. | Permite interceptar 100% das chamadas nos testes com `client::fake()` sem internet, impede vazamento de cabeçalhos `OK-ACCESS-*` via redirect ou URL arbitrária e garante em tempo de compilação que nenhuma leitura ocorre sem permissão estrita `read_only`. |
| 14/12/2026 | **Origem própria `Origin::ImportOkx` (`import_okx`)** adicionada por migração forward-only nas 6 tabelas editáveis; chave de fill usa `instId:tradeId` e candidatos são ordenados por `fillTime`/`ts`. | Separa lançamentos da OKX de `import_b3` e `api`, evita colisão de `tradeId` entre instrumentos, garante ordem cronológica para compras e vendas no mesmo dia e preserva `locked_fields` e `deleted_at`. |
| 14/12/2026 | **Livro-razão estritamente em BRL com pendências isoladas (`pending_conversion`)**: operações em USD/USDT/USDC só entram em `transactions` quando convertidas pela PTAX na mesma execução; contrapartidas (caixa BRL / stablecoin sem lucro artificial sobre a taxa), taxas na moeda correta (taxa na base refletida na quantidade líquida do próprio fill) e rendimentos em unidades do ativo (Simple Earn gravado como `bonus`) são refletidos no ledger. `Interest` e `Fee` não alteram posição para nenhuma origem. Transferências internas (`transfer_group_id` nos dois lados) movem apenas `by_account` preservando o PM do CPF; `TransferIn` externa exige custo de aquisição (`unit_price > 0`) e depósitos cripto sem custo conhecido ficam em `pending_conversion`. | Impede mistura de valores em USD/cripto no cálculo de PM em BRL, evita corrupção de posição/PM em lançamentos manuais e da B3 e mantém o `PtaxProvider` desacoplado lendo a PTAX de venda a partir de `fx_rates`. |
| 14/12/2026 | **Conciliação somente leitura após recálculo síncrono** (`dispatch_sync`), usando a última data consolidada (`account_id IS NULL`) por ativo e caixa estritamente em `BRL`; `GET /integrations/okx?live=true` nunca grava no banco. | Garante posições atualizadas mesmo com fila Redis, evita ressuscitar posição zerada na conta e mantém `GET` estritamente sem efeitos colaterais. |
| 14/12/2026 | **Sanitização de mensagens/erros externos, sinalização de paginação truncada e segredos OKX fora do scheduler:** mensagens e `perm` são sanitizados/truncados com redação de credenciais; atingir `MAX_PAGES` grava aviso em `warnings`; `patrimonio-scheduler.container` não recebe segredos da OKX. | Reduz superfície de segredos e impede truncamento silencioso ou injeção de caracteres de controle em logs, `job_runs` e respostas HTTP. |

## Fase 2 — Task 8 (MCP somente leitura)

| Decisão | Motivo |
| --- | --- |
| `rmcp` 3.15 com Streamable HTTP sem sessão, resposta JSON e Bearer obrigatório. Host e Origin têm listas explícitas. | As consultas independem de sessão e aceitam clientes HTTP sem cookies. A autenticação é por segredo compartilhado em instalação pessoal. |
| Uma conexão `tokio-postgres` na rede interna, com role própria, consulta parametrizada e tempo limite no PostgreSQL. | Uma conexão reduz o uso de memória no serviço limitado a 96 MiB. Ao perder a conexão ele termina para o systemd reiniciar. A inicialização recusa identidade incorreta, acesso a usuários ou sessões e permissões de escrita nas tabelas públicas. |
| A role recebe SELECT nas relações consultadas. A view `market_prices_brl` substitui o acesso direto às fontes de preços e à PTAX. | A ordem de preços, o fallback B3, o caixa e o arredondamento por posição seguem a Carteira. A ausência de `news_items` mantém o detalhe do ativo disponível com notícias nulas. |
| A imagem contém os dois executáveis. O Quadlet do MCP e a rota no Caddy são opcionais. | O serviço recebe só o token e a URL de leitura. A ativação separada preserva instalações sem o módulo de limite de requisições do Caddy. |

## Fase 3 — Pluggy somente leitura

- O cliente usa apenas a origem fixa `https://api.pluggy.ai`. Os únicos POSTs são [autenticação e Connect Token](https://docs.pluggy.ai/pt/docs/connect-widget/authentication). O widget abre conectores Open Finance e recebe somente o token temporário. O servidor confere o item por GET antes do upsert local. Em celular, o navegador guarda o ID pendente para conferir o status no retorno OAuth, com validade de 30 minutos.
- O [contrato OpenAPI](https://docs.pluggy.ai/openapi/pluggy-api.json) usa `next` como query completa em itens, transações e investimentos v2. Contas e faturas usam número de página. A coleta é sequencial, renova a chave uma vez em 401 e respeita [Retry-After](https://docs.pluggy.ai/pt/docs/developer-tools/rate-limits) em 429. Consultar o status evita consumir uma nova sincronização sujeita aos [limites do Open Finance](https://docs.pluggy.ai/pt/docs/open-finance/rate-limits). A coleta é manual e não expõe receptor público de webhooks.
- No [contrato de transações](https://docs.pluggy.ai/pt/docs/products/transactions), compras no cartão aumentam a dívida e chegam positivas. Pagamentos e estornos chegam negativos. O mapeamento inverte apenas CREDIT (conta cartão), mantendo o sinal de BANK. Usa o valor na moeda da conta, recusa conversão ausente, preserva PENDING/POSTED e usa o dia em São Paulo. A chave externa é o ID Pluggy da transação. O dump mantém os valores originais, inclusive providerId para conferir reconexões.

## Fase 3 — Extratos bancários e faturas de cartão

| Data | Decisão | Por quê |
|---|---|---|
| 15/12/2026 | **Reaproveita `institutions`, `accounts` (com novo `AccountKind::CreditCard` e metadados bancários/cartão) e `import_batches`/`import_rows` (`ImportKind::BankStatement`), mantendo movimentações bancárias/cartão em tabelas próprias (`bank_movements`, `credit_card_statements`, `statement_balance_checks`).** | Preserva 100% o livro-razão de investimentos (`transactions`, `positions_daily`, `services/ledger.rs` e `services/balances.rs`) sem poluir `/transactions` com centenas de compras/rendimentos diários, ao mesmo tempo em que compartilha o catálogo de contas, o fluxo `prévia → confirmar`, `locked_fields` e a auditoria por trigger. |
| 15/12/2026 | **Convenção única de sinais em `bank_movements.amount`:** positivo (`+`) para entradas em conta, pagamentos recebidos no cartão e estornos; negativo (`-`) para saídas em conta, compras no cartão e IOF. | Alinha-se nativamente ao OFX (`BANKMSGSRSV1` e `CREDITCARDMSGSRSV1`), unifica a conferência de saldo entre bancos e cartões (`reported_total` do cartão negativo como `LEDGERBAL`) e simplifica a conciliação futura com o Pluggy (`source = file \| pluggy \| manual`). |
| 15/12/2026 | **Parsers puros com detecção automática pelos bytes em `crates/importers/src/statements/`** (OFX banco, OFX cartão, CSV cartão Inter, CSV conta Mercado Pago e PDF fatura Mercado Pago via `pdf-extract`). Texto tenta UTF-8 antes de Windows-1252. | Mesmo declarando `CHARSET:1252`, arquivos OFX reais de cartões gravam UTF-8; tentar UTF-8 primeiro evita mojibake sem perder fallback Windows-1252. Manter os parsers no crate puro mantém os testes sintéticos instantâneos e sem banco. |
| 15/12/2026 | **Chave de dedupe estável `SHA-256("{account_id}:{seed}")` sensível a ocorrência:** OFX cartão inclui `FITID + data + valor + descrição + ocorrência` (separa parcelas e compra+IOF com mesmo `FITID`); CSV Inter usa `(data, valor, descrição, tipo) + ocorrência` (preserva compras idênticas no mesmo dia e deduplica períodos sobrepostos); CSV Mercado Pago inclui `REFERENCE_ID + data + valor + ocorrência` (separa pagamento e reembolso com mesmo `REFERENCE_ID`). | Evita colapsar lançamentos legítimos com identificadores repetidos pelo banco e garante idempotência total ao reimportar arquivos iguais ou sobrepostos. |
| 15/12/2026 | **Conferência de saldo de cartão soma ciclos `<= cycle_month`** (em vez de `posted_on <= as_of_date`), e o `<BALLIST>` `RENDIMENTO LIQUIDO` do OFX bancário vira um lançamento `Interest` no fim do período com chave `ofx_yield:{AAAA-MM}` (ver linha de 16/12). | Parcelas futuras em faturas (ex.: PDF Mercado Pago) mantêm a data da compra original anterior ao ciclo; somar por ciclo faz cada fatura fechar no centavo contra o total reportado. Evitar lançamento sintético para `<BALLIST>` impede duplicação em exportações OFX com períodos sobrepostos e mantém paridade com o Open Finance. |
| 15/12/2026 | **Transferências internas marcadas (`is_internal_transfer`) e pareadas (`transfer_group_id`) em `services/statements/transfers.rs` dentro da transação protegida por `lock_statement_imports`:** pagamento de fatura ↔ pagamento recebido no cartão (±3 dias, priorizando mesma instituição), Pix próprio entre contas (±1 dia exigindo `owner_name` configurado e titular em ao menos uma ponta sem terceiro conflitante, com comparação estrita em `names_match` e palavra inteira `"pix"`) e reservas/caixinhas (`Aplicação/Resgate RDB`, `CDB Porquinho`, `Dinheiro reservado`/`Dinheiro retirado`). Passos de pareamento respeitam `locked_fields`, e excluir ou desmarcar uma ponta desvincula automaticamente a contraparte. | Evita dupla contagem como receita ou despesa, impede falso pareamento de Pix com terceiros e mantém integridade transacional e respeito a edições manuais. |
| 15/12/2026 | **Ligação Pluggy → `accounts`/`credit_card_statements`/`bank_movements` (`services/pluggy/sync.rs`, `statements:sync-pluggy` offline, `SyncPluggy` diário às 08:45 BRT e `POST /connections/syncs`):** contas locais ganham `pluggy_account_id` (religado automaticamente em reconexões por número/instituição), faturas ganham `external_id` (`bill.id`) e `closing_day`/`due_day` alimentam `derive_card_cycle_month`, e `bank_movements` ganha `pluggy_transaction_id` dedicado (preservado mesmo quando `external_id` guarda FITID) e `status` (`posted` \| `pending`). | Reaproveita `providers::pluggy::imported_entry`, garante idempotência tanto em reconexões quanto em qualquer ordem de importação (`arquivo → Pluggy` ou `Pluggy → arquivo`) e mantém o mesmo pipeline entre sync online e replay de dump offline. |
| 15/12/2026 | **Data canônica de movimentações e dedupe bidirecional arquivo × Pluggy (`services/pluggy/matching.rs`, `confirm.rs`, `sync.rs`):** contas bancárias usam a data civil em `America/Sao_Paulo`; cartões de crédito preservam a data oficial do arquivo quando importados por arquivo e o dia local em `America/Sao_Paulo` no Pluggy, adotando `(cycle_month, installment_number, installment_total)` como chave canônica de parcelas. O casamento cruzado (nas duas ordens, com valores arredondados em `round_dp(2)`) prioriza `pluggy_transaction_id`/`external_id`/`providerId`, depois parcelas por `compra + n/m + ciclo` (com tolerância de `R$ 0,01` para arredondamento de IOF/NuPay), depois data `±2d` + descrição/contraparte/tipo especial, e por fim fallback de **data e valor exatos e únicos** (`0d`, contagem 1-para-1). | Resolve diferenças reais de emissores (nome fantasia × razão social, `"Pagamento Fatura"`, data da compra em BRT × data de liquidação `DTPOSTED`/UTC, parcelas NuPay e arredondamento de 1 centavo em IOF) sem criar duplicatas nem exigir regras específicas por cliente. |
| 15/12/2026 | **Isolamento de pendentes (`PENDING`), saldo inicial derivado e subcontas de reserva/cofrinhos:** lançamentos `PENDING` nunca entram em totais definitivos (`inflows`, `outflows`, `computed_balance`, faturas ou pareamento), aparecem apenas no filtro `"Pendentes"` e no comprometido total de cartões (`display_balance = posted + pending`, equivalente ao `usedAmount` da Pluggy), são promovidos no lugar ao virar `POSTED` mesmo com troca de ID e sofrem soft-delete quando somem do retorno da Pluggy. Diferenças pré-históricas são ajustadas por um lançamento idempotente `Adjustment` (`opening_balance`, `is_internal_transfer = true`, `statement_id = None`); cofrinhos (`bankData.reservedBalances`) e caixinhas RDB ativas são sincronizados como subcontas `AccountKind::Savings`, descartando espelhos/rendimentos de cofrinho vazados na conta corrente. | Mantém o princípio de saldo derivado de lançamentos fazendo o saldo exibido bater no centavo com a Pluggy, evita poluição das receitas/despesas definitivas por autorizações transitórias e separa claramente saldo disponível de reservas. |
| 15/12/2026 | **Conferência offline `statements:reconcile-pluggy` (`services/pluggy/reconcile.rs`):** recorta a comparação pela janela coberta pelos arquivos de cada conta, separando `Fora do período (anterior / posterior)`, `Parcelas futuras (PENDING)`, `Pendentes em aberto`, vazamentos de cofrinho, deslocamentos esperados de data em cartão e arredondamentos de `R$ 0,01` das divergências reais (data, valor e sinal), gravando relatório em `.superpowers/sdd/fase-3/conferencia-pluggy.md`. | Permite auditar a fidelidade do Open Finance contra extratos reais separando ruído estrutural (datas de liquidação, pré-histórico, parcelas futuras e pendentes) de problemas reais de parser ou conciliação. |
| 16/12/2026 | **Data de parcela de cartão = data em que a parcela entra na fatura (fechamento).** Parcela 1 fica na data da compra; da 2 em diante, na data de fechamento da fatura. O OFX do Nubank já traz assim; no PDF do Mercado Pago (que mostra a data da compra) usamos o fim de "Consumos de … a …". A chave de dedupe do PDF continua usando a data da compra. | É a mesma data que a Pluggy usa no Mercado Pago, e põe cada parcela no mês em que ela pesa no bolso, em vez de empilhar todas no mês da compra. |
| 16/12/2026 | **O arquivo manda, em qualquer ordem.** Quando um arquivo casa com um lançamento que veio antes da Pluggy, a linha vira `source = file` com data, valor, tipo e descrição do arquivo, guardando o id Pluggy em `pluggy_transaction_id`; o sync seguinte só enriquece linhas de arquivo. Importar no `confirm` recalcula o saldo inicial derivado e avisa se ele mudou. | Importar arquivos antes ou depois da Pluggy tem de dar exatamente os mesmos lançamentos e saldos, e um segundo sync não pode mudar nada. |
| 16/12/2026 | **Lote multi-rendimento sem arquivo fica inteiro, marcado `reserve_yield_batch`.** O Mercado Pago manda o rendimento da conta e os dos cofrinhos no mesmo instante. Com arquivo, só o que casa fica na conta e os outros são descartados; sem arquivo, guardamos todos marcados e a importação do arquivo apaga (soft-delete) os que não casarem. | Antes o sync guardava o primeiro do lote, que costumava ser de um cofrinho, e o saldo inicial derivado escondia o erro. |
| 16/12/2026 | **Rendimento do `<BALLIST>` do Nubank é lançamento `Interest` no fim do período, chave por conta e mês (`ofx_yield:AAAA-MM`).** Exportação nova do mesmo mês substitui valor e data. | O rendimento compõe o `LEDGERBAL` mas não vem como transação nem na Pluggy; deixá-lo de fora jogava o valor no saldo inicial e distorcia o histórico mês a mês. Na conferência aparece como "só arquivo", explicado. |
| 16/12/2026 | **Cofrinhos/caixinhas seguem como subcontas com saldo informado pela Pluggy (um ajuste "Saldo inicial"), sem histórico próprio.** | Montar o histórico pelas transferências conta → cofrinho não fecha: a Pluggy não diz para qual cofrinho foi cada "Dinheiro reservado" quando o nome falta, os rendimentos dos cofrinhos só aparecem misturados no lote da conta, e no Nubank as caixinhas vêm como CDBs sem movimentação. Fica para quando houver extrato por cofrinho. |

## Correções de 16/12/2026 — patrimônio total, cripto da OKX e banco real na Pluggy

| Data | Decisão | Por quê |
|---|---|---|
| 16/12/2026 | **Patrimônio total = investimentos com preço + saldo das contas (correntes, cofrinhos, caixinhas e caixa das corretoras) − saldo devedor dos cartões.** Conta com extrato (`bank_movements` não excluídos) usa só o extrato; conta sem extrato usa os lançamentos de caixa de `transactions`. Conta corrente/cofrinho soma só o que está `posted`; cartão entra como passivo com `posted + pending` (fatura aberta e parcelas futuras, o `usedAmount` da Pluggy). A Visão geral mostra a divisão Investimentos · Contas · Cartões, e o `portfolio_summary` do MCP segue a mesma regra (`cash`, `card_debt`). | Os saldos dos bancos passaram a vir da Pluggy e não entravam no total. Escolher uma fonte por conta impede contar em dobro um saldo inicial manual e o extrato da mesma conta. A dívida do cartão já foi assumida, mesmo a parcela que vence depois. |
| 16/12/2026 | **No histórico do patrimônio, o "Saldo inicial (anterior ao histórico)" do extrato (`category = opening_balance`) entra no primeiro dia do gráfico**, e as parcelas futuras do cartão entram no dia de hoje. | Esse saldo já existia antes do primeiro lançamento importado; datá-lo no dia da sincronização (caso dos cofrinhos, que só têm esse lançamento) criaria um "ganho" de milhares de reais na variação de 6 meses. |
| 16/12/2026 | **O banco de um item Pluggy vem das contas, não do conector:** primeiro o código COMPE de `bankData.transferNumber` (077 Inter, 260 Nubank, 323 Mercado Pago…), depois `marketingName`/`name` de alguma conta, e só então o nome do conector, se não for o agregador "Meu Pluggy". O nome é canonizado para casar com as instituições existentes e gravado em `pluggy_items.institution`. Reconectar pelo "Meu Pluggy" não sobrescreve o banco já descoberto. | Com o conector "Meu Pluggy", `item.connector.name` é "MeuPluggy" para todos os bancos; cartões não trazem `bankData`, por isso o banco detectado vale para o item inteiro. |
| 16/12/2026 | **Contas novas da Pluggy recebem nomes legíveis** ("Conta Inter", "Cartão Nubank", "Caixinhas Nubank", "Cofrinho Viagem"). Contas criadas por sync antigo sob "MeuPluggy" (origem `import_pluggy`, sem edição manual) passam para a instituição real e ganham o nome novo; contas com `manually_edited = true` não mudam de nome nem de instituição. | O nome cru da Pluggy ("GOLD", "BANCO INTER") e o prefixo "MeuPluggy — …" não diziam de qual banco era cada conta. |
| 16/12/2026 | **Cotação cripto da CoinGecko de hora em hora (`35 * * * *`) e logo após cada sincronização da OKX** (agendada ou pelo botão): o job `okx.sync` enfileira `SyncCoinGeckoQuotes` ao terminar. | O job rodava uma vez por dia às 08:35; o BTC criado pela OKX às 08:40 ficou "Sem preço" até o dia seguinte. Cripto negocia 24 h; ~720 chamadas por mês cabem no plano Demo. |
| 16/12/2026 | **A sync da OKX lê também a conta funding (`asset/bills-history`), as conversões (`asset/convert/history`) e os PIX (`fiat/deposit-order-history`/`withdrawal-order-history`).** Conversão e compra da funding com os dois lados (mesmo tipo e instante) viram execuções sintéticas e passam pelo mesmo cálculo dos fills; PIX vira aporte/saque BRL e é ignorado se o mesmo valor já veio no histórico de depósitos ou saques em até 1 dia; conversão e compra da funding que repetem uma execução do trading (mesmo ativo, lado e quantidade em até 2 min) são ignoradas. Falha nesses endpoints vira aviso, não erro. | As compras feitas pelo OKX Pay/"Comprar cripto" e o PIX de entrada não aparecem no trading; por isso o BTC e o BRL do razão não batiam com a OKX. A disponibilidade varia por região. |
| 16/12/2026 | **Depois da conciliação, o que ainda divergir vira ajuste automático rastreável:** `position_adjustment` (quantidade = total da OKX em trading + funding + Earn) para cripto e `balance_adjustment` (diferença) para BRL, com origem `import_okx`, nota "Ajuste automático…" e chave idempotente `okx:{conta}:align:{moeda}:{alvo}:{calculado}` (BRL usa a diferença no lugar do calculado; histórico que chega depois do ajuste no mesmo dia ganha ajuste novo). Moedas com pendência que se resolve sozinha (PTAX faltando, depósito cripto sem custo) ficam de fora. O custo estimado mantém o PM do que já havia e usa a cotação de mercado (ou PTAX para stablecoin) para a diferença. O relatório guarda a lista em `aligned` e a conciliação final já reflete o ajuste. | A API não expõe todo o OKX Pay (o histórico `fiat/buy-sell/history` é só para institucionais das Bahamas). Um ajuste explícito, auditável e que não duplica em syncs repetidos é melhor do que posição errada; apagar o ajuste à mão impede que ele volte com o mesmo saldo. |
| 16/12/2026 | **Stablecoins (USDT, USDC) ficam como cripto com cotação da CoinGecko** (`tether`, `usd-coin`, já mapeados), cotadas em BRL direto. | A CoinGecko devolve o preço em reais; não precisa converter pela PTAX. |

## Correções de 16/12/2026 — saldos na página de Contas e OKX Pay

| Data | Decisão | Por quê |
|---|---|---|
| 16/12/2026 | **A página de Contas usa a mesma regra de saldo da Visão geral (`services::balances::current`):** conta com extrato usa só o extrato, conta sem extrato usa os lançamentos de caixa, cartão é `posted + pending` como dívida. A função foi movida de `overview::cash` para `balances` e as duas telas chamam a mesma. Em conta com extrato, a tela não oferece "Informar saldo real/Entrada/Saída" (o lançamento manual seria ignorado) e leva às movimentações. | A página só lia `transactions` e mostrava "Sem saldo" para tudo que veio da Pluggy. |
| 16/12/2026 | **O "Saldo inicial (anterior ao histórico)" aparece em Movimentações como saldo, não como transferência:** título "Saldo da caixinha" (subconta `savings`) ou "Saldo anterior ao histórico", sem a etiqueta "Transf. interna", valor sem sinal e "saldo de partida" no lugar da data. Os cálculos não mudam. | Com a etiqueta "Transf. interna" e data "Hoje", o saldo de cofrinhos parecia uma entrada de dinheiro do dia. |
| 16/12/2026 | **Carteira cripto sem API (OKX Pay) tem saldo informado à mão por moeda (`POST /accounts/{conta}/holdings`):** cada envio grava `position_adjustment` (origem `manual`, nota "Saldo informado à mão: quantidade (antes X, diferença Y)") que define a quantidade da moeda naquela conta. Mesmo saldo outra vez não grava nada (vale o último ajuste mesmo antes do recálculo terminar). O ativo é criado se não existir (classe cripto, `price_source = coingecko`, mapeamento BTC/ETH/USDT/USDC/SOL já usado; USDG desde a entrada abaixo). Custo total é opcional; sem ele, o preço médio do ajuste é o PM atual do ativo ou a última cotação. Depois do envio, enfileira `RecalculatePositions` e `SyncCoinGeckoQuotes`. A conta mostra as moedas e o valor de mercado delas. | A API da OKX não expõe o OKX Pay, e o dinheiro que saiu da exchange para lá (`balance_adjustment` automático de −1.599,45) sumia do patrimônio. Definir a quantidade (em vez de somar) é o que o usuário vê no app e torna o envio idempotente. |

## 16/12/2026 — USDG (Global Dollar) e piso das stablecoins

| Data | Decisão | Por quê |
|---|---|---|
| 16/12/2026 | **USDG é cotado pela CoinGecko (id `global-dollar`)**, no mesmo catálogo `providers::coingecko::KNOWN_COINS` (símbolo, id, nome) que BTC/ETH/USDT/USDC/SOL. Conferido em 16/12/2026 com `GET /api/v3/search?query=USDG` (1º resultado `global-dollar`, "Global Dollar", rank 28) e `simple/price?ids=global-dollar` (BRL 5,77 / USD 0,99995). A OKX também tem ticker público sem autenticação (`/api/v5/market/ticker?instId=USDG-USDT` e `USDG-BRL`), mas não foi usada. | A CoinGecko já é a fonte das outras cripto, tem histórico de 365 dias (`market_chart`) e a logo vem pelo mesmo `SyncCoinGeckoLogos`. Uma segunda fonte cripto só para uma stablecoin traria outro cliente, outra cota e outro caminho de falha sem ganho de precisão. |
| 16/12/2026 | **Cripto de símbolo conhecido cadastrada sem fonte (`price_source = none`) é corrigida sozinha** (`quotes::coingecko::adopt_known_coins`): passa a `coingecko` e, se o nome for igual ao símbolo, ganha o nome de exibição. Roda no início de cada `SyncCoinGeckoQuotes` e a cada "Informar saldo atual" (que também enfileira a busca de logo quando algo mudou). | Um USDG digitado como "Outra moeda" antes de entrar no catálogo não pode ficar sem preço para sempre. |
| 16/12/2026 | **Piso das stablecoins de dólar (USDT, USDC, USDG): 1 USD × PTAX** como candidato `usd_peg` na view `market_prices_brl` (migração `2026_12_16_100800`, `CREATE OR REPLACE` para manter o GRANT da role do MCP). Tem a menor prioridade (5), então só vale no dia em que a fonte cripto não trouxe cotação (ou com a CoinGecko sem chave). | Evita "Sem preço" e patrimônio subcontado por falha da CoinGecko; o desvio da paridade dessas moedas é de centésimos, menor que o erro de deixar o saldo fora do total. |

## 16/12/2026 — Menu lateral e perfil

| Data | Decisão | Por quê |
|---|---|---|
| 16/12/2026 | **Toda a navegação fica no menu lateral** (`lib/navigation.ts`, grupos Acompanhar / Organizar / Importar, com ícones e o item mais específico ativo). No computador (≥ 1024 px) é fixo à esquerda, preto como o topo, e pode ser recolhido para só ícones (salvo em `localStorage`). No celular vira gaveta (`<dialog>` modal): abre pelo botão de menu, fecha ao navegar, com ESC ou tocando fora, e devolve o foco ao botão. O modal "Mais opções" e o botão "⋯" (que só tinha links de navegação) saíram de todas as telas; não havia barra inferior de navegação, só o botão fixo "Nova transação", que continua. | Um lugar só para navegar, sem esconder metade das páginas atrás de um "⋯". |
| 16/12/2026 | **O topo tem só o tema e o perfil.** O perfil mostra iniciais, nome e e-mail dos cabeçalhos `Remote-Name`/`Remote-Email` que o Authelia já repassa pelo Caddy (sem eles, o login) e links para `{AUTH_PORTAL_URL}/settings/two-factor-authentication` e `{AUTH_PORTAL_URL}/logout` (rotas do portal do Authelia 4.39). Sem `AUTH_PORTAL_URL`, os links não aparecem. O botão de ocultar valores fica no título da página (onde estava o "⋯") ou no resumo. | O app não tinha logout: a sessão é do Authelia, então sair e gerenciar 2FA são telas dele. |

## 16/12/2026 — conta fora do patrimônio

| Data | Decisão | Por quê |
|---|---|---|
| 16/12/2026 | **Conta pode ficar fora do patrimônio (`accounts.excluded_from_net_worth`, padrão `false`).** Ela continua na página Contas e em Movimentações com o selo "Fora do patrimônio", mas não entra no patrimônio total, em "Contas", no "Saldo disponível" de Lançamentos, no total da página Contas nem no histórico. Posições de investimento guardadas nela também saem (a posição consolidada no CPF menos a parte da conta, dia a dia). A Visão geral mostra o valor à parte ("Guardado para terceiros … (fora do total)") e o `portfolio_summary` do MCP aplica a mesma regra, com o valor em `set_aside`. | Caso real: a "Caixinhas Nubank" guarda dinheiro de outra pessoa. O filtro vale para o histórico inteiro, inclusive o passado, para marcar ou desmarcar não criar um salto no gráfico nem na variação de 6 meses. O preço médio do CPF (IR) e a Carteira não mudam. |
| 16/12/2026 | **O switch "Contar no patrimônio" é um sub-recurso (`PUT /accounts/{conta}/net-worth`), não o PATCH da conta.** Muda só a flag, sem `manually_edited` nem `locked_fields`; a sync do Pluggy/OKX nunca grava essa coluna. Ao criar conta manual, a opção vem no próprio formulário. | O PATCH marca a conta como editada à mão, o que congelaria nome e instituição vindos do Pluggy. A flag é escolha do usuário e tem de sobreviver a qualquer sincronização. |
