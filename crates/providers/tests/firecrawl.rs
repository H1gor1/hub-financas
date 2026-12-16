use providers::ProviderError;
use providers::firecrawl::{
    FirecrawlClient, Transport, extractive_summary, public_ip, public_web_url, robots_allows, url_key,
};
use providers::http::{Response, Url};
use serde_json::{Value, json};

/// Responde por caminho e guarda o corpo enviado para conferir o contrato.
struct Fixture {
    robots: (u16, &'static str),
}

impl Transport for Fixture {
    async fn send(&self, url: Url, body: Option<&Value>) -> Result<Response<Vec<u8>>, ProviderError> {
        let reply = match (url.path(), body) {
            ("/v2/search", Some(body)) => {
                assert_eq!(body["limit"], 3);
                assert_eq!(body["sources"], json!([{ "type": "web" }]));
                json!({"success": true, "data": {"web": [
                    {"url": "https://news.example/a?utm_source=x", "title": "  PETR4  anuncia\n dividendos ", "description": "Resumo"},
                    {"title": "Sem endereço"},
                    {"url": "ftp://news.example/arquivo", "title": "Esquema estranho"},
                    {"url": "http://169.254.169.254/opc/v2/instance/", "title": "Metadata"},
                    {"url": "http://localhost:3002/v2/crawl", "title": "Local"},
                    {"url": "http://192.168.0.1/admin", "title": "Roteador"},
                    {"url": "https://nas.lan/fotos", "title": "Rede de casa"},
                    {"url": "https://news.example:8443/painel", "title": "Porta estranha"}
                ]}})
            }
            ("/v2/scrape", Some(body)) => {
                assert_eq!(body["onlyMainContent"], true);
                assert_eq!(body["formats"], json!([{ "type": "markdown" }]));
                match body["url"].as_str().unwrap() {
                    "https://ri.example/bloqueado" => {
                        json!({"success": true, "data": {"markdown": "", "metadata": {"statusCode": 403}}})
                    }
                    url => json!({"success": true, "data": {
                        "markdown": MARKDOWN,
                        "metadata": {"title": "Fato relevante", "url": url, "statusCode": 200,
                                     "publishedTime": "2026-12-15T12:00:00Z"}
                    }}),
                }
            }
            ("/robots.txt", None) => {
                let mut response = Response::new(self.robots.1.as_bytes().to_vec());
                *response.status_mut() = self.robots.0.try_into().unwrap();
                return Ok(response);
            }
            (path, _) => panic!("caminho inesperado: {path}"),
        };
        Ok(Response::new(serde_json::to_vec(&reply).unwrap()))
    }
}

const MARKDOWN: &str = "[Início](/) | [Notícias](/n)\n\n# Fato relevante\n\n![logo](https://ri.example/logo.png)\n\nA Companhia comunica aos seus acionistas e ao mercado em geral que o Conselho de Administração aprovou a distribuição de [dividendos](https://ri.example/d) intercalares.\n\nO pagamento será feito em parcela única, com base na posição acionária do dia 20 de dezembro de 2026.\n\nCompartilhe";

fn client(robots: (u16, &'static str)) -> FirecrawlClient<Fixture> {
    FirecrawlClient {
        transport: Fixture { robots },
        base_url: "http://10.77.0.2:3002".into(),
    }
}

#[tokio::test]
async fn scrape_extracts_markdown_and_builds_extractive_summary() {
    let page = client((404, "")).scrape("https://ri.example/fato").await.unwrap();
    assert_eq!(page.title.as_deref(), Some("Fato relevante"));
    assert_eq!(page.published_at.unwrap().to_string(), "2026-12-15T12:00:00Z");

    let summary = extractive_summary(&page.markdown, 400);
    assert!(summary.starts_with("A Companhia comunica aos seus acionistas"));
    assert!(summary.contains("distribuição de dividendos intercalares. O pagamento"));
    assert!(!summary.contains("Início") && !summary.contains("logo") && !summary.contains("Compartilhe"));

    let short = extractive_summary(&page.markdown, 80);
    assert!(short.chars().count() <= 81 && short.ends_with('…'));
}

#[tokio::test]
async fn blocked_page_is_an_error_not_an_empty_snapshot() {
    let error = client((404, ""))
        .scrape("https://ri.example/bloqueado")
        .await
        .unwrap_err();
    assert!(matches!(error, ProviderError::Http(403)));
}

#[tokio::test]
async fn search_keeps_only_web_links_with_clean_titles() {
    let hits = client((404, "")).search("PETR4 fato relevante", 3).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "PETR4 anuncia dividendos");
    assert_eq!(hits[0].description.as_deref(), Some("Resumo"));
}

#[tokio::test]
async fn reads_robots_before_scraping() {
    let rules = "User-agent: *\nDisallow: /privado\n";
    assert!(
        client((200, rules))
            .robots_allow("https://ri.example/fato")
            .await
            .unwrap()
    );
    assert!(
        !client((200, rules))
            .robots_allow("https://ri.example/privado/x")
            .await
            .unwrap()
    );
    assert!(
        client((404, ""))
            .robots_allow("https://ri.example/qualquer")
            .await
            .unwrap()
    );
    assert!(
        !client((503, ""))
            .robots_allow("https://ri.example/qualquer")
            .await
            .unwrap()
    );
}

#[test]
fn robots_rules_follow_longest_match_and_agent_group() {
    let robots = "User-agent: *\nDisallow: /\nAllow: /ri/$\nAllow: /noticias/*.html\n\nUser-agent: FirecrawlAgent\nUser-agent: firecrawl\nDisallow: /fechado\n";
    assert!(robots_allows(robots, "firecrawl", "/qualquer"));
    assert!(!robots_allows(robots, "firecrawl", "/fechado/a"));
    assert!(!robots_allows(robots, "outro", "/qualquer"));
    assert!(robots_allows(robots, "outro", "/ri/"));
    assert!(!robots_allows(robots, "outro", "/ri/x"));
    assert!(robots_allows(robots, "outro", "/noticias/2026/a.html"));
    assert!(robots_allows("User-agent: *\nDisallow:\n", "outro", "/x"));
    // Grupo de outro robô cujo nome é pedaço do nosso não vale para nós.
    assert!(!robots_allows(
        "User-agent: *\nDisallow: /\n\nUser-agent: fire\nAllow: /\n",
        "firecrawl",
        "/x"
    ));
}

#[test]
fn url_key_ignores_tracking_scheme_and_trailing_slash() {
    let key = url_key("https://www.News.example/a/?utm_source=x&id=2#topo").unwrap();
    assert_eq!(key, "news.example/a?id=2");
    assert_eq!(url_key("http://news.example/a?id=2&fbclid=z").unwrap(), key);
    assert_eq!(url_key("javascript:alert(1)"), None);
}

#[tokio::test]
async fn never_fetches_robots_or_scrapes_internal_addresses() {
    let client = client((200, ""));
    for url in [
        "http://169.254.169.254/latest/meta-data",
        "http://127.0.0.1/",
        "https://intranet.local/x",
    ] {
        assert!(matches!(client.robots_allow(url).await, Err(ProviderError::Url)));
        assert!(matches!(client.scrape(url).await, Err(ProviderError::Url)));
    }
}

#[test]
fn public_web_url_accepts_only_public_domains_on_default_ports() {
    assert!(public_web_url("https://ri.petrobras.com.br/comunicados"));
    assert!(public_web_url("http://news.example/a"));
    for url in [
        "file:///etc/passwd",
        "gopher://news.example/",
        "http://169.254.169.254/",
        "http://2130706433/",
        "http://0x7f.1/",
        "http://[::1]/",
        "http://localhost/",
        "http://metadata.google.internal/",
        "https://printer.local./",
        "https://user:senha@news.example/",
        "https://news.example:6379/",
    ] {
        assert!(!public_web_url(url), "{url} deveria ser recusado");
    }
}

#[test]
fn public_ip_rejects_private_loopback_link_local_and_cgnat() {
    for ip in ["8.8.8.8", "200.147.1.1", "2606:4700::1111"] {
        assert!(public_ip(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "10.77.0.2",
        "127.0.0.1",
        "169.254.169.254",
        "172.16.0.1",
        "192.168.1.1",
        "100.64.0.1",
        "0.0.0.0",
        "::1",
        "fe80::1",
        "fd00::1",
        "::ffff:127.0.0.1",
        "2001:db8::1",
    ] {
        assert!(!public_ip(ip.parse().unwrap()), "{ip}");
    }
}
