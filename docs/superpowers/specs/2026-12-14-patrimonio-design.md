# Patrimônio — design

Data: 14/12/2026 · Status: rascunho para aprovação · Domínio: `higorlino.dev`

## 1. Intenção

Sistema pessoal (um único usuário) para controlar **todo** o patrimônio — B3, caixinhas CDI, bancos, cripto, moedas,
"outros" — que funciona como uma planilha feita à mão: tudo é editável, a importação automática só preenche o que
der, e **a edição manual sempre prevalece**. Cada número mostra a fórmula, as entradas e a data dos dados. O Claude
lê tudo via MCP (somente leitura).

### Objetivos
- Fonte única e confiável da posição, custo, preço médio (regra da Receita), proventos e rentabilidade.
- Importação idempotente das planilhas da B3 com prévia e fila de revisão.
- Indicadores fundamentalistas e quantitativos calculados localmente, com "como foi calculado".
- Rodar no servidor Oracle Always Free sem custo e sem ocupar mais de ~2 GB fixos.

### Não objetivos
- Enviar ordens, logar em corretora/banco com credenciais do usuário, recomendar investimento.
- Cotação em tempo real (o plano gratuito do brapi tem ~30 min de atraso).
- Multiusuário.

### Anti-objetivos (falharia mesmo "funcionando")
- Reimportação que duplica ou sobrescreve edição manual.
- Descarte silencioso de linha não reconhecida.
- Qualquer passo que gere cobrança na Oracle ou no GitHub; qualquer alteração no container `portfolio`.
- Visual genérico de IA (ver §9).
- Contornar bloqueio de site ou termos de uso (inclusive coleta automática proibida).

## 2. Restrições levantadas (documentação lida em 14/12/2026)

| Item | Fato verificado | Consequência |
|---|---|---|
| Laravel for Rust | crate `laravel-rust` **0.3.0** (08/12/2026), beta, MSRV Rust 1.99, Axum/Tokio. Tem Inertia (starter React), filas `redis`, scheduler (`schedule:run` por minuto / `schedule:work`), auth por sessão + bcrypt, rate limit, `/up`, migrações Postgres, helpers de teste. **Sem 2FA/TOTP.** SSR desligado por padrão. | Fixar 0.3.0 no Cargo.lock. Troca manual para o adaptador Vue do Inertia v3 (não documentada). 2FA vai para o Authelia. |
| brapi.dev (grátis) | **1.000 req/mês**, 1 ticker/req, 1 req simultânea, delay ~30 min, histórico 3 meses, sem câmbio/cripto. Cobre ações, FIIs, ETFs, BDRs, `^BVSP`. IFIX não confirmado. Termos de 09/12/2026 proíbem redistribuir. | ~15 tickers + 2 índices ≈ 360 req/mês na rodada diária; ~640 sobram para "atualizar agora". |
| B3 COTAHIST | Arquivos existem (`COTAHIST_D11122026.ZIP` OK). A página proíbe **"coleta automatizada… para quaisquer finalidades"**; uso pessoal permitido. | Sem download automático. Usuário baixa no navegador e importa (backfill e correção). |
| GitHub | Repo **público** → runners `ubuntu-24.04-arm` gratuitos. GHCR gratuito. | Build arm64 nativo no Actions. Nada de segredo/dado real no Git. |
| Authelia | v4.39.28; `forward_auth` com `/api/authz/forward-auth`; sessão em memória sem Redis; SQLite; regras `bypass` por `resources`. | Serviço compartilhado do servidor (fora do projeto). |

A verificar antes de usar (na fase correspondente): CoinGecko (termos/chave demo), BCB SGS/Olinda, CVM Dados Abertos,
FNET, rmcp (versão/transport), Beszel com Podman rootless, imagem arm64 do Authelia, cota do Object Storage
Always Free, layout do COTAHIST, IFIX no brapi, legislação de IR vigente (JCP/dividendos 2026).

## 3. Abordagens consideradas

- **A (escolhida): um binário do app em 3 papéis + MCP separado.** Mesma imagem roda `web`, `worker` e `scheduler`.
  MCP é binário próprio (rmcp) no mesmo workspace, reusa o crate de domínio e conecta com **role Postgres somente
  leitura**. Isola vazamentos; "somente leitura" garantido pelo banco.
- B: tudo num processo, MCP como rota. Economiza ~50–80 MB, mas somente leitura vira convenção e um vazamento derruba tudo.
- C: serviço Python para quant. Descartada: mais um runtime e mais RAM; Rust resolve.

2FA: considerado TOTP dentro do app (`totp-rs`); escolhido **Authelia compartilhado** porque o servidor terá outros
sistemas privados (um login para todos, públicos intocados).

Firecrawl: considerado sob demanda na VM; escolhido **notebook em casa** (Debian, 4 GB, 24h ligado) via WireGuard,
tirando o Playwright da VM. SearXNG vai junto.

## 4. Arquitetura

```
Internet ──443──> Caddy (host, já existe)
  auth.higorlino.dev        → 127.0.0.1:9091  authelia        (serviço compartilhado "auth")
  patrimonio.higorlino.dev  → forward_auth authelia → 127.0.0.1:8090 patrimonio-web
  patrimonio.higorlino.dev/mcp* → (sem authelia, bearer) → 127.0.0.1:8091 patrimonio-mcp
  status.higorlino.dev      → forward_auth authelia → 127.0.0.1:8092 beszel hub
  (portfolio continua em :80 / 127.0.0.1:8080, intocado)

Rede Podman "patrimonio-internal" (internal=true, sem saída):
  patrimonio-db (PostgreSQL)   patrimonio-redis
  web / worker / scheduler / mcp também ligados a ela
Rede "patrimonio-egress" (com saída): web, worker, scheduler (APIs externas). MCP não tem saída.

WireGuard wg0 (10.77.0.1 VM ⇄ 10.77.0.2 notebook; notebook disca, keepalive)
  worker → 10.77.0.2:3002 Firecrawl · 10.77.0.2:8888 SearXNG
  firewalld: zona do wg0 só aceita o handshake; notebook não alcança serviços da VM.
```

### Workspace Rust
- `crates/domain` — puro, sem IO: preço médio, lucro realizado, IR, CDI, TWR/XIRR, risco, indicadores, scores.
  Decimal (`rust_decimal`), nunca float para dinheiro; f64 só em estatística (vol, correlação).
- `crates/providers` — trait por fonte (`QuoteProvider`, `FxProvider`, `SeriesProvider`, `FundamentalsProvider`,
  `NewsProvider`), implementações brapi, BCB, CoinGecko, CVM, RSS/FNET, Firecrawl, SearXNG. Cache, retry com
  backoff, limite de taxa, orçamento de cota (brapi).
- `crates/importers` — B3 Posição/Movimentação (xlsx via `calamine`), COTAHIST (largura fixa).
- `app/` — Laravel Rust (rotas, Inertia, jobs, scheduler, migrações).
- `mcp/` — servidor rmcp Streamable HTTP, bearer token.
- `resources/js` — Vue 3 + TS + Inertia v3 (Vue), Vite, Tailwind.

### Containers e orçamento (sempre ligados)

| Container | Imagem | MemoryMax | CPUQuota | Porta |
|---|---|---|---|---|
| patrimonio-db | postgres:18 (alpine, arm64, tag fixa) | 512M | 50% | — |
| patrimonio-redis | redis:8 (alpine, tag fixa) | 96M (maxmemory 64mb) | 20% | — |
| patrimonio-web | ghcr.io/…/patrimonio | 256M | 50% | 127.0.0.1:8090 |
| patrimonio-worker | mesma | 384M | 80% | — |
| patrimonio-scheduler | mesma (`schedule:work`) | 64M | 10% | — |
| patrimonio-mcp | ghcr.io/…/patrimonio-mcp | 96M | 25% | 127.0.0.1:8091 |
| patrimonio-beszel (hub+agent) | henrygd/beszel(+agent) | 96M | 20% | 127.0.0.1:8092 |
| **Total patrimônio** | | **~1,5 GB teto** (uso real esperado ~600–900 MB) | | |
| auth-authelia (compartilhado) | authelia/authelia:4.39.28 | 128M | 25% | 127.0.0.1:9091 |

Sob demanda: `patrimonio-backup` (oneshot, 128M). Ollama: Quadlet presente mas desabilitado (fora da VM se usado).
Notebook: Firecrawl (api, worker, playwright, redis) + SearXNG com limites próprios (~3 GB somados).

Limites: `MemoryMax=`/`CPUQuota=` em `[Service]` **e** `--memory` via `PodmanArgs` (OOM dentro do container).
README inclui o drop-in `Delegate=cpu cpuset io memory pids` para `user@.service` (OL9 só delega memory/pids por
padrão; sem isso CPUQuota não vale em rootless).

### PostgreSQL (512 MB)
`shared_buffers=128MB` (25% do limite), `effective_cache_size=256MB`, `work_mem=4MB` (20 conexões × sorts
pequenos), `maintenance_work_mem=32MB`, `max_connections=20` (web 6, worker 6, scheduler 2, mcp 3, backup/admin 3),
`random_page_cost=1.1` (block volume SSD), `wal_compression=on`, `jit=off` (economiza RAM/CPU em queries curtas).
Roles: `patrimonio_app` (dono), `patrimonio_ro` (SELECT só no schema necessário; usado pelo MCP).

### Redis
`maxmemory 64mb`, `maxmemory-policy noeviction` (filas não podem ser despejadas; cache usa TTL curto),
`appendonly yes`, `appendfsync everysec`.

## 5. Modelo de dados (PostgreSQL)

Convenções: `id bigint identity`; `created_at/updated_at timestamptz`; valores monetários `numeric(20,8)`,
quantidades `numeric(28,10)`; `currency char(3)`; datas de negócio `date` em America/Sao_Paulo.
Toda tabela editável tem `origin` (`import_b3 | import_cotahist | manual | api | system`), `manually_edited bool`,
`locked_fields text[]` (campos editados à mão; importação nunca os toca) e `deleted_at` (exclusão lógica).

**Cadastro**
- `institutions` (nome, tipo: banco | corretora_br | corretora_ext | exchange | carteira | outro, país, notas)
- `accounts` (institution_id, nome, moeda base, tipo)
- `assets` (símbolo, nome, classe: acao | fii | etf | bdr | renda_fixa | caixinha_cdi | cripto | moeda | outro,
  moeda, setor, cnpj, código CVM, `is_financial` (bancos/seguradoras → n/a em EV/EBITDA e Altman), fonte de preço:
  brapi | coingecko | cdi_calc | manual | none, categoria IR)
- `fixed_income_terms` (asset_id, indexador CDI/IPCA/pré, % ou taxa, vencimento, regime IR: regressivo | isento,
  IOF bool) — usado por caixinhas e renda fixa.

**Movimento**
- `transactions` (account_id, asset_id?, tipo: compra | venda | provento_dividendo | provento_jcp |
  provento_rendimento | aporte | resgate | transferencia_saida | transferencia_entrada | taxa | desdobramento |
  grupamento | bonificacao | ajuste_saldo | juros; data negócio, data liquidação, quantidade, preço, valor bruto,
  custos, impostos retidos, moeda, câmbio usado, `transfer_group_id`, `ratio` (eventos), `import_row_hash` único
  parcial, notas + campos de origem/edição)
- `manual_valuations` (asset_id, account_id, data, valor, moeda, nota) — histórico de "outros"/sem cotação.

**Derivados (recalculáveis, nunca editados)**
- `position_lots` / `positions_daily` (asset, account, data, quantidade, custo total, preço médio)
- `realized_gains` (transaction_id venda, qtd, receita líquida, custo, resultado, mês, categoria IR, day trade?)
- `portfolio_daily` (data, valor por classe/instituição/moeda em BRL e USD, aportes líquidos, cota TWR)
Recalculo incremental a partir da data da transação alterada (job na fila).

Preço médio: **por ativo no CPF (todas as contas juntas)**, como a Receita; posição exibida por conta também.
Compra: `pm = (qtd·pm + qtd_compra·preço + custos) / (qtd + qtd_compra)`. Venda: reduz qtd, mantém pm, gera
`realized_gains`. Desdobramento/grupamento: qtd × razão, pm ÷ razão. Bonificação: qtd nova ao custo informado
(valor atribuído no fato relevante; campo editável), recalcula pm.

**Mercado**
- `prices` (asset_id, data, abertura, máx, mín, fechamento, volume, moeda, fonte, fetched_at); prioridade
  manual > cotahist > brapi > coingecko.
- `intraday_quotes` (asset_id, preço, `regularMarketTime`, fetched_at) — só o último.
- `fx_rates` (moeda, data, compra, venda, fonte PTAX)
- `series` (código: CDI | SELIC | IPCA | IBOV | IFIX | IPCA_PLUS_x, data, valor, unidade)
- `api_quota` (provedor, ciclo, usadas, restantes, atualizado em) — lido dos headers `RateLimit-*`.

**Importação**
- `import_batches` (tipo: b3_posicao | b3_movimentacao | cotahist, arquivo, sha256 do arquivo, status
  previa | confirmado | descartado, contadores)
- `import_rows` (batch, linha, `row_hash`, bruto jsonb, interpretado jsonb, ação: novo | alterado | duplicado |
  nao_reconhecido | erro | conflito_manual, alvo, status da revisão)
- Hash da linha = sha256 dos campos normalizados (data, movimentação, produto, qtd, preço, valor, entrada/saída) +
  ocorrência n (linhas idênticas legítimas no mesmo dia recebem sufixo 1, 2…).
- Posição da B3 vira `b3_position_snapshots` e é **comparada** com a posição calculada (relatório de divergências),
  não sobrescreve lançamentos.

**Fundamentos / FIIs**
- `cvm_companies`, `cvm_statements` (empresa, período, DFP/ITR, conta, descrição, valor, versão)
- `fii_monthly_reports` (cnpj, mês, PL, cotas, cotistas, vacância se houver, rendimento por cota…)
- `indicator_values` (asset, código, valor | null, `na_reason`, fórmula, entradas jsonb, data dos dados)

**Notícias**
- `news_sources` (tipo rss | fnet | firecrawl, url, ativo, última ok/erro, robots ok, intervalo mínimo)
- `news_items` (asset_id?, título, fonte, publicado em, link, markdown, resumo extrativo, resumo llm?, `content_hash` único)

**Sistema**
- `settings` (chave/valor jsonb: metas por classe, taxa Bazin, desconto/crescimento Gordon, IPCA+ x%, limite HHI e
  de concentração, reserva de cota brapi, alíquotas IR)
- `allocation_targets` (classe, % alvo)
- `audit_log` (tabela, registro, campo, valor antigo, novo, ator, origem, quando) — via triggers Postgres.
- `job_runs` (job, início, fim, status, erro, estatísticas) — página de Status.

## 6. Fontes e agendamentos (America/Sao_Paulo)

| Job | Quando | Fonte |
|---|---|---|
| Fechamento + IBOV/IFIX | dias úteis 08:30 | brapi (1 ticker/req, sequencial, retry, respeita cota/reserva) |
| CDI, Selic, IPCA, PTAX | dias úteis 08:00 (IPCA mensal) | BCB SGS/Olinda |
| Cripto | 1×/dia + botão | CoinGecko (BRL e USD) |
| Atualizar agora | sob demanda | brapi (avisa se passa da reserva) |
| Notícias | 07:00 e 18:00 | FNET/CVM, RSS RI, RSS portais, depois Firecrawl (notebook) |
| Fundamentos | domingo 03:00 | CVM Dados Abertos (DFP/ITR, informe mensal FII) |
| Backup | diário 03:30 | pg_dump → criptografado (age) → OCI Object Storage (S3 compat.) |
| COTAHIST | manual | upload do arquivo baixado pelo usuário |

CDI diário: SGS série 12 (% a.d.); fator do dia = `1 + taxa_dia × %CDI`. Cada aporte é um lote (idade própria para
IR regressivo 22,5/20/17,5/15% e IOF regressivo nos 30 primeiros dias). "Ajustar ao saldo real" cria
`ajuste_saldo` com a diferença.

## 7. Análises
Todo indicador devolve `{valor | n/a + motivo, fórmula, entradas, data dos dados}` e tem teste unitário com valores
conhecidos.

**Ações.** Valuation: P/L, P/VP, EV/EBITDA, P/SR, DY 12m, payout. Qualidade: ROE, ROIC, margens bruta/EBIT/líquida,
dívida líquida/EBITDA, liquidez corrente, CAGR 5 anos de receita e lucro. Preço justo (referência):
Graham `√(22,5 × LPA × VPA)` (n/a com LPA ou VPA ≤ 0); Bazin `dividendo médio ÷ taxa mínima` (padrão 6%, média dos
dividendos/ação dos últimos 5 anos — minha escolha, configurável); Gordon `D1 ÷ (k − g)` com k e g configuráveis
(n/a se k ≤ g); margem de segurança `(justo − preço) ÷ justo`. Scores: Piotroski (9 critérios clássicos de 2000),
Altman Z original (1968) para indústria e Z'' para não industriais — n/a para bancos/seguradoras; Fórmula Mágica:
rank de EV/EBIT + rank de ROIC dentro do universo escolhido pelo usuário.
n/a típicos: EV/EBITDA em banco, P/L com lucro negativo, dívida líquida/EBITDA com EBITDA ≤ 0.

**FIIs.** P/VP, DY 12m, último rendimento e rendimento por cota, yield on cost, vacância (quando o informe trouxer),
nº de cotistas, liquidez diária (média de volume), consistência (desvio padrão dos rendimentos, meses sem pagar).

**Carteira.** TWR por cotas e XIRR por ativo/classe/instituição/total vs CDI, IBOV, IFIX, IPCA; vol anualizada,
Sharpe e Sortino (livre de risco = CDI), drawdown máximo, beta vs IBOV, VaR histórico 95%, matriz de correlação;
concentração por ativo/setor/classe/moeda/instituição, HHI, alertas por limite; metas por classe e
"onde colocar os próximos R$ X" (só aportes); proventos por mês/ano, média móvel 12m, yield on cost, projeção 12m
(rotulada como estimativa).

**IR (apoio, não substitui contador).** Lucro realizado mensal por categoria: ações (isenção vendas ≤ R$ 20 mil/mês
em swing trade), FIIs, ETFs, BDRs; day trade separado; compensação de prejuízo acumulado por categoria; valor
estimado de DARF só como número de apoio (sem gerar guia). Relatório anual: posição em 31/12 (custo de aquisição) e
proventos por tipo. Alíquotas em `settings`, conferidas contra a legislação vigente na fase 4.

**Gráficos (ECharts).** 1) patrimônio no tempo empilhado por classe + linha de aportes acumulados; 2) rentabilidade
acumulada vs CDI/IBOV/IFIX/IPCA com seletor de período; 3) drawdown; 4) alocação atual vs meta (barras horizontais
com diferença); 5) proventos por mês empilhados por ativo + média 12m; 6) preço por ativo com linha do preço médio e
marcadores de compra/venda/provento; 7) heatmap de correlação; 8) patrimônio por instituição e por moeda.
Nenhuma pizza com mais de 5 fatias.

## 8. Notícias (notebook)
Debian 13 no notebook, Docker Engine + compose oficial do Firecrawl com versão/digest fixados (menos adaptação
que portar para Quadlet; é outra máquina), SearXNG ao lado. Só scrape/crawl/map. Robots.txt, taxa por domínio,
cache, bloqueio → registra e segue. Notebook offline → só fontes Firecrawl pausam; Status mostra.
Resumo: extrativo (lead + primeiros parágrafos); Ollama opcional desligado.

## 9. Painel
Telas: Visão geral, Carteira, Lançamentos, Contas, Ativo, Proventos, Análises, Importar, Configurações, Status.
- Grade: **AG Grid Community** (edição inline, teclado, undo/redo de células, filtros, ordenação, CSV) com tema
  próprio; XLSX gerado no servidor (`rust_xlsxwriter`) porque o export Excel do AG Grid é pago.
- Gráficos: **Apache ECharts** via vue-echarts, import modular — cobre área empilhada, heatmap, marcadores em
  série de preço e tema claro/escuro; uPlot não tem heatmap/barras empilhadas prontos.
- Visual: paleta neutra + um destaque, bordas 1px, sem roxo/gradiente/glow/glass/emoji, tabular-nums à direita,
  verde/vermelho só em variação e sempre com sinal ±. pt-BR (R$ 1.234,56 · 12,3% · dd/mm/aaaa). Claro/escuro.
  Celular: primeira coluna fixa com rolagem horizontal ou cards, navegação inferior, `inputmode="decimal"`.
  Modo privado oculta montantes. Sem Inertia SSR.

## 10. Segurança
- Authelia (senha forte + TOTP/passkey) na frente de tudo exceto `/mcp`. Caddy remove `Remote-*` vindos de fora e
  envia um segredo compartilhado que o app confere; app só escuta em 127.0.0.1. Sessão do Authelia com expiração
  e inatividade.
- MCP: bearer token (hash no app), somente leitura no banco, rate limit no Caddy.
- Segredos: podman secrets (senha do banco, tokens) + `.env` fora do Git; `.env.example` no repo.
- Repo público: `.gitignore` para planilhas reais, dumps, `.env`; seeds fictícios.

## 11. Fases (cada uma termina rodando no servidor, com testes e README atualizado)
1. Esqueleto (workspace, CI arm64 → GHCR, Quadlets base, Authelia, Caddy), modelo de dados, importação B3, lançamentos e edição manual com auditoria, preço médio/lucro realizado, telas mínimas (Importar, Lançamentos, Contas, Carteira) já no design system final.
2. Caixinhas CDI, câmbio, cripto, cotações diárias/atualizar agora, benchmarks, COTAHIST manual.
3. Painel completo e os 8 gráficos.
4. Indicadores CVM e análises quantitativas, IR.
5. Notícias (FNET/RSS + WireGuard + Firecrawl/SearXNG no notebook).
6. Servidor MCP.
7. Monitoramento (Beszel), backups testados com restauração, endurecimento e README final (disco, swappiness=10, como desfazer tudo sem tocar no `portfolio`).

## 12a. Respostas do usuário (14/12/2026)
- **Clientes MCP:** Claude Code e Duet. Autenticação por header `Authorization: Bearer …` (Claude Code aceita;
  conectores do Claude também aceitam headers estáticos). Suporte do Duet a headers a confirmar na fase 6; se ele
  só aceitar OAuth, reabrir a decisão antes de implementar.
- **Exterior:** só BTC e dólar na OKX. Sem ações/ETFs no exterior → nenhum provider de cotação dos EUA.
  OKX = instituição tipo exchange estrangeira; BTC cotado via CoinGecko; dólar como moeda (ou USDT como cripto,
  se for o caso). IR de cripto/exterior entra como apoio com regras configuráveis, conferidas na fase 4
  (legislação mudou em 2023–2025).
- **Histórico:** nada antes da B3. O `saldo_inicial` continua disponível, mas não é prioridade.

## 12a-2. OKX (API v5) — fase 2, opcional e somente leitura
Lido em 14/12/2026 (https://www.okx.com/docs-v5/en/). Assinatura HMAC-SHA256 (headers `OK-ACCESS-KEY/SIGN/TIMESTAMP/
PASSPHRASE`), relógio com tolerância de 30 s. Chave com permissão **só Read** e **IP whitelist** no IP público da VM.
- Saldos: `GET /api/v5/account/balance` (conta de trading; 10 req/2 s; `details[].eq`, `eqUsd`) — verificado.
  Conta funding (`/api/v5/asset/balances`), Simple Earn (`/api/v5/finance/savings/balance`) e avaliação total
  (`/api/v5/asset/asset-valuation`) existem no índice; caminhos/campos a confirmar na fase 2.
- Histórico: `account/bills` (7 dias), `bills-archive` (3 meses), `bills-history-archive` (desde 01/02/2021, arquivo
  gerado sob pedido, 12 pedidos/dia), depósitos/saques, fills. → importação inicial do histórico + sincronização
  diária, entrando como lançamentos com `origin=api` e o mesmo esquema de hash/prévia/revisão da B3.
- Conciliação: saldo da API vs saldo calculado; diferença vira sugestão de `ajuste_saldo` (nunca automático).
- Ao cadastrar a chave, o app consulta a configuração da conta e **recusa a chave se ela tiver permissão de Trade ou
  Withdraw** (campo a confirmar na fase 2). Chave guardada como podman secret.
- Pendente de confirmação do usuário: a regra "fora do escopo: nunca entra na corretora com as minhas credenciais".
  Uma chave de API somente leitura é uma credencial; só implementar com o "sim" explícito.

## 12b. Event sourcing — avaliado e não adotado na forma completa
Adotado o "livro-razão + projeções": `transactions` são os eventos financeiros (fonte da verdade), tudo o que é
posição/PM/lucro/cota é projeção recalculada de forma determinística, e `audit_log` guarda cada edição
(antigo/novo/quem/quando/origem), o que dá histórico, desfazer e "como estava antes da correção". Event store
completo (toda entidade como stream de eventos, comandos, snapshots, replays versionados) foi descartado: a
experiência de planilha (editar qualquer célula do passado) vira eventos compensatórios em cascata, o ORM/migrations
do Laravel for Rust são CRUD, e o ganho real em relação ao livro-razão + auditoria é pequeno para um usuário só.

## 12. Decisões tomadas por mim (corrigíveis)
- **Histórico antes das planilhas da B3** e custos: tipo de lançamento `saldo_inicial` (quantidade + preço médio
  numa data) para posições antigas ou vindas de outra custódia; custos (corretagem/emolumentos) editáveis em cada
  lançamento importado, já que a Movimentação da B3 não os traz.
- **Corrigir posição/preço médio à mão**: feito por um lançamento `ajuste_posicao` (fixa qtd e/ou PM numa data,
  auditado), não editando tabelas derivadas — mantém o recálculo coerente.
- **Vue no Laravel for Rust**: a fase 1 começa com uma prova de conceito (rota Inertia renderizando página Vue, com
  build Vite). Se falhar, paro e consulto antes de qualquer troca de framework.
- **Onde fica a infra compartilhada**: Quadlets e config do Authelia e o arquivo de site do Caddy ficam neste repo em
  `deploy/shared/` e `deploy/caddy/`, com seção própria no README; o Caddyfile principal ganha só
  `import /etc/caddy/sites/*.caddy`, validado com `caddy validate` antes do `reload`.

## 13. Deixado para quem constrói
Nomes exatos de rotas/componentes, fonte tipográfica, cor de destaque (proposta na fase 3), estrutura interna dos
jobs, estratégia de cache, layout das telas dentro das regras do §9. Decisões menores vão para `docs/decisions.md`.
