//! Firecrawl v2 self-hosted (notebook `serverlocal`, pelo túnel WireGuard): busca via SearXNG
//! (`POST /v2/search`) e leitura de uma página em Markdown (`POST /v2/scrape`).
//!
//! Também traz o resumo extrativo (sem LLM), a chave de deduplicação de URL e a checagem de
//! `robots.txt`, todos puros e testáveis sem rede.

use std::future::Future;
use std::net::IpAddr;

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::ProviderError;
use crate::http::{self, Response, Url};

/// Teto do tempo de leitura de uma página dentro do Firecrawl (o app espera um pouco mais).
pub const SCRAPE_TIMEOUT_MS: u64 = 45_000;
const SEARCH_TIMEOUT_MS: u64 = 30_000;
/// Nome procurado em `User-agent:` do `robots.txt` antes do grupo `*`.
pub const ROBOTS_AGENT: &str = "firecrawl";

/// Requisição crua: `body` presente vira `POST` com JSON; ausente, `GET`.
pub trait Transport {
    fn send(
        &self,
        url: Url,
        body: Option<&Value>,
    ) -> impl Future<Output = Result<Response<Vec<u8>>, ProviderError>> + Send;
}

pub struct FirecrawlClient<T> {
    pub transport: T,
    pub base_url: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub url: String,
    pub title: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Page {
    pub url: String,
    pub title: Option<String>,
    pub markdown: String,
    pub published_at: Option<Timestamp>,
}

impl<T: Transport> FirecrawlClient<T> {
    pub async fn search(&self, query: &str, limit: u8) -> Result<Vec<SearchHit>, ProviderError> {
        let body = json!({
            "query": query,
            "limit": limit,
            "sources": [{ "type": "web" }],
            "timeout": SEARCH_TIMEOUT_MS,
        });
        let response = self.transport.send(self.endpoint("search")?, Some(&body)).await?;
        http::status(&response)?;
        let reply: Reply<SearchData> = http::json(&response)?;
        let items = match reply.into_data()? {
            SearchData::Grouped { web } => web,
            SearchData::Flat(items) => items,
        };
        Ok(items
            .into_iter()
            .filter_map(|item| {
                let meta = item.metadata.unwrap_or_default();
                let url = item.url.or_else(|| text(&meta, "url"))?;
                // A busca devolve qualquer link indexado: só segue o que está na internet pública.
                if !public_web_url(&url) {
                    return None;
                }
                let title = item
                    .title
                    .or_else(|| text(&meta, "title"))
                    .unwrap_or_else(|| url.clone());
                let description = item.description.or_else(|| text(&meta, "description"));
                Some(SearchHit {
                    url,
                    title: clean_inline(&title),
                    description: description
                        .map(|text| clean_inline(&text))
                        .filter(|text| !text.is_empty()),
                })
            })
            .collect())
    }

    pub async fn scrape(&self, url: &str) -> Result<Page, ProviderError> {
        if !public_web_url(url) {
            return Err(ProviderError::Url);
        }
        let body = json!({
            "url": url,
            "formats": [{ "type": "markdown" }],
            "onlyMainContent": true,
            "blockAds": true,
            "maxAge": 0,
            "timeout": SCRAPE_TIMEOUT_MS,
        });
        let response = self.transport.send(self.endpoint("scrape")?, Some(&body)).await?;
        http::status(&response)?;
        let reply: Reply<ScrapeData> = http::json(&response)?;
        let data = reply.into_data()?;
        let meta = data.metadata.unwrap_or_default();
        // Site que bloqueou ou sumiu: o Firecrawl responde 200, mas com o status da origem.
        if let Some(code) = meta.get("statusCode").and_then(Value::as_u64)
            && code >= 400
        {
            return Err(ProviderError::Http(u16::try_from(code).unwrap_or(u16::MAX)));
        }
        Ok(Page {
            url: text(&meta, "url").unwrap_or_else(|| url.to_owned()),
            title: text(&meta, "title").map(|title| clean_inline(&title)),
            markdown: data.markdown.unwrap_or_default(),
            published_at: ["publishedTime", "article:published_time", "og:article:published_time"]
                .iter()
                .find_map(|key| text(&meta, key)?.parse().ok()),
        })
    }

    /// `robots.txt` da origem da página: 4xx libera, 2xx é lido, qualquer outra resposta barra.
    pub async fn robots_allow(&self, page: &str) -> Result<bool, ProviderError> {
        if !public_web_url(page) {
            return Err(ProviderError::Url);
        }
        let page = Url::parse(page).map_err(|_| ProviderError::Url)?;
        let robots = page.join("/robots.txt").map_err(|_| ProviderError::Url)?;
        let response = self.transport.send(robots, None).await?;
        Ok(match response.status().as_u16() {
            200..=299 => robots_allows(
                &String::from_utf8_lossy(response.body()),
                ROBOTS_AGENT,
                page_path(&page),
            ),
            400..=499 => true,
            _ => false,
        })
    }

    fn endpoint(&self, action: &str) -> Result<Url, ProviderError> {
        let mut url = Url::parse(&self.base_url).map_err(|_| ProviderError::Url)?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(ProviderError::Url);
        }
        url.path_segments_mut()
            .map_err(|()| ProviderError::Url)?
            .pop_if_empty()
            .extend(["v2", action]);
        Ok(url)
    }
}

/// Sufixos de nomes que só existem em rede local/privada.
const LOCAL_SUFFIXES: [&str; 9] = [
    ".local",
    ".localhost",
    ".localdomain",
    ".internal",
    ".lan",
    ".home",
    ".arpa",
    ".corp",
    ".intranet",
];

/// Endereço que o app aceita buscar (ou pedir ao Firecrawl que busque): `http(s)` na porta padrão,
/// sem credenciais e com nome de domínio público. IP literal, `localhost` e nomes de rede local
/// ficam fora, porque o pedido sai da VM ou da rede de casa.
pub fn public_web_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw.trim()) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return false;
    }
    let Some(url::Host::Domain(name)) = url.host() else {
        return false;
    };
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    name.contains('.')
        && !LOCAL_SUFFIXES
            .iter()
            .any(|suffix| name.ends_with(suffix) || name == suffix[1..])
}

/// IP roteável na internet: barra rede privada, loopback, link-local (inclui o metadata
/// 169.254.169.254 da nuvem), CGNAT, multicast, documentação e equivalentes IPv6.
pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation()
                || ip.is_multicast()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b == 18 || b == 19)))
        }
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return public_ip(IpAddr::V4(v4));
            }
            let [first, second, ..] = ip.segments();
            // Só unicast global (2000::/3), sem documentação, Teredo nem 6to4.
            (first & 0xe000) == 0x2000 && !(first == 0x2001 && (second == 0x0db8 || second == 0)) && first != 0x2002
        }
    }
}

fn page_path(url: &Url) -> &str {
    &url[url::Position::BeforePath..url::Position::AfterQuery]
}

#[derive(Deserialize)]
struct Reply<D> {
    #[serde(default)]
    success: Option<bool>,
    data: Option<D>,
}

impl<D> Reply<D> {
    fn into_data(self) -> Result<D, ProviderError> {
        match (self.success, self.data) {
            (Some(false), _) | (_, None) => Err(ProviderError::Decode("Firecrawl recusou a requisição")),
            (_, Some(data)) => Ok(data),
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SearchData {
    Grouped {
        #[serde(default)]
        web: Vec<SearchItem>,
    },
    // Versões antigas do self-hosted devolvem a lista direto em `data`.
    Flat(Vec<SearchItem>),
}

#[derive(Deserialize)]
struct SearchItem {
    url: Option<String>,
    title: Option<String>,
    description: Option<String>,
    metadata: Option<Map<String, Value>>,
}

#[derive(Deserialize)]
struct ScrapeData {
    markdown: Option<String>,
    metadata: Option<Map<String, Value>>,
}

/// Metadados de página às vezes chegam como lista (várias tags `<meta>` iguais).
fn text(meta: &Map<String, Value>, key: &str) -> Option<String> {
    let value = match meta.get(key)? {
        Value::Array(items) => items.first()?,
        value => value,
    };
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn clean_inline(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Resumo extrativo: primeiros parágrafos de prosa da página, sem links, imagens nem menus,
/// cortado em palavra inteira. Nada é gerado; só trechos do próprio texto.
pub fn extractive_summary(markdown: &str, max_chars: usize) -> String {
    let mut summary = String::new();
    for paragraph in markdown
        .split("\n\n")
        .map(prose)
        .filter(|text| looks_like_prose(text))
        .take(3)
    {
        if !summary.is_empty() {
            summary.push(' ');
        }
        summary.push_str(&paragraph);
        if summary.chars().count() >= max_chars {
            break;
        }
    }
    truncate_words(&summary, max_chars)
}

fn prose(block: &str) -> String {
    let lines = block.lines().map(|line| {
        line.trim()
            .trim_start_matches(['#', '>', '|'])
            .trim_start_matches(['-', '*', '+'])
            .trim()
    });
    let joined = lines.collect::<Vec<_>>().join(" ");
    clean_inline(&strip_markup(&joined))
}

/// Tira imagens (`![a](b)`), troca links (`[texto](url)`) pelo texto e remove ênfases.
fn strip_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(['[', '!']) {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let image = tail.starts_with("![");
        let label_start = if image {
            2
        } else if tail.starts_with('[') {
            1
        } else {
            0
        };
        let parsed = (label_start > 0)
            .then(|| {
                let close = tail.find("](")?;
                let end = close + tail[close..].find(')')?;
                Some((&tail[label_start..close], end))
            })
            .flatten();
        match parsed {
            Some((label, end)) => {
                if !image {
                    out.push_str(label);
                }
                rest = &tail[end + 1..];
            }
            None => {
                out.push_str(&tail[..1]);
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace("__", "").replace('`', "")
}

fn looks_like_prose(text: &str) -> bool {
    text.chars().count() >= 60 && text.split_whitespace().count() >= 8 && !text.contains("http")
}

fn truncate_words(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max_chars).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{}…", cut.trim_end_matches([',', ';', ':', ' ']))
}

/// Chave estável da notícia: sem esquema, `www.`, fragmento, barra final nem parâmetros de rastreio.
pub fn url_key(raw: &str) -> Option<String> {
    let url = Url::parse(raw.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.trim_start_matches("www.");
    let mut query: Vec<_> = url
        .query_pairs()
        .filter(|(key, _)| {
            let key = key.to_ascii_lowercase();
            !(key.starts_with("utm_") || matches!(key.as_str(), "fbclid" | "gclid" | "ref" | "mc_cid" | "mc_eid"))
        })
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    query.sort();
    let path = url.path().trim_end_matches('/');
    let mut key = format!("{host}{path}");
    if !query.is_empty() {
        key.push('?');
        key.push_str(&query.join("&"));
    }
    Some(key)
}

/// Agentes do grupo e suas regras (`true` = `Allow`).
type RobotsGroup = (Vec<String>, Vec<(bool, String)>);

/// Lê o `robots.txt`: usa o grupo do agente (se houver) ou o `*`; a regra mais longa vence e,
/// no empate, `Allow` vence `Disallow` (RFC 9309).
pub fn robots_allows(robots: &str, agent: &str, path: &str) -> bool {
    let agent = agent.to_ascii_lowercase();
    let mut groups: Vec<RobotsGroup> = Vec::new();
    let mut collecting_agents = false;
    for line in robots.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        let Some((field, value)) = line.split_once(':') else {
            continue;
        };
        let (field, value) = (field.trim().to_ascii_lowercase(), value.trim());
        match field.as_str() {
            "user-agent" => {
                if !collecting_agents {
                    groups.push((Vec::new(), Vec::new()));
                    collecting_agents = true;
                }
                if let Some((agents, _)) = groups.last_mut() {
                    agents.push(value.to_ascii_lowercase());
                }
            }
            "allow" | "disallow" => {
                collecting_agents = false;
                if let Some((_, rules)) = groups.last_mut() {
                    rules.push((field == "allow", value.to_owned()));
                }
            }
            _ => {}
        }
    }
    let pick = |wanted: &dyn Fn(&str) -> bool| {
        groups
            .iter()
            .filter(|(agents, _)| agents.iter().any(|name| wanted(name)))
            .flat_map(|(_, rules)| rules.iter())
            .collect::<Vec<_>>()
    };
    let mut rules = pick(&|name| name != "*" && agent.contains(name));
    if rules.is_empty() {
        rules = pick(&|name| name == "*");
    }
    rules
        .into_iter()
        .filter(|(_, pattern)| !pattern.is_empty() && pattern_matches(pattern, path))
        .max_by_key(|(allow, pattern)| (pattern.len(), *allow))
        .is_none_or(|(allow, _)| *allow)
}

fn pattern_matches(pattern: &str, path: &str) -> bool {
    let (pattern, anchored) = match pattern.strip_suffix('$') {
        Some(head) => (head, true),
        None => (pattern, false),
    };
    let mut parts = pattern.split('*');
    let Some(first) = parts.next() else { return true };
    let Some(mut rest) = path.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    for (index, part) in parts.iter().enumerate() {
        let last = index + 1 == parts.len();
        if anchored && last {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    !anchored || rest.is_empty()
}
