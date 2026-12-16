//! Notícias e páginas de RI dos ativos em carteira pelo Firecrawl do notebook (busca via SearXNG
//! e leitura de páginas). Sem LLM: o resumo é extrativo, e nenhum texto é recomendação.
//!
//! Notebook desligado é o caso comum: a conexão falha em 4 s, a execução termina limpa com aviso
//! em `job_runs` e nada mais é tentado até a próxima rodada.

use std::collections::{BTreeMap, HashMap};

use laravel::cache;
use laravel::db;
use laravel::http::client;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::stream::StreamExt;
use laravel::time::{SignedDuration, Timestamp};
use providers::ProviderError;
use providers::firecrawl::{
    FirecrawlClient, Page, SearchHit, Transport, extractive_summary, public_ip, public_web_url, url_key,
};
use providers::http::{Response, Url};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::services::Firecrawl;
use crate::models::{Asset, AssetClass, JobRun, JobStatus, NewsItem, NewsKind, NewsSource};
use crate::services::quotes::local_date;

pub const JOB_NAME: &str = "sync_news";
pub const OFFLINE: &str = "Notebook Firecrawl indisponível";
const DISABLED: &str = "Firecrawl não configurado";
const BUSY: &str = "Já existe uma atualização de notícias em andamento";
/// Poucas buscas por rodada: o notebook é modesto e os sites merecem respeito.
const MAX_ASSETS: usize = 25;
const HITS_PER_ASSET: u8 = 3;
const SUMMARY_CHARS: usize = 400;
const MAX_SNAPSHOT_CHARS: usize = 100_000;

/// Teto da resposta da API do Firecrawl (a página em Markdown vem dentro dela).
const MAX_API_BYTES: usize = 8 * 1024 * 1024;
/// O RFC 9309 pede ler ao menos 500 KiB do `robots.txt`; o resto é ignorado.
const MAX_ROBOTS_BYTES: usize = 512 * 1024;

/// `api` fala com o Firecrawl (IP privado pelo WireGuard). `web` é o GET do `robots.txt` que sai
/// direto da VM: só conecta em IP público e só segue redirecionamento para domínio público, o que
/// cobre o metadata da nuvem, a rede interna e o DNS rebinding.
struct Http {
    api: client::Client,
    web: client::Client,
}

impl Http {
    fn new() -> Self {
        use client::reqwest::redirect::Policy;
        let api = client::Client::new().configure_transport(|transport| {
            transport
                .connect_timeout(std::time::Duration::from_secs(4))
                .redirect(Policy::none())
        });
        let web = client::Client::new().configure_transport(|transport| {
            transport
                .connect_timeout(std::time::Duration::from_secs(4))
                .dns_resolver(std::sync::Arc::new(PublicDns))
                .redirect(Policy::custom(|attempt| {
                    if attempt.previous().len() >= 3 {
                        attempt.error("redirecionamentos demais")
                    } else if public_web_url(attempt.url().as_str()) {
                        attempt.follow()
                    } else {
                        attempt.stop()
                    }
                }))
        });
        Self { api, web }
    }
}

impl Transport for Http {
    async fn send(&self, url: Url, body: Option<&Value>) -> Result<Response<Vec<u8>>, ProviderError> {
        // O Firecrawl corta cada leitura em 45 s; a folga cobre a resposta voltar pelo túnel.
        let (request, deadline, max_bytes) = match body {
            Some(data) => (self.api.post(url.as_str()).json(data), 60, MAX_API_BYTES),
            None => (self.web.get(url.as_str()), 10, MAX_ROBOTS_BYTES),
        };
        let deadline = std::time::Duration::from_secs(deadline);
        let read = async {
            let response = request.timeout(deadline).stream().await.ok()?;
            let (status, headers) = (response.status(), response.headers().clone());
            let mut body = Vec::new();
            let mut chunks = response.chunks();
            while let Some(chunk) = chunks.next().await {
                let chunk = chunk.ok()?;
                let room = max_bytes - body.len();
                body.extend_from_slice(&chunk[..chunk.len().min(room)]);
                if body.len() >= max_bytes {
                    break;
                }
            }
            let mut wire = Response::new(body);
            *wire.status_mut() = status;
            *wire.headers_mut() = headers;
            Some(wire)
        };
        // O timeout do pedido vale por espera de pedaço; este limita a leitura inteira.
        tokio::time::timeout(deadline, read)
            .await
            .ok()
            .flatten()
            .ok_or(ProviderError::Transport)
    }
}

/// Resolve o nome e recusa a conexão se algum endereço não for público.
struct PublicDns;

impl client::reqwest::dns::Resolve for PublicDns {
    fn resolve(&self, name: client::reqwest::dns::Name) -> client::reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            if addrs.is_empty() || !addrs.iter().all(|addr| public_ip(addr.ip())) {
                return Err(format!("{host} não aponta para a internet pública").into());
            }
            Ok(Box::new(addrs.into_iter()) as client::reqwest::dns::Addrs)
        })
    }
}

/// Antes de pedir ao Firecrawl (na rede de casa) que leia uma página: o nome não pode resolver
/// para rede interna. Sem resposta do DNS aqui, a decisão fica com o Firecrawl.
async fn resolves_publicly(url: &str) -> bool {
    let Some(host) = Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_owned)) else {
        return false;
    };
    let lookup = tokio::time::timeout(std::time::Duration::from_secs(3), tokio::net::lookup_host((host, 0)));
    match lookup.await {
        Ok(Ok(addrs)) => addrs.into_iter().all(|addr| public_ip(addr.ip())),
        _ => true,
    }
}

type Client = FirecrawlClient<Http>;

#[derive(Default, Serialize)]
pub struct Report {
    /// `online`, `offline` ou `disabled`: estado da última conversa com o notebook.
    firecrawl: &'static str,
    assets: usize,
    created: usize,
    duplicates: usize,
    sources_checked: usize,
    sources_changed: usize,
    skipped_by_robots: usize,
    failures: BTreeMap<String, String>,
    notice: Option<&'static str>,
}

impl Report {
    fn notice(firecrawl: &'static str, notice: &'static str) -> Self {
        Self {
            firecrawl,
            notice: Some(notice),
            ..Self::default()
        }
    }

    fn fail(&mut self, label: &str, error: &ProviderError) {
        self.failures.insert(label.to_owned(), describe(error).to_owned());
    }
}

/// O notebook parou de responder no meio da rodada.
struct Offline;

pub async fn sync() -> laravel::Result<()> {
    let mut run = create!(JobRun { job: JOB_NAME }).await?;
    let outcome = match laravel::config().section::<Firecrawl>().url() {
        None => Ok(Report::notice("disabled", DISABLED)),
        Some(base_url) => {
            let client = FirecrawlClient {
                transport: Http::new(),
                base_url,
            };
            cache::lock("patrimonio:sync_news", 40.minutes())?
                .get(async || collect(&client).await)
                .await
                .map(|report| report.unwrap_or_else(|| Report::notice("online", BUSY)))
        }
    };
    match outcome {
        Ok(report) => {
            update!(run {
                finished_at: laravel::now(),
                status: JobStatus::Succeeded,
                error: report.notice.map(str::to_owned),
                stats: serde_json::to_value(&report)?,
            })
            .await?;
            Ok(())
        }
        Err(error) => {
            update!(run {
                finished_at: laravel::now(),
                status: JobStatus::Failed,
                error: error.to_string(),
            })
            .await?;
            Err(error)
        }
    }
}

async fn collect(client: &Client) -> laravel::Result<Report> {
    let mut report = Report {
        firecrawl: "online",
        ..Report::default()
    };
    for asset in followed_assets().await? {
        report.assets += 1;
        let hits = match client.search(&search_query(&asset), HITS_PER_ASSET).await {
            Ok(hits) => hits,
            Err(ProviderError::Transport) => return Ok(offline(report)),
            Err(error) => {
                report.fail(&asset.symbol, &error);
                continue;
            }
        };
        for hit in hits {
            if let Err(Offline) = store_hit(client, &asset, hit, &mut report).await? {
                return Ok(offline(report));
            }
        }
    }
    for source in due_sources().await? {
        report.sources_checked += 1;
        if let Err(Offline) = check_source(client, source, &mut report).await? {
            return Ok(offline(report));
        }
    }
    Ok(report)
}

fn offline(report: Report) -> Report {
    Report {
        firecrawl: "offline",
        notice: Some(OFFLINE),
        ..report
    }
}

/// Ativos com posição aberta que têm notícia pública: ações, FIIs, ETFs, BDRs e cripto.
async fn followed_assets() -> laravel::Result<Vec<Asset>> {
    let today = local_date(laravel::now().timestamp())?;
    let rows = db::query!(
        "SELECT a.id FROM assets a
         JOIN LATERAL (
             SELECT quantity FROM positions_daily
             WHERE asset_id = a.id AND account_id IS NULL AND on_date <= {today}
             ORDER BY on_date DESC LIMIT 1
         ) position ON position.quantity > 0
         WHERE a.deleted_at IS NULL"
    )
    .select()
    .await?;
    let ids = rows
        .iter()
        .map(|row| row.try_get::<i64>("id"))
        .collect::<Result<Vec<_>, _>>()?;
    let assets = Asset::query()
        .filter(Asset::id.is_in(ids))
        .order_by(Asset::symbol)
        .get()
        .await?;
    Ok(assets
        .into_iter()
        .filter(|asset| {
            matches!(
                asset.class,
                AssetClass::Stock | AssetClass::Fii | AssetClass::Etf | AssetClass::Bdr | AssetClass::Crypto
            )
        })
        .take(MAX_ASSETS)
        .collect())
}

fn search_query(asset: &Asset) -> String {
    let symbol = &asset.symbol;
    match asset.class {
        AssetClass::Fii => format!("\"{symbol}\" fundo imobiliário comunicado rendimento"),
        AssetClass::Crypto => format!("{} {symbol} criptomoeda notícias", asset.name),
        _ => format!("\"{symbol}\" ações fato relevante dividendos resultado"),
    }
}

async fn store_hit(
    client: &Client,
    asset: &Asset,
    hit: SearchHit,
    report: &mut Report,
) -> laravel::Result<Result<(), Offline>> {
    let Some(key) = url_key(&hit.url) else {
        return Ok(Ok(()));
    };
    let hash = sha256(&key);
    if NewsItem::query()
        .filter(NewsItem::content_hash.eq(&hash))
        .exists()
        .await?
    {
        report.duplicates += 1;
        return Ok(Ok(()));
    }
    if !resolves_publicly(&hit.url).await {
        report.fail(&host(&hit.url), &ProviderError::Url);
        return Ok(Ok(()));
    }
    let snippet = hit.description.clone().unwrap_or_default();
    let mut page = None;
    if client.robots_allow(&hit.url).await.unwrap_or(false) {
        match client.scrape(&hit.url).await {
            Ok(read) => page = Some(read),
            Err(ProviderError::Transport) => return Ok(Err(Offline)),
            Err(error) => report.fail(&host(&hit.url), &error),
        }
    } else {
        report.skipped_by_robots += 1;
    }
    let summary = page
        .as_ref()
        .map(|page| extractive_summary(&page.markdown, SUMMARY_CHARS))
        .filter(|summary| !summary.is_empty())
        .unwrap_or(snippet);
    let published_at = page.and_then(|page| page.published_at);
    if insert(
        Some(asset.id),
        None,
        NewsKind::Search,
        &hit.title,
        &hit.url,
        &summary,
        None,
        published_at,
        &hash,
    )
    .await?
    {
        report.created += 1;
    } else {
        report.duplicates += 1;
    }
    Ok(Ok(()))
}

async fn due_sources() -> laravel::Result<Vec<NewsSource>> {
    let now = laravel::now().timestamp();
    let sources = NewsSource::query().order_by(NewsSource::id).get().await?;
    Ok(sources
        .into_iter()
        .filter(|source| {
            let interval = SignedDuration::from_hours(i64::from(source.min_interval_hours.max(1)));
            source
                .last_checked_at
                .is_none_or(|checked| checked.checked_add(interval).is_ok_and(|due| due <= now))
        })
        .collect())
}

async fn check_source(
    client: &Client,
    mut source: NewsSource,
    report: &mut Report,
) -> laravel::Result<Result<(), Offline>> {
    let now = laravel::now().timestamp();
    if !public_web_url(&source.url) || !resolves_publicly(&source.url).await {
        report.fail(&source.label, &ProviderError::Url);
        update!(source {
            last_checked_at: now,
            last_error: "O endereço não aponta para um site público",
        })
        .await?;
        return Ok(Ok(()));
    }
    if !client.robots_allow(&source.url).await.unwrap_or(false) {
        report.skipped_by_robots += 1;
        update!(source {
            last_checked_at: now,
            last_error: "O robots.txt do site não permite a leitura automática",
        })
        .await?;
        return Ok(Ok(()));
    }
    let page = match client.scrape(&source.url).await {
        Ok(page) => page,
        Err(ProviderError::Transport) => return Ok(Err(Offline)),
        Err(error) => {
            report.fail(&source.label, &error);
            update!(source {
                last_checked_at: now,
                last_error: describe(&error),
            })
            .await?;
            return Ok(Ok(()));
        }
    };
    let hash = sha256(page.markdown.trim());
    if source.content_hash.as_deref() != Some(hash.as_str()) && !page.markdown.trim().is_empty() {
        save_snapshot(&source, &page, &hash).await?;
        report.sources_changed += 1;
    }
    update!(source {
        content_hash: hash,
        last_checked_at: now,
        last_ok_at: now,
        last_error: None::<String>,
    })
    .await?;
    Ok(Ok(()))
}

async fn save_snapshot(source: &NewsSource, page: &Page, hash: &str) -> laravel::Result<()> {
    let markdown: String = page.markdown.chars().take(MAX_SNAPSHOT_CHARS).collect();
    let title = page.title.clone().unwrap_or_else(|| source.label.clone());
    insert(
        source.asset_id,
        Some(source.id),
        NewsKind::Source,
        &title,
        &source.url,
        &extractive_summary(&markdown, SUMMARY_CHARS),
        Some(markdown.as_str()),
        page.published_at,
        hash,
    )
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn insert(
    asset_id: Option<i64>,
    news_source_id: Option<i64>,
    kind: NewsKind,
    title: &str,
    url: &str,
    summary: &str,
    markdown: Option<&str>,
    published_at: Option<Timestamp>,
    hash: &str,
) -> laravel::Result<bool> {
    let now = laravel::now().timestamp();
    let title: String = title.chars().take(300).collect();
    let result = db::query!(
        "INSERT INTO news_items
         (asset_id, news_source_id, kind, title, url, summary, markdown, published_at, content_hash,
          fetched_at, created_at, updated_at)
         VALUES ({asset_id}, {news_source_id}, {kind}, {title}, {url}, {summary}, {markdown}, {published_at},
                 {hash}, {now}, {now}, {now})
         ON CONFLICT (content_hash) DO NOTHING"
    )
    .statement()
    .await?;
    Ok(result.rows_affected() > 0)
}

fn sha256(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

fn host(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| url.to_owned())
}

fn describe(error: &ProviderError) -> &'static str {
    match error {
        ProviderError::Http(401 | 403) | ProviderError::Unauthorized => "O site bloqueou a leitura",
        ProviderError::NotFound | ProviderError::Http(404 | 410) => "Página não encontrada",
        ProviderError::Http(408) => "O site demorou demais para responder",
        ProviderError::RateLimited => "Limite de requisições do Firecrawl atingido",
        ProviderError::Transport => OFFLINE,
        ProviderError::Url => "Endereço inválido",
        _ => "O Firecrawl não conseguiu ler a página",
    }
}

#[derive(Serialize)]
pub struct NewsCard {
    pub id: i64,
    pub asset_id: Option<i64>,
    pub kind: NewsKind,
    pub title: String,
    pub url: String,
    pub host: String,
    pub summary: String,
    pub published_at: Option<Timestamp>,
    pub fetched_at: Timestamp,
}

impl From<NewsItem> for NewsCard {
    fn from(item: NewsItem) -> Self {
        Self {
            host: host(&item.url).trim_start_matches("www.").to_owned(),
            id: item.id,
            asset_id: item.asset_id,
            kind: item.kind,
            title: item.title,
            url: item.url,
            summary: item.summary,
            published_at: item.published_at,
            fetched_at: item.fetched_at,
        }
    }
}

/// Mais recentes primeiro (data da publicação quando conhecida, senão a da coleta).
pub async fn latest(asset_id: Option<i64>, limit: i64) -> laravel::Result<Vec<NewsCard>> {
    let rows = db::query!(
        "SELECT id FROM news_items
         WHERE ({asset_id}::bigint IS NULL OR asset_id = {asset_id})
         ORDER BY COALESCE(published_at, fetched_at) DESC, id DESC
         LIMIT {limit}"
    )
    .select()
    .await?;
    ordered(
        rows.iter()
            .map(|row| row.try_get::<i64>("id"))
            .collect::<Result<_, _>>()?,
    )
    .await
}

/// Até `per_asset` notícias de cada ativo, para o detalhe da carteira.
pub async fn latest_by_asset(per_asset: i64) -> laravel::Result<HashMap<i64, Vec<NewsCard>>> {
    let rows = db::query!(
        "SELECT id FROM (
             SELECT id, ROW_NUMBER() OVER (
                 PARTITION BY asset_id ORDER BY COALESCE(published_at, fetched_at) DESC, id DESC
             ) AS position
             FROM news_items WHERE asset_id IS NOT NULL
         ) ranked WHERE position <= {per_asset}"
    )
    .select()
    .await?;
    let ids = rows
        .iter()
        .map(|row| row.try_get::<i64>("id"))
        .collect::<Result<_, _>>()?;
    let mut grouped: HashMap<i64, Vec<NewsCard>> = HashMap::new();
    for card in ordered(ids).await? {
        if let Some(asset_id) = card.asset_id {
            grouped.entry(asset_id).or_default().push(card);
        }
    }
    Ok(grouped)
}

async fn ordered(ids: Vec<i64>) -> laravel::Result<Vec<NewsCard>> {
    let mut items = NewsItem::query().filter(NewsItem::id.is_in(ids)).get().await?;
    items.sort_by(|a, b| {
        let at = |item: &NewsItem| item.published_at.unwrap_or(item.fetched_at);
        at(b).cmp(&at(a)).then(b.id.cmp(&a.id))
    });
    Ok(items.into_iter().map(NewsCard::from).collect())
}

/// Resumo da última rodada para as telas (sem detalhes internos do provedor).
pub async fn last_run() -> laravel::Result<Option<Value>> {
    let run = JobRun::query()
        .filter(JobRun::job.eq(JOB_NAME))
        .order_by(JobRun::id.desc())
        .first()
        .await?;
    Ok(run.map(|run| {
        json!({
            "id": run.id,
            "status": run.status,
            "started_at": run.started_at,
            "finished_at": run.finished_at,
            "firecrawl": run.stats["firecrawl"],
            "created": run.stats["created"].as_u64().unwrap_or_default(),
            "failures": run.stats["failures"].as_object().map_or(0, |items| items.len()),
            "notice": run.error,
        })
    }))
}
