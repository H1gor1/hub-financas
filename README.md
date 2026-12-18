# Patrimônio

Aplicativo pessoal para importar planilhas da B3, registrar lançamentos e acompanhar a carteira. Usa Laravel for Rust 0.3.0, PostgreSQL, Redis e Vue 3 com Inertia e Vite Plus.

## Desenvolvimento local

Com o PostgreSQL e o Redis de desenvolvimento disponíveis, copie `.env.example` para `.env` na primeira configuração e ajuste `DATABASE_URL` e `REDIS_URL` se usar outras portas. Defina `AUTH_PROXY_SECRET` com um segredo exclusivo da máquina, gerado com `openssl rand -hex 32`, e `AUTH_ALLOWED_USER` com um login local, como `dev`.

```sh
npm ci
cargo run -- key:generate
cargo run -- migrate
npm run dev
```

Configure uma extensão de cabeçalhos no navegador com os valores de `AUTH_PROXY_SECRET` e `AUTH_ALLOWED_USER` do seu `.env`. Aplique a regra de envio de `X-Proxy-Secret` e `Remote-User` somente à origem `http://localhost:8090`, depois abra essa URL.

Para consultar a carteira no terminal, defina as duas variáveis na sessão com os mesmos valores locais e use o comando abaixo. O middleware exige os dois cabeçalhos também em desenvolvimento. `/up` é público para verificações de saúde.

```sh
curl --fail --silent --show-error \
    -H "X-Proxy-Secret: ${AUTH_PROXY_SECRET}" \
    -H "Remote-User: ${AUTH_ALLOWED_USER}" \
    http://localhost:8090/portfolio
```

## Notícias e Status

A página **Notícias** (`/news`) mostra fatos relevantes, proventos e comunicados das ações, FIIs, ETFs, BDRs e criptos que estão na carteira; o detalhe de cada ativo em **Investimentos** traz as três mais recentes. Em **Páginas de RI acompanhadas** você cadastra páginas públicas (https) de comunicados ou relatórios; uma entrada nova aparece quando o conteúdo muda. Os resumos são trechos das próprias páginas, sem LLM, opinião ou recomendação.

A coleta usa o Firecrawl self-hosted do notebook (`FIRECRAWL_URL`, ex.: `http://10.77.0.2:3002`, só pelo WireGuard). Com a variável vazia nada é consultado. Roda às 07:00 e às 18:00 (São Paulo) e no botão **Atualizar notícias**: no máximo 25 ativos, uma busca de 3 resultados por ativo, em sequência, e só lê páginas novas cujo `robots.txt` permite. Site que bloqueia fica registrado e é pulado, sem contorno. Se o notebook estiver desligado, a conexão desiste em 4 s, a rodada termina com o aviso "Notebook Firecrawl indisponível" em `job_runs` e nada mais é afetado.

A página **Status** (`/status`) mostra as últimas execuções de jobs, as cotas de API (brapi, CoinGecko) e se o notebook respondeu na última rodada.

## Conta fora do patrimônio

Para dinheiro que fica numa conta sua mas é de outra pessoa (ex.: uma caixinha), abra a conta na página **Contas** e desligue **Contar no patrimônio**. Ela continua visível, com o selo "Fora do patrimônio", mas sai do patrimônio total, do gráfico de evolução (inclusive o passado) e do `portfolio_summary` do MCP; a Visão geral mostra o valor à parte como "Guardado para terceiros". A sincronização do Pluggy não desfaz a escolha. Detalhes em `docs/decisions.md`.

## Deploy no Oracle Cloud Always Free

### 1. VM, rede e Podman rootless

Reaproveite a VM arm64 e o Caddy do host. Se precisar criar a VM, use `VM.Standard.A1.Flex` na região principal da tenancy, com Oracle Linux 9 arm64 elegível ao Always Free. Some os recursos já usados na conta e mantenha o total em **até 2 OCPUs, 12 GB de RAM e 200 GB de disco**, incluindo os volumes de boot. Para uma única VM, 50 GB de boot são suficientes para começar. Prossiga apenas se a tela de criação indicar elegibilidade Always Free dentro da cota disponível. Se faltar capacidade, aguarde. Use o disco da própria VM para os volumes Podman e mantenha cópias dos backups em um disco que você já usa. [Cotas Always Free da Oracle](https://docs.oracle.com/en-us/iaas/Content/FreeTier/freetier_topic-Always_Free_Resources.htm)

No DNS, aponte os registros A de `patrimonio.higorlino.dev` e `auth.higorlino.dev` ao IPv4 público da VM. Na VCN, permita entrada TCP 80 e 443 na lista de segurança ou no NSG usado pela VM e restrinja SSH ao seu endereço ou rede de administração. No host, mantenha as regras existentes e adicione os serviços HTTP e HTTPS à zona ativa do firewalld, caso ainda faltem.

```sh
sudo dnf install -y git container-tools openssl
sudo firewall-cmd --get-active-zones
sudo firewall-cmd --permanent --zone=public --add-service=http --add-service=https
sudo firewall-cmd --reload
```

Troque `public` pela zona da interface pública, se for diferente. Nenhuma porta interna do Patrimônio precisa de regra na OCI ou no firewalld.

Execute os comandos `podman` e `systemctl --user` com a conta de deploy via SSH, sem `sudo`. Verifique as faixas de UIDs/GIDs subordinados e cgroups v2.

```sh
grep "^$(id -un):" /etc/subuid /etc/subgid
podman info --format '{{.Host.CgroupsVersion}}'
sudo loginctl enable-linger "$(id -un)"
sudo systemctl edit user@.service
```

Adicione o drop-in abaixo para delegar o controlador de CPU e os demais controladores usados em rootless. Faça valer no próximo boot planejado caso a sessão de usuário já esteja ativa e ainda falte o controlador `cpu`. A verificação após o boot pode ser feita com `cat "/sys/fs/cgroup/user.slice/user-$(id -u).slice/user@$(id -u).service/cgroup.controllers"`.

```ini
[Service]
Delegate=cpu cpuset io memory pids
```

[Instalação no Oracle Linux](https://docs.oracle.com/en/learn/ol-podman-intro/index.html) · [Quadlets rootless](https://docs.podman.io/en/latest/markdown/podman-systemd.unit.5.html)

### 2. Imagem, credenciais e configuração

O GitHub Actions testa os PRs e monta a imagem em arm64. Um push em `main` publica `ghcr.io/h1gor1/patrimonio` com a tag do SHA completo e `latest`. No primeiro publish, ajuste a visibilidade do pacote para **Public** nas configurações do GHCR para permitir o pull anônimo. Registre o SHA da versão escolhida. [GHCR](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry)

```sh
git clone https://github.com/H1gor1/hub-financas.git
cd hub-financas
release_sha=SUBSTITUA_PELO_SHA_COMPLETO_PUBLICADO
git checkout --detach "$release_sha"
image="ghcr.io/h1gor1/patrimonio:$release_sha"
podman pull "$image"
podman tag "$image" localhost/patrimonio:release
```

Crie as credenciais abaixo uma vez, em uma sessão sem rastreamento de comandos (`set +x`). O arquivo `.env` fica em `~/.config/patrimonio/` com acesso apenas ao usuário do serviço. Preserve-o e guarde as credenciais em um cofre para recuperação.

```sh
set +x
umask 077
install -d -m 700 ~/.config/patrimonio ~/.config/containers/systemd
openssl rand -hex 32 | tr -d '\n' | podman secret create patrimonio-db-admin-password -
db_password=$(openssl rand -hex 32)
printf '%s' "$db_password" | podman secret create patrimonio-db-app-password -
printf 'postgres://patrimonio_app:%s@patrimonio-db:5432/patrimonio' "$db_password" |
    podman secret create patrimonio-database-url -
unset db_password

proxy_secret=$(openssl rand -hex 32)
printf '%s' "$proxy_secret" | podman secret create patrimonio-auth-proxy -
printf 'PATRIMONIO_PROXY_SECRET=%s\n' "$proxy_secret" |
    sudo install -m 600 /dev/stdin /etc/caddy/patrimonio.env
unset proxy_secret
```

#### Credenciais da OKX API v5 (somente leitura)

Crie uma API Key v5 na OKX marcando **exclusivamente** a permissão `Read` (desmarque `Trade` e `Withdraw`) e restrinja a chave por **IP Whitelist** ao IPv4 público fixo da VM Oracle. Antes de consultar saldos ou histórico, o app verifica `GET /api/v5/account/config` e **recusa** qualquer chave cujo `perm` não seja estritamente `read_only`.

Grave os três segredos no Podman em uma sessão sem histórico (`set +x`). Apenas `patrimonio-web` e `patrimonio-worker` montam esses segredos (`patrimonio-scheduler` só enfileira o job). Se ainda não quiser ativar a sincronização da OKX, crie os três segredos com um único espaço (`printf ' ' | podman secret create ...`), porque o Podman recusa segredo vazio. O app ignora valores em branco, e o job `sync_okx` registra `"não configurado"` em `job_runs` e segue sem erro.

```sh
set +x
read -r -s -p "OKX_API_KEY: " okx_api_key; echo
read -r -s -p "OKX_SECRET_KEY: " okx_secret_key; echo
read -r -s -p "OKX_PASSPHRASE: " okx_passphrase; echo
printf '%s' "$okx_api_key" | podman secret create patrimonio-okx-api-key -
printf '%s' "$okx_secret_key" | podman secret create patrimonio-okx-secret-key -
printf '%s' "$okx_passphrase" | podman secret create patrimonio-okx-passphrase -
unset okx_api_key okx_secret_key okx_passphrase
```

O que a chave `Read` consegue ler, e como cada coisa entra no razão:

- Trading (`fills-history`, `account/bills`), depósitos e saques cripto (`asset/deposit-history`, `asset/withdrawal-history`).
- Conta funding desde 2021 (`asset/bills-history`): compras do OKX Pay / "Comprar cripto" (tipos 117, 200) viram compra quando a API traz os dois lados (BRL saiu, cripto entrou) no mesmo instante.
- Conversões (`asset/convert/history`) e PIX em BRL (`fiat/deposit-order-history`, `fiat/withdrawal-order-history`).
- O que sobrar sem histórico (por exemplo, compra do OKX Pay paga direto no PIX/cartão, que não aparece como ordem) é coberto por um **ajuste automático** (`position_adjustment` para cripto, `balance_adjustment` para BRL) com a nota "Ajuste automático: … alinhado à OKX", para o saldo bater com trading + funding + Earn. O custo desse ajuste é estimado (PM atual para o que já havia, cotação de mercado para a diferença). Se você apagar o ajuste, ele não volta enquanto o saldo da OKX for o mesmo. O histórico de compra/venda do OKX Pay (`fiat/buy-sell/history`) só existe para clientes institucionais das Bahamas, e a carteira Web3 (autocustódia) não é acessível pela API da corretora.

**OKX Pay: informe o saldo em Contas → OKX → OKX Pay.** A API da OKX não mostra o que está no OKX Pay. Em **Contas**, toque no **+** da instituição OKX e crie a conta "OKX Pay" (o tipo já vem como **Cripto**). Depois toque na conta, em **Informar saldo atual**, escolha a moeda (BTC, USDT, USDC…), digite a quantidade que aparece no app da OKX e, se souber, quanto pagou no total. Cada envio grava um ajuste `position_adjustment` com a nota "Saldo informado à mão" que define a quantidade da moeda nessa conta (repetir o mesmo número não muda nada); a cotação vem da CoinGecko e o valor entra no patrimônio. O app só registra saldos: não envia ordens nem faz recomendações.

Crie `~/.config/patrimonio/.env` com os valores abaixo. Em `APP_KEY`, informe `base64:` seguido do resultado de `openssl rand -base64 32`. Em `AUTH_ALLOWED_USER`, informe o login exato do Authelia. Ajuste domínio e nome de usuário nos serviços correspondentes se usar valores diferentes.

```dotenv
APP_NAME=Patrimônio
APP_ENV=production
APP_DEBUG=false
APP_KEY=base64:SUBSTITUA_PELA_CHAVE_GERADA
APP_URL=https://patrimonio.higorlino.dev
SERVER_MAX_CONNECTIONS=512
DB_CONNECTION=postgres
REDIS_URL=redis://patrimonio-redis:6379
QUEUE_CONNECTION=redis
CACHE_STORE=redis
SESSION_DRIVER=database
SESSION_ENCRYPT=true
SESSION_SECURE_COOKIE=true
AUTH_ALLOWED_USER=SUBSTITUA_PELO_LOGIN
AUTH_PORTAL_URL=https://auth.higorlino.dev
LOG_CHANNEL=stderr
LOG_LEVEL=info
INERTIA_SSR=false
```

#### Segredos opcionais das cotações

O worker usa `BRAPI_TOKEN` para brapi e `COINGECKO_API_KEY` para CoinGecko Demo. Você pode defini-los no `~/.config/patrimonio/.env` privado ou usar segredos do Podman. A PTAX do Banco Central é pública. Se faltar um token, o job correspondente registra “não configurado” em `job_runs` e segue.

Para Podman, crie apenas os segredos que deseja usar. Leia cada valor de um arquivo privado do cofre ou pela entrada padrão.

```sh
podman secret create patrimonio-brapi-token /caminho/privado/brapi-token
podman secret create patrimonio-coingecko-key /caminho/privado/coingecko-key
install -d -m 700 ~/.config/containers/systemd/patrimonio-worker.container.d
```

Crie `~/.config/containers/systemd/patrimonio-worker.container.d/quotes.conf` com apenas as linhas dos segredos cadastrados.

```ini
[Container]
Secret=patrimonio-brapi-token,type=env,target=BRAPI_TOKEN
Secret=patrimonio-coingecko-key,type=env,target=COINGECKO_API_KEY
```

Em instalação existente, execute `systemctl --user daemon-reload` e reinicie `patrimonio-worker.service` após instalar o novo binário e aplicar as migrações. O web e o scheduler só despacham jobs na fila Redis.

Para as notícias, acrescente `FIRECRAWL_URL=http://10.77.0.2:3002` ao `~/.config/patrimonio/.env` depois que o túnel WireGuard e o Firecrawl do notebook estiverem de pé (`curl -sf http://10.77.0.2:3002/` na VM). Não é segredo: a proteção é o túnel. O worker sai pela rede `patrimonio-egress`, que usa as rotas do host (inclusive `wg0`); ele também busca o `robots.txt` dos sites direto da VM. O web lê a variável só para habilitar o botão, então reinicie `patrimonio-web.service` e `patrimonio-worker.service`. [Quadlets e drop-ins](https://docs.podman.io/en/latest/markdown/podman-systemd.unit.5.html) · [Podman secrets em containers](https://docs.podman.io/en/latest/markdown/podman-container.unit.5.html)

### 3. Instalação das unidades e migração

Os volumes do PostgreSQL, Redis e storage são persistentes. Os serviços web, worker e agendador compartilham o volume de storage com rotulagem SELinux `:z`. O banco e o Redis só se conectam à rede interna. O PostgreSQL inicializa a role proprietária `patrimonio_app` no primeiro boot de um volume vazio.

```sh
find deploy/quadlet -type f ! -name patrimonio-mcp.container -exec install -m 644 {} ~/.config/containers/systemd/ \;
install -m 644 deploy/postgres/{postgresql.conf,init-app.sql} ~/.config/patrimonio/
systemctl --user daemon-reload
systemctl --user start patrimonio-db.service patrimonio-redis.service
```

Rode a migração com a imagem já baixada, antes de iniciar os serviços que usam o esquema. Use o mesmo comando em cada atualização.

```sh
podman run --rm --pull=never --no-healthcheck \
    --network patrimonio-internal --memory=256m \
    --env-file "$HOME/.config/patrimonio/.env" \
    --secret patrimonio-database-url,type=env,target=DATABASE_URL \
    --secret patrimonio-auth-proxy,type=env,target=AUTH_PROXY_SECRET \
    "$image" migrate --force
```

Com a migração concluída, inicie os serviços da aplicação. Os Quadlets com `WantedBy=default.target` voltam no boot pelo user manager.

```sh
systemctl --user start patrimonio-web.service patrimonio-worker.service patrimonio-scheduler.service
systemctl --user status patrimonio-{db,redis,web,worker,scheduler}.service
curl -fsS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8090/up
podman stats --no-stream patrimonio-db patrimonio-redis patrimonio-web patrimonio-worker patrimonio-scheduler
```

O check local deve retornar `200`. Use `journalctl --user -u patrimonio-web.service -n 100` para investigar falhas no app e troque o nome da unidade para consultar outro serviço.

### 4. Authelia compartilhado e Caddy existente

Se o Authelia já estiver em `127.0.0.1:9091`, use o serviço atual e inclua uma regra `two_factor` para `patrimonio.higorlino.dev` antes de regras abrangentes. Preserve as demais regras. O cookie de sessão deve cobrir os dois hosts, e `auth.higorlino.dev` deve apontar para o portal existente.

Para uma instalação nova do Authelia compartilhado, use os exemplos em `deploy/shared/auth/`. O serviço opcional usa SQLite e bind apenas em loopback. Reserve a porta 9091 para ele.

No exemplo, `remember_me: 30d` faz a opção "Lembrar de mim" do portal manter o dispositivo confiável por 30 dias; sem marcar a opção, a sessão segue os tempos de inatividade e expiração normais.

```sh
install -d -m 700 ~/.config/patrimonio/auth
install -m 600 deploy/shared/auth/configuration.yml.example ~/.config/patrimonio/auth/configuration.yml
install -m 600 deploy/shared/auth/users.yml.example ~/.config/patrimonio/auth/users.yml
openssl rand -hex 32 | tr -d '\n' | podman secret create patrimonio-authelia-session -
openssl rand -hex 32 | tr -d '\n' | podman secret create patrimonio-authelia-storage -
podman run --rm -it --network none docker.io/authelia/authelia:4.39.28 \
    authelia crypto hash generate argon2
```

Edite `users.yml` com o login, o hash fornecido pelo comando e o e-mail. Guarde a chave de criptografia do SQLite e uma cópia protegida da configuração. O notificador local grava os links de cadastro de TOTP em `~/.config/patrimonio/auth/notifications.txt`. Trate esse arquivo como segredo.

```sh
install -m 644 deploy/shared/auth/patrimonio-authelia.container ~/.config/containers/systemd/
systemctl --user daemon-reload
systemctl --user start patrimonio-authelia.service
```

No Caddy existente, copie `deploy/caddy/patrimonio.caddy` para `/etc/caddy/sites/`. Se `auth.higorlino.dev` já tiver um bloco ativo, copie apenas o bloco do Patrimônio. Inclua `import /etc/caddy/sites/*.caddy` no nível principal do Caddyfile apenas se ainda faltar essa linha.

```sh
sudo install -d -m 755 /etc/caddy/sites
sudoedit /etc/caddy/sites/patrimonio.caddy
sudoedit /etc/caddy/Caddyfile
sudo systemctl edit caddy
```

Inclua o drop-in abaixo. Em hosts com SELinux em que o Caddy roda no domínio `httpd_t`, use `sudo setsebool -P httpd_can_network_connect 1` para permitir a conexão com os upstreams em loopback. Mantenha o SELinux ativo.

```ini
[Service]
EnvironmentFile=/etc/caddy/patrimonio.env
```

```sh
sudo caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile
sudo systemctl daemon-reload
```

Na primeira inclusão ou troca do segredo, programe `sudo systemctl restart caddy` em uma janela de manutenção para o processo ler o `EnvironmentFile`. Nas mudanças seguintes apenas no Caddyfile, valide e aplique com `sudo systemctl reload caddy`.

Abra `https://patrimonio.higorlino.dev` em uma janela anônima. Confirme o redirecionamento ao Authelia, o pedido de segundo fator e o acesso com o usuário configurado. O Caddy remove os cabeçalhos de identidade recebidos do cliente antes de consultar o Authelia e injeta o segredo no proxy para o app. [Integração Authelia e Caddy](https://www.authelia.com/integration/proxies/caddy/) · [Caddy `forward_auth`](https://caddyserver.com/docs/caddyfile/directives/forward_auth)

### 5. Backup do PostgreSQL

Execute diariamente e antes de uma atualização. O formato custom do PostgreSQL é compactado e permite inspeção com `pg_restore --list`. O fluxo usa permissões privadas e só publica o arquivo final após o dump e a validação do catálogo.

```sh
(
    set -eu
    umask 077
    backup_dir="$HOME/patrimonio-backups"
    mkdir -p "$backup_dir"
    tmp_dump=$(mktemp "$backup_dir/.patrimonio-XXXXXXXX")
    trap 'rm -f "$tmp_dump"' EXIT
    podman exec patrimonio-db pg_dump -U postgres -d patrimonio -Fc > "$tmp_dump"
    podman exec -i patrimonio-db pg_restore --list < "$tmp_dump" > /dev/null
    mv "$tmp_dump" "$backup_dir/patrimonio-$(date -u +%Y%m%dT%H%M%SZ).dump"
)
```

Mantenha espaço livre no disco e rotacione os dumps após confirmar uma cópia criptografada fora da VM em um disco que você já usa. Para testar a restauração, escolha um dump e use um banco temporário com nome diferente. `--single-transaction` evita uma restauração parcial se houver erro.

```sh
dump="$HOME/patrimonio-backups/SUBSTITUA_PELO_ARQUIVO.dump"
podman exec patrimonio-db createdb -U postgres -O patrimonio_app patrimonio_restore
podman exec -i patrimonio-db pg_restore -U postgres --single-transaction \
    -d patrimonio_restore < "$dump"
podman exec patrimonio-db psql -U postgres -d patrimonio_restore -c 'SELECT count(*) FROM migrations;'
```

Para restaurar em produção, pare web, worker e agendador e restaure em um banco vazio com a role `patrimonio_app` já criada. Aponte o segredo da URL para o banco restaurado antes de voltar a servir tráfego. Preserve as credenciais e, se houver arquivos locais da aplicação, faça backup também de `patrimonio-storage`. [pg_dump](https://www.postgresql.org/docs/18/app-pgdump.html) · [pg_restore](https://www.postgresql.org/docs/18/app-pgrestore.html)

### 6. Atualização e reversão

1. Registre o SHA em uso. Selecione o novo SHA do workflow verde e baixe a imagem com `podman pull` conforme o passo 2. Confira se a arquitetura é `arm64` com `podman image inspect --format '{{.Architecture}}' "$image"`.
2. Pare os gravadores com `systemctl --user stop patrimonio-web.service patrimonio-worker.service patrimonio-scheduler.service`. Faça o backup do passo 5. O banco e o Redis devem continuar disponíveis.
3. Execute a migração do passo 3 usando `$image` com o novo SHA. Se as unidades ou a configuração versionada mudaram, instale os arquivos da nova revisão e rode `systemctl --user daemon-reload`.
4. Só após a migração bem-sucedida, execute `podman tag "$image" localhost/patrimonio:release`. Inicie as três unidades do app e confira o healthcheck e o acesso por HTTPS.

Se precisar voltar ao binário anterior e o esquema ainda for compatível, pare as três unidades do app, aplique a tag local à imagem do SHA anterior e inicie as unidades. Se o esquema mudou de forma incompatível, use o backup pré-migração e restaure em um banco vazio antes de subir o binário anterior. Se precisar desativar o deploy, retire apenas o bloco do Patrimônio do Caddy, valide e recarregue. Pare e retire os cinco Quadlets do app, banco e Redis do diretório do systemd de usuário e rode `daemon-reload`. Preserve os volumes para recuperação e mantenha o Authelia caso atenda outros sites.

## Túnel WireGuard e Firecrawl no notebook

O Firecrawl (raspagem e busca) e o SearXNG rodam no notebook `serverlocal`, ligado à VM por um túnel WireGuard próprio (`10.77.0.0/24`). A VM é `10.77.0.1` e escuta a UDP `51820`. O notebook é `10.77.0.2`, fica atrás de NAT com IP dinâmico e disca para a VM. A API do Firecrawl não tem autenticação, então só é alcançável pelo túnel: nenhuma porta é publicada no notebook e, na VM, a `wg0` fica na zona `drop` do firewalld, de modo que o notebook não consegue abrir conexão nova para a VM.

```text
worker (rede patrimonio-egress) ──► VM wg0 10.77.0.1 ══ UDP 51820 ══► container wg 10.77.0.2 ──► api :3002
                                                                       (mesmo netns)      ├─► playwright-service, redis, rabbitmq, nuq-postgres
                                                                                          └─► searxng :8080 (só rede do Docker)
```

No notebook nada é instalado no sistema: o WireGuard roda no container `wg` (imagem `procustodibus/wireguard`, só `NET_ADMIN`, sem `privileged`), que usa o módulo `wireguard` do kernel Debian (carregado sozinho ao criar a interface). O `api` do Firecrawl usa o netns desse container (`network_mode: service:wg`). Os arquivos-modelo estão em [`deploy/wireguard/`](deploy/wireguard) e [`deploy/notebook/`](deploy/notebook).

O `playwright-service` compartilha o netns de `playwright-netns`, que aplica o mesmo bloqueio de saída do `wg` com `NET_ADMIN`. Os dois aplicativos iniciam após a instalação das regras. Conexões novas para redes privadas, CGNAT e link-local são rejeitadas. O firewall libera o DNS do Docker e as portas locais dos processos, inclusive a faixa efêmera no loopback IPv4 que o Playwright usa para seu proxy interno. Na bridge `172.30.77.0/24`, só a API pode iniciar conexões com Playwright, Postgres, RabbitMQ, Redis e SearXNG, nos IPs e portas definidos em `egress.sh`. A VM pode iniciar conexões pela `wg0` e receber as respostas. A raspagem continua com saída pública IPv4. IPv6 fica restrito às portas locais dos processos.

### 1. VM Oracle

```bash
sudo dnf install -y wireguard-tools
sudo install -d -m 700 /etc/wireguard
# chave privada sem passar pelo terminal; a pública vai para o notebook
sudo sh -c 'umask 077; wg genkey > /etc/wireguard/vm.key; wg pubkey < /etc/wireguard/vm.key > /etc/wireguard/vm.pub'
sudo cat /etc/wireguard/vm.pub
```

Copie `deploy/wireguard/vm-wg0.conf.example` para `/etc/wireguard/wg0.conf` (root, `chmod 600`) e troque `<CHAVE_PUBLICA_DO_NOTEBOOK>` (passo 2). A chave privada entra pelo `PostUp`, então o `wg0.conf` não guarda segredo.

```bash
sudo firewall-cmd --permanent --zone=public --add-port=51820/udp
sudo firewall-cmd --permanent --zone=drop --add-interface=wg0
sudo firewall-cmd --reload
sudo systemctl enable --now wg-quick@wg0
```

Na OCI, a Security List da sub-rede precisa de uma regra de entrada UDP `51820` vinda de `0.0.0.0/0` (sem custo).

### 2. Notebook `serverlocal`

Sem `sudo`: basta o usuário estar no grupo `docker`.

```bash
mkdir -p ~/patrimonio-notebook/wireguard ~/patrimonio-notebook/searxng
cd ~/patrimonio-notebook
# do repositório: docker-compose.yml, egress.sh, wait-for-egress.js,
# .env.example, searxng/settings.yml.example, wireguard/wg0.conf.example
cp searxng/settings.yml.example searxng/settings.yml
cp wireguard/wg0.conf.example wireguard/wg0.conf && chmod 600 wireguard/wg0.conf
cp .env.example .env && chmod 600 .env      # troque os três valores por aleatórios

# chave do notebook gerada com o próprio container (sem instalar wireguard-tools)
img=$(grep -m1 'procustodibus/wireguard' docker-compose.yml | awk '{print $2}')
(umask 077; docker run --rm --entrypoint wg "$img" genkey > wireguard/notebook.key)
docker run --rm -i --entrypoint wg "$img" pubkey < wireguard/notebook.key > wireguard/notebook.pub
cat wireguard/notebook.pub
```

No `wireguard/wg0.conf`, troque `<CHAVE_PUBLICA_DA_VM>` e `<IP_PUBLICO_DA_VM>`. O IP vai numérico, para o túnel subir mesmo se o DNS ainda não estiver pronto depois de uma queda de energia. O `PostUp` também aplica, dentro do netns do container, a regra que só aceita a porta `3002` vinda de `10.77.0.1` pela `wg0`.

```bash
docker compose config -q      # valida o arquivo e o .env
docker compose up -d
docker compose ps             # todos "healthy" em uns 2 minutos
```

Ao atualizar um stack criado antes do filtro de saída, rode `docker compose down` sem `-v` antes de trocar os arquivos, para recriar a bridge com a nova sub-rede e preservar os volumes. Para aplicar edições posteriores em `egress.sh`, rode `docker compose up -d --force-recreate wg api playwright-netns playwright-service`.

As imagens vêm prontas do GHCR/Docker Hub com tag e digest fixos (nada é compilado no notebook). Os limites de memória somam 3.728 MiB e a concorrência fica em 1 worker da fila e 2 páginas do navegador. Todos os serviços usam `restart: unless-stopped` e o serviço `docker` está habilitado no boot. O túnel é refeito pelo `PersistentKeepalive` quando o Wi-Fi conectar.

### 3. Conferir

Na VM:

```bash
sudo wg show                                                        # "latest handshake" de segundos atrás
curl -s -o /dev/null -w '%{http_code}\n' http://10.77.0.2:3002/     # 200
curl -s -X POST http://10.77.0.2:3002/v2/scrape -H 'Content-Type: application/json' \
  -d '{"url":"https://example.com","formats":["markdown"],"onlyMainContent":true}'
curl -s -X POST http://10.77.0.2:3002/v2/search -H 'Content-Type: application/json' \
  -d '{"query":"tesouro direto taxas","limit":3}'
podman exec patrimonio-worker curl -s -o /dev/null -w '%{http_code}\n' http://10.77.0.2:3002/   # 200
```

O worker alcança o túnel porque também está na rede `patrimonio-egress`: no Podman rootless (pasta), a conexão sai como um socket do próprio usuário na VM e segue a rota do host para a `wg0`. Containers só na `patrimonio-internal` (`internal=true`: banco, Redis, MCP) recebem `Network unreachable`, como deve ser.

No notebook:

```bash
ss -ltnp | grep 3002 || echo 'nada escuta 3002 no host'
docker compose exec wg nc -z -w 4 10.77.0.1 22 || echo 'notebook não abre conexão para a VM (esperado)'
docker stats --no-stream
```

Dentro dos dois aplicativos, este teste deve mostrar `BLOQUEADO` para os três destinos internos e `200` para o destino público:

```bash
for service in api playwright-service; do
    docker compose exec -T "$service" node -e '
        (async () => {
            for (const url of ["http://192.168.100.1", "http://169.254.169.254", "http://10.77.0.1:8090", "https://example.com"]) {
                const expected = url.startsWith("https:") ? 200 : "BLOQUEADO";
                const result = await fetch(url, { redirect: "manual", signal: AbortSignal.timeout(5000) })
                    .then(response => response.status, () => "BLOQUEADO");
                console.log(url, result);
                if (result !== expected) process.exitCode = 1;
            }
        })();
    ' || exit
done
```

### Quando algo der errado

- **Aplicativo fica "unhealthy" após reiniciar apenas o dono do netns** (por exemplo, `docker restart patrimonio-notebook-wg-1`): o aplicativo pode ter ficado no netns antigo. Rode `docker compose up -d --force-recreate wg api` ou `docker compose up -d --force-recreate playwright-netns playwright-service`, conforme o serviço afetado. Consulte `docker compose logs wg playwright-netns` se as regras não carregarem.
- **Sem handshake:** confira a regra UDP `51820` na Security List da OCI, `sudo firewall-cmd --zone=public --list-ports` na VM e `docker compose logs wg` no notebook.
- **Tailscale do notebook:** só desligue depois de confirmar o `ping -c 3 10.77.0.2` e o `curl` acima a partir da VM.

## MCP opcional para consultas privadas

O binário `patrimonio-mcp` vem na mesma imagem do app. O [SDK rmcp](https://docs.rs/rmcp/3.15.0/rmcp/) serve [Streamable HTTP](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http) em `/mcp`. Cada token dá acesso de leitura à carteira inteira. Use apenas em clientes confiáveis, com HTTPS. Não há ordens, alterações ou recomendações de investimento.

Os tokens são criados e revogados na tela **MCP** do app (`/integrations/mcp`, no grupo Organizar): um por cliente, com validade opcional. O token aparece uma única vez, logo após criar, já dentro do comando do Claude Code e do JSON prontos para copiar; o banco guarda só o SHA-256. O servidor relê a lista de tokens ativos a cada 30 s, então revogar vale em até 30 s; um token desconhecido força a releitura (no máximo uma por segundo), então um token recém-criado vale na hora. A mesma tela mostra a URL, as instruções para Claude Code, clientes com `url` + `headers` (`.mcp.json`, Cursor) e Claude Desktop/claude.ai (conector personalizado), e a lista de ferramentas. A URL exibida é `MCP_PUBLIC_URL` ou, se vazio, `APP_URL` + `/mcp`.

1. Depois de migrar o banco, crie a role uma única vez. Gere uma senha hexadecimal aleatória de 32 bytes em um gerenciador de senhas. Informe-a no comando interativo do psql e repita-a no prompt do Bash. O script exige privilégios administrativos e falha se a role já existir.

```bash
podman exec -i patrimonio-db psql -X -U postgres -d patrimonio -1 -v ON_ERROR_STOP=1 -f - < deploy/postgres/init-ro.sql
podman exec -it patrimonio-db psql -X -U postgres -d patrimonio -c '\password patrimonio_ro'
read -rsp 'Senha hexadecimal de patrimonio_ro: ' ro_password
printf 'postgres://patrimonio_ro:%s@patrimonio-db:5432/patrimonio' "$ro_password" |
    podman secret create patrimonio-database-ro-url -
unset ro_password
```

2. Instale e suba o serviço. O Quadlet recebe o secret do banco e, opcionalmente, o token legado `patrimonio-mcp-token` (`MCP_BEARER_TOKEN`). Numa instalação nova, tire a linha `Secret=patrimonio-mcp-token…` de `patrimonio-mcp.container` antes de instalar: os tokens vêm da tela. O serviço usa a rede interna, 96 MiB e 25% de uma CPU.

```bash
install -m 644 deploy/quadlet/patrimonio-mcp.container ~/.config/containers/systemd/
systemctl --user daemon-reload
systemctl --user start patrimonio-mcp.service
systemctl --user status patrimonio-mcp.service
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8091/mcp
```

3. Confirme o `401` local. No **Caddy existente**, verifique `caddy list-modules | grep http.handlers.rate_limit`. Se necessário, inclua [mholt/caddy-ratelimit](https://github.com/mholt/caddy-ratelimit) na build do mesmo Caddy antes de habilitar a rota. Descomente o bloco `route /mcp*` de `deploy/caddy/patrimonio.caddy` no site ativo, dentro de `route` antes de `forward_auth`. Ele limita a 60 requisições por IP por minuto, preserva o Bearer e encaminha para `127.0.0.1:8091` sem Authelia. As demais rotas (inclusive a tela de tokens, fora de `/mcp*`) continuam com Authelia.

```sh
sudo caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile && sudo systemctl reload caddy
curl -sS -o /dev/null -w '%{http_code}\n' https://patrimonio.higorlino.dev/mcp
```

4. Confirme o `401` externo. Crie um token na tela **MCP**, rode o comando do Claude Code mostrado ali (ou cole o JSON no cliente), verifique `tools/list` e chame `portfolio_summary`. Reinicie `patrimonio-mcp.service` ao atualizar a imagem.

**Produção que já usa o token único.** A atualização é compatível: `MCP_BEARER_TOKEN` continua aceito enquanto o secret existir. Passos: atualize a imagem e rode `migrate` (cria `mcp_tokens` e, como a role já existe, concede a leitura das colunas necessárias); reinicie `patrimonio-mcp.service`; crie um token por cliente na tela e troque-o nos clientes; quando nenhum cliente usar mais o token antigo, tire a linha `Secret=patrimonio-mcp-token…` do Quadlet instalado, rode `systemctl --user daemon-reload`, reinicie o serviço e apague o secret com `podman secret rm patrimonio-mcp-token`.

O MCP não grava o último uso (a role é somente leitura); ele registra no log `MCP: acesso com o token #id (prefixo…)` no máximo uma vez por token a cada 30 s. Veja com `journalctl --user -u patrimonio-mcp`.

| Ferramenta | Consulta |
| --- | --- |
| `portfolio_summary` | Total em reais, investimentos por classe, caixa por conta, custo e resultado. Ativos sem cotação ficam separados. |
| `portfolio_holdings` | Posições consolidadas com custódia por conta, PM e preço mais recente. |
| `recent_transactions` | Filtros opcionais `from` e `to` inclusivos (AAAA-MM-DD), `account` (ID), `symbol`, `limit` (1–100) e `offset`. |
| `recent_quotes` | Cotações em reais com fonte e data, filtros opcionais `symbol` e `limit` (1–100). |
| `asset_detail` | Histórico, lançamentos e as 5 notícias mais recentes do `symbol`. |
| `recent_news` | Notícias e comunicados de RI coletados, filtros opcionais `symbol` e `limit` (1–100). Resumos são trechos das páginas, não recomendação. A migração `create_news_tables` concede `SELECT` em `news_items` à `patrimonio_ro` quando a role já existe. |
| `system_status` | Última execução por job e cota por provedor. |

Para os testes de integração, use um cluster PostgreSQL descartável sem a role, com `DATABASE_URL` de administrador apontando para um banco vazio. Rode `cargo run -- migrate` e `MCP_TEST_DATABASE_URL="$DATABASE_URL" cargo test -p patrimonio-mcp -- --include-ignored`. A CI executa esses testes separadamente. As fixtures e a criação da role ficam em transações revertidas ao desconectar.

## Pluggy Open Finance

Crie uma aplicação no [Dashboard Pluggy](https://dashboard.pluggy.ai), habilite os produtos de dados e guarde o Client ID e o Client Secret. Em desenvolvimento, preencha `PLUGGY_CLIENT_ID` e `PLUGGY_CLIENT_SECRET` no `.env` local ignorado pelo Git, com permissão `0600`. Nunca use o prefixo `VITE_` nessas variáveis. Aplique a migração com `cargo run -- migrate`.

Em produção, crie os segredos com o usuário do Podman a partir de arquivos privados. O Podman rejeita segredos vazios. Se a integração estiver desativada, omita os segredos e o drop-in.

```sh
podman secret create patrimonio-pluggy-client-id /caminho/privado/pluggy-client-id
podman secret create patrimonio-pluggy-client-secret /caminho/privado/pluggy-client-secret
mkdir -p ~/.config/containers/systemd/patrimonio-web.container.d
cat > ~/.config/containers/systemd/patrimonio-web.container.d/pluggy.conf <<'CONF'
[Container]
Secret=patrimonio-pluggy-client-id,type=env,target=PLUGGY_CLIENT_ID
Secret=patrimonio-pluggy-client-secret,type=env,target=PLUGGY_CLIENT_SECRET
CONF
systemctl --user daemon-reload
systemctl --user restart patrimonio-web.service
```

Configure `APP_URL` com o endereço HTTPS externo do Patrimônio. Cadastre o domínio em [Allowed Connect domains](https://docs.pluggy.ai/pt/docs/security/connect-allowed-domains). Para a [volta do aplicativo do banco](https://docs.pluggy.ai/pt/docs/connect-widget/oauth-support), o servidor usa `/connections?retorno=pluggy` nessa origem. A Pluggy não aceita localhost como retorno. O [SDK oficial](https://docs.pluggy.ai/pt/docs/connect-widget/environments) vem no bundle via npm. Se houver CSP no proxy, inclua `https://connect.pluggy.ai` em `frame-src`. A versão instalada injeta estilos na página, o que exige permitir estilos inline em `style-src` e, quando definido, em `style-src-elem`. Mantenha scripts restritos à origem do app e evite que terceiros incorporem o Patrimônio com `frame-ancestors 'none'`.

Em **Mais opções → Conexões**, clique em **Conectar banco** e autorize no app da instituição. **Atualizar no banco** abre o widget para o mesmo item. **Consultar status** relê a última sincronização na Pluggy. Para um item existente, copie o `itemId` em **Applications → Demo → Connected Items** da mesma aplicação e use **Já tenho um item na Pluggy**. Vincule cada item do [Meu Pluggy](https://docs.pluggy.ai/pt/docs/guides/meu-pluggy-personal-use) dessa forma. Nesse plano a sincronização é automática, sem atualização manual nem listagem global.

Execute `cargo run -- pluggy:dump` na raiz do projeto com as credenciais e o banco local configurados. O comando reúne os itens cadastrados e os disponíveis em `GET /v2/items`. A listagem depende de habilitação pela Pluggy. Em caso de HTTP 403, o comando avisa e coleta somente os cadastrados. Cada execução grava um JSON privado em `.superpowers/sdd/fase-3/pluggy-dump/` com contas, transações, faturas de cartões e investimentos. Os dados brutos podem incluir documentos e identificadores pessoais. Não compartilhe nem versione o arquivo. A coleta não grava movimentações no livro-razão.
