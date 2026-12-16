use std::time::{Duration, Instant};

use app::jobs::SyncNews;
use app::models::{
    ApiQuota, Asset, AssetClass, JobRun, JobStatus, NewsItem, NewsKind, NewsSource, PositionDaily, PriceSource,
};
use app::testing::{self, via_proxy};
use laravel::http::client::{self, Request};
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::civil::date;
use serde_json::{Value, json};

const FIRECRAWL: &str = "http://10.77.0.2:3002";

fn configured() -> Application {
    testing::configure().with_env("FIRECRAWL_URL", FIRECRAWL).create()
}

fn disabled() -> Application {
    testing::configure().with_env("FIRECRAWL_URL", "").create()
}

/// Porta fechada de verdade: prova que a conexão recusada termina rápido e limpa.
fn closed_port() -> Application {
    testing::configure()
        .with_env("FIRECRAWL_URL", "http://127.0.0.1:9")
        .create()
}

const ARTICLE: &str = "Menu\n\nA companhia informou ao mercado que o conselho aprovou o pagamento de proventos referentes ao terceiro trimestre de 2026.\n\nO valor será pago em janeiro aos acionistas com posição em 20 de dezembro.";

fn search(urls: &[&str]) -> Value {
    let web: Vec<Value> = urls
        .iter()
        .map(|url| json!({"url": url, "title": format!("Notícia {url}"), "description": "Trecho da busca"}))
        .collect();
    json!({"success": true, "data": {"web": web}})
}

fn scraped(markdown: &str) -> Value {
    json!({"success": true, "data": {"markdown": markdown, "metadata": {
        "title": "Comunicado", "statusCode": 200, "publishedTime": "2026-12-15T12:00:00Z"
    }}})
}

#[laravel::test(app = configured)]
async fn search_deduplicates_news_items_by_content_hash(app: Application) {
    let petr = asset("PETR4", AssetClass::Stock, 100).await;
    asset("VENDIDA3", AssetClass::Stock, 0).await;
    asset("CDB", AssetClass::FixedIncome, 1).await;
    let http = client::fake()
        .with(
            "10.77.0.2:3002/v2/search",
            search(&[
                "https://news.example/a?utm_source=busca",
                "https://www.news.example/a/",
                "https://news.example/b",
                // Link envenenado na busca: nem robots.txt nem scrape (o fake recusa pedidos soltos).
                "http://169.254.169.254/opc/v2/instance/",
            ]),
        )
        .with("10.77.0.2:3002/v2/scrape", scraped(ARTICLE))
        .with("news.example/robots.txt", "User-agent: *\nDisallow: /b\n")
        .prevent_stray_requests();

    app.job(SyncNews).await.assert_succeeded();
    let first = last_run().await;
    assert_eq!(first.stats["created"], 2);
    assert_eq!(first.stats["duplicates"], 1);
    assert_eq!(first.stats["skipped_by_robots"], 1);
    app.job(SyncNews).await.assert_succeeded();

    let items = NewsItem::query().order_by(NewsItem::id).get().await.unwrap();
    assert_eq!(items.len(), 2, "mesma notícia com rastreio e barra final não duplica");
    assert!(
        items
            .iter()
            .all(|item| item.asset_id == Some(petr.id) && item.kind == NewsKind::Search)
    );
    assert!(items[0].summary.starts_with("A companhia informou ao mercado"));
    assert_eq!(items[0].published_at.unwrap().to_string(), "2026-12-15T12:00:00Z");
    // robots.txt barra /b: fica só o trecho da busca, sem ler a página.
    assert_eq!(items[1].summary, "Trecho da busca");

    // Só PETR4 é buscado (posição zerada e renda fixa ficam fora); a página /a é lida uma única vez.
    let sent = http.sent();
    let searches: Vec<&Request> = sent.iter().filter(|r| r.url().ends_with("/v2/search")).collect();
    assert_eq!(searches.len(), 2);
    assert!(searches[0].data()["query"].as_str().unwrap().contains("PETR4"));
    assert_eq!(searches[0].data()["limit"], 3);
    assert_eq!(sent.iter().filter(|r| r.url().ends_with("/v2/scrape")).count(), 1);

    let run = last_run().await;
    assert_eq!(run.status, JobStatus::Succeeded);
    assert_eq!(run.error, None);
    assert_eq!(run.stats["firecrawl"], "online");
    assert_eq!(run.stats["created"], 0);
    assert_eq!(run.stats["duplicates"], 3);
}

#[laravel::test(app = configured)]
async fn unreachable_firecrawl_records_graceful_status_in_job_runs(app: Application) {
    asset("PETR4", AssetClass::Stock, 1).await;
    asset("VALE3", AssetClass::Stock, 1).await;
    source("RI Petrobras", "https://ri.example/comunicados", None).await;
    let http = client::fake()
        .with("10.77.0.2:3002/*", client::failed_connection())
        .prevent_stray_requests();

    app.job(SyncNews).await.assert_succeeded();

    http.assert_sent_count(1);
    let run = last_run().await;
    assert_eq!(run.status, JobStatus::Succeeded);
    assert_eq!(run.error.as_deref(), Some("Notebook Firecrawl indisponível"));
    assert_eq!(run.stats["firecrawl"], "offline");
    assert_eq!(NewsItem::query().count().await.unwrap(), 0);
    let ri = NewsSource::query().first().await.unwrap().unwrap();
    assert_eq!(
        ri.last_checked_at, None,
        "fonte não conta como lida com o notebook fora"
    );
}

#[laravel::test(app = closed_port)]
async fn refused_connection_ends_the_run_within_seconds(app: Application) {
    asset("PETR4", AssetClass::Stock, 1).await;
    let started = Instant::now();
    app.job(SyncNews).await.assert_succeeded();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(last_run().await.stats["firecrawl"], "offline");
}

#[laravel::test(app = disabled)]
async fn empty_firecrawl_url_skips_without_requests(app: Application) {
    asset("PETR4", AssetClass::Stock, 1).await;
    let http = client::fake().prevent_stray_requests();
    app.job(SyncNews).await.assert_succeeded();
    http.assert_nothing_sent();
    let run = last_run().await;
    assert_eq!(run.stats["firecrawl"], "disabled");
    assert_eq!(run.error.as_deref(), Some("Firecrawl não configurado"));

    let queue = queue::fake();
    via_proxy(app.post("/news/refresh")).await.assert_invalid(&["news"]);
    queue.assert_nothing_pushed();
}

#[laravel::test(app = configured)]
async fn ri_pages_keep_a_snapshot_only_when_content_changes_and_record_blocks(app: Application) {
    let fii = asset("MXRF11", AssetClass::Fii, 10).await;
    let ri = source("Relatórios MXRF11", "https://ri.example/relatorios", Some(fii.id)).await;
    let blocked = source("Bloqueado", "https://fechado.example/ri", None).await;
    let pages = client::sequence()
        .push(scraped(ARTICLE))
        .push(json!({"success": true, "data": {"markdown": "", "metadata": {"statusCode": 403}}}))
        .push(scraped(ARTICLE))
        .push(json!({"success": true, "data": {"markdown": "", "metadata": {"statusCode": 403}}}));
    let _http = client::fake()
        .with("10.77.0.2:3002/v2/search", search(&[]))
        .with("10.77.0.2:3002/v2/scrape", pages)
        .with("robots.txt", 404)
        .prevent_stray_requests();

    app.job(SyncNews).await.assert_succeeded();
    let snapshot = NewsItem::query().first().await.unwrap().unwrap();
    assert_eq!(snapshot.kind, NewsKind::Source);
    assert_eq!(snapshot.asset_id, Some(fii.id));
    assert_eq!(snapshot.news_source_id, Some(ri.id));
    assert!(snapshot.markdown.unwrap().contains("proventos"));
    let blocked = NewsSource::find(blocked.id).await.unwrap().unwrap();
    assert_eq!(blocked.last_error.as_deref(), Some("O site bloqueou a leitura"));
    assert!(blocked.last_ok_at.is_none());

    // Dentro do intervalo mínimo (12 h) nada é relido.
    app.job(SyncNews).await.assert_succeeded();
    assert_eq!(last_run().await.stats["sources_checked"], 0);

    // Depois do intervalo, o mesmo conteúdo não gera item novo.
    app.travel(13.hours());
    app.job(SyncNews).await.assert_succeeded();
    assert_eq!(NewsItem::query().count().await.unwrap(), 1);
    assert_eq!(last_run().await.stats["sources_checked"], 2);
}

#[laravel::test(app = configured)]
async fn internal_source_saved_outside_the_form_is_never_fetched(app: Application) {
    source("Metadata", "http://169.254.169.254/opc/v2/instance/", None).await;
    let http = client::fake()
        .with("10.77.0.2:3002/v2/search", search(&[]))
        .prevent_stray_requests();

    app.job(SyncNews).await.assert_succeeded();

    http.assert_nothing_sent();
    let saved = NewsSource::query().first().await.unwrap().unwrap();
    assert_eq!(
        saved.last_error.as_deref(),
        Some("O endereço não aponta para um site público")
    );
    assert_eq!(last_run().await.stats["failures"]["Metadata"], "Endereço inválido");
}

#[laravel::test(app = configured)]
async fn oversized_robots_txt_is_read_only_up_to_the_limit(app: Application) {
    source("RI", "https://ri.example/comunicados", None).await;
    let robots = format!(
        "User-agent: *\nDisallow: /privado\n{}\nUser-agent: *\nDisallow: /comunicados\n",
        "#".repeat(600 * 1024)
    );
    let _http = client::fake()
        .with("10.77.0.2:3002/v2/scrape", scraped(ARTICLE))
        .with("ri.example/robots.txt", robots.as_str())
        .prevent_stray_requests();

    app.job(SyncNews).await.assert_succeeded();

    assert_eq!(
        last_run().await.stats["sources_changed"],
        1,
        "regra depois de 512 KiB é ignorada"
    );
}

#[laravel::test(app = configured)]
async fn news_page_filters_by_asset_and_manages_sources(app: Application) {
    app.get("/news").await.assert_unauthorized();
    let petr = asset("PETR4", AssetClass::Stock, 1).await;
    let vale = asset("VALE3", AssetClass::Stock, 1).await;
    item(petr.id, "Petrobras", "https://a.example/1").await;
    item(vale.id, "Vale", "https://a.example/2").await;

    via_proxy(app.get(format!("/news?asset={}", petr.id)))
        .await
        .assert_ok()
        .assert_inertia()
        .component("News/Index")
        .equals("items.0.title", "Petrobras")
        .equals("items.0.host", "a.example")
        .equals("selected", petr.id)
        .equals("configured", true);

    via_proxy(app.post("/news/sources"))
        .json(json!({"label": "Interno", "url": "https://192.168.100.5/ri"}))
        .await
        .assert_invalid(&["url"]);
    for url in [
        "http://ri.example/x",
        "https://ri.example:8443/x",
        "https://nas.home.arpa/ri",
    ] {
        via_proxy(app.post("/news/sources"))
            .json(json!({"label": "RI", "url": url}))
            .await
            .assert_invalid(&["url"]);
    }
    via_proxy(app.post("/news/sources"))
        .json(json!({"label": "RI Vale", "url": "https://ri.example/vale", "asset_id": vale.id}))
        .await
        .assert_redirect_to("/news");
    let saved = NewsSource::query().first().await.unwrap().unwrap();
    assert_eq!(saved.min_interval_hours, 12);
    assert_eq!(saved.asset_id, Some(vale.id));
    via_proxy(app.delete(format!("/news/sources/{}", saved.id)))
        .await
        .assert_redirect_to("/news");
    assert_eq!(NewsSource::query().count().await.unwrap(), 0);

    let queue = queue::fake();
    via_proxy(app.post("/news/refresh")).await.assert_redirect_to("/news");
    queue.assert_pushed::<SyncNews>();
    via_proxy(app.post("/news/refresh")).await.assert_invalid(&["news"]);
}

#[laravel::test(app = configured)]
async fn portfolio_shows_recent_news_per_asset(app: Application) {
    let petr = asset("PETR4", AssetClass::Stock, 1).await;
    for n in 0..4 {
        item(petr.id, &format!("Notícia {n}"), &format!("https://a.example/{n}")).await;
    }
    via_proxy(app.get("/portfolio"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals(&format!("news.{}.0.title", petr.id), "Notícia 3")
        .missing(&format!("news.{}.3", petr.id));
}

#[laravel::test(app = configured)]
async fn status_page_renders_quotas_and_recent_job_runs(app: Application) {
    app.get("/status").await.assert_unauthorized();
    create!(ApiQuota {
        provider: "brapi",
        cycle: "2026-12",
        used: 120,
        limit_total: 1000,
        remaining: 880,
    })
    .await
    .unwrap();
    create!(JobRun {
        job: "sync_news",
        status: JobStatus::Succeeded,
        error: "Notebook Firecrawl indisponível",
        stats: json!({"firecrawl": "offline", "failures": {"site.example": "segredo"}}),
    })
    .await
    .unwrap();

    let response = via_proxy(app.get("/status")).await;
    response
        .assert_ok()
        .assert_inertia()
        .component("Status/Index")
        .equals("runs.0.job", "sync_news")
        .equals("runs.0.error", "Notebook Firecrawl indisponível")
        .equals("quotas.0.provider", "brapi")
        .equals("quotas.0.remaining", 880)
        .equals("firecrawl.configured", true)
        .equals("firecrawl.last_run.firecrawl", "offline")
        .equals("firecrawl.last_run.failures", 1);
    response.assert_dont_see("segredo");
}

async fn asset(symbol: &str, class: AssetClass, quantity: i32) -> Asset {
    let asset = create!(Asset {
        name: symbol,
        symbol,
        class,
        price_source: PriceSource::None,
    })
    .await
    .unwrap();
    create!(PositionDaily {
        asset_id: asset.id,
        on_date: date(2026, 12, 1),
        quantity: Decimal::from(quantity),
        total_cost: Decimal::default(),
        avg_price: Decimal::default(),
    })
    .await
    .unwrap();
    asset
}

async fn source(label: &str, url: &str, asset_id: Option<i64>) -> NewsSource {
    create!(NewsSource { label, url, asset_id }).await.unwrap()
}

async fn item(asset_id: i64, title: &str, url: &str) -> NewsItem {
    create!(NewsItem {
        asset_id,
        kind: NewsKind::Search,
        title,
        url,
        summary: "Resumo",
        content_hash: url,
    })
    .await
    .unwrap()
}

async fn last_run() -> JobRun {
    JobRun::query()
        .filter(JobRun::job.eq("sync_news"))
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap()
}
