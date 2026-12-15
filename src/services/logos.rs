//! Download, validação e armazenamento local de logos de ativos.
//!
//! O navegador nunca busca imagens diretamente em terceiros: o backend baixa
//! apenas de hosts HTTPS da allowlist, valida tipo/tamanho/assinatura e grava
//! no disco `local` (volume compartilhado `patrimonio-storage`).

use std::time::Duration;

use laravel::cache;
use laravel::db;
use laravel::http::client;
use laravel::model::update;
use laravel::prelude::*;
use laravel::storage;
use laravel::stream::TryStreamExt;
use laravel::time::{SignedDuration, Timestamp};
use providers::http::Url;
use sha2::{Digest, Sha256};

use crate::audit;
use crate::models::{Asset, AssetClass, Origin};

pub const LOGO_DISK: &str = "local";
pub const LOGO_DIR: &str = "logos/assets";
pub const MAX_LOGO_BYTES: usize = 200 * 1024;
pub const REFRESH_INTERVAL_HOURS: i64 = 30 * 24;

/// Hosts oficiais documentados pela brapi (`icons.brapi.dev`) e CoinGecko (`coin-images.coingecko.com`, `assets.coingecko.com`).
pub const ALLOWED_HOSTS: [&str; 3] = ["icons.brapi.dev", "coin-images.coingecko.com", "assets.coingecko.com"];

pub const LOGO_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'";
pub const LOGO_CACHE_CONTROL: &str = "private, max-age=604800, immutable";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogoFormat {
    Png,
    Jpeg,
    Webp,
    Svg,
}

impl LogoFormat {
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Svg => "image/svg+xml",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Svg => "svg",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FetchOutcome {
    Stored { path: String, format: LogoFormat },
    Skipped,
}

#[derive(Debug, thiserror::Error)]
pub enum LogoError {
    #[error("URL da logo inválida")]
    InvalidUrl,
    #[error("esquema da logo precisa ser HTTPS")]
    InsecureScheme,
    #[error("host da logo fora da allowlist")]
    HostNotAllowed,
    #[error("falha de rede ao baixar logo: {0}")]
    Transport(String),
    #[error("resposta HTTP inesperada ao baixar logo: {0}")]
    UnexpectedStatus(u16),
    #[error("Content-Type da logo não suportado")]
    UnsupportedContentType,
    #[error("arquivo de logo excede o limite de {MAX_LOGO_BYTES} bytes")]
    TooLarge,
    #[error("conteúdo da logo inválido ou incompatível com o Content-Type")]
    InvalidPayload,
    #[error("erro interno ao persistir logo: {0}")]
    Internal(String),
}

/// Renda fixa e caixinhas CDI usam ícone genérico por classe no frontend, nunca logo externa.
pub fn supports_logo(class: AssetClass) -> bool {
    !matches!(class, AssetClass::FixedIncome | AssetClass::CdiBox)
}

pub fn needs_refresh(asset: &Asset, now: Timestamp) -> bool {
    if !supports_logo(asset.class) {
        return false;
    }
    if asset.logo_path.is_none() {
        return true;
    }
    match asset.logo_fetched_at {
        None => true,
        Some(fetched_at) => now.duration_since(fetched_at) >= SignedDuration::from_hours(REFRESH_INTERVAL_HOURS),
    }
}

/// URL local autenticada para `<img src>`, com versão derivada do hash no nome do arquivo.
pub fn url_for(asset_id: i64, logo_path: Option<&str>) -> Option<String> {
    let path = logo_path?.trim();
    content_type_for_path(path)?;
    let version = version_tag(path);
    Some(match version {
        Some(tag) => format!("/assets/{asset_id}/logo?v={tag}"),
        None => format!("/assets/{asset_id}/logo"),
    })
}

pub fn content_type_for_path(path: &str) -> Option<&'static str> {
    let file = path.strip_prefix(&format!("{LOGO_DIR}/"))?;
    if file.is_empty() || file.contains('/') || file.contains('\\') || file.contains("..") {
        return None;
    }
    let ext = file.rsplit_once('.')?.1;
    match ext {
        "png" => Some(LogoFormat::Png.content_type()),
        "jpg" => Some(LogoFormat::Jpeg.content_type()),
        "webp" => Some(LogoFormat::Webp.content_type()),
        "svg" => Some(LogoFormat::Svg.content_type()),
        _ => None,
    }
}

pub fn validate_url(raw: &str) -> Result<Url, LogoError> {
    let url = Url::parse(raw.trim()).map_err(|_| LogoError::InvalidUrl)?;
    if url.scheme() != "https" {
        return Err(LogoError::InsecureScheme);
    }
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return Err(LogoError::InvalidUrl);
    }
    let host = url.host_str().ok_or(LogoError::InvalidUrl)?.to_ascii_lowercase();
    if !ALLOWED_HOSTS.contains(&host.as_str()) {
        return Err(LogoError::HostNotAllowed);
    }
    Ok(url)
}

pub fn validate_content_type(header: Option<&str>) -> Result<LogoFormat, LogoError> {
    let media_type = header
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .ok_or(LogoError::UnsupportedContentType)?;
    match media_type.as_str() {
        "image/png" => Ok(LogoFormat::Png),
        "image/jpeg" => Ok(LogoFormat::Jpeg),
        "image/webp" => Ok(LogoFormat::Webp),
        "image/svg+xml" => Ok(LogoFormat::Svg),
        _ => Err(LogoError::UnsupportedContentType),
    }
}

pub fn validate_payload(format: LogoFormat, bytes: &[u8]) -> Result<(), LogoError> {
    if bytes.is_empty() {
        return Err(LogoError::InvalidPayload);
    }
    if bytes.len() > MAX_LOGO_BYTES {
        return Err(LogoError::TooLarge);
    }
    let valid = match format {
        LogoFormat::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        LogoFormat::Jpeg => bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        LogoFormat::Webp => bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        LogoFormat::Svg => is_safe_svg(bytes),
    };
    if valid { Ok(()) } else { Err(LogoError::InvalidPayload) }
}

pub async fn in_cooldown(key: &str) -> bool {
    cache::has(key).await.unwrap_or(false)
}

pub async fn mark_cooldown(key: &str) {
    let _ = cache::put(key, true, 24.hours()).await;
}

pub fn asset_cooldown_key(asset_id: i64) -> String {
    format!("patrimonio:logo_cooldown:asset:{asset_id}")
}

pub fn coingecko_cooldown_key(coin_id: &str) -> String {
    format!("patrimonio:logo_cooldown:coingecko:{coin_id}")
}

pub async fn fetch_and_store(asset_id: i64, raw_url: &str, source: &str) -> Result<FetchOutcome, LogoError> {
    let Some(mut asset) = Asset::find(asset_id)
        .await
        .map_err(|error| LogoError::Internal(error.to_string()))?
    else {
        return Ok(FetchOutcome::Skipped);
    };
    if asset.deleted_at.is_some() || !supports_logo(asset.class) {
        return Ok(FetchOutcome::Skipped);
    }

    let url = validate_url(raw_url)?;
    let http = client::Client::new().configure_transport(|transport| {
        transport
            .connect_timeout(Duration::from_secs(5))
            .redirect(client::reqwest::redirect::Policy::none())
    });

    let response = http
        .get(url.as_str())
        .header("accept", "image/svg+xml,image/webp,image/png,image/jpeg")
        .timeout(10.seconds())
        .stream()
        .await
        .map_err(|error| LogoError::Transport(error.to_string()))?;

    if response.status() != StatusCode::OK {
        return Err(LogoError::UnexpectedStatus(response.status().as_u16()));
    }

    let format = validate_content_type(response.header("content-type"))?;
    if let Some(len) = response
        .header("content-length")
        .and_then(|value| value.trim().parse::<usize>().ok())
        && len > MAX_LOGO_BYTES
    {
        return Err(LogoError::TooLarge);
    }

    let mut bytes = Vec::new();
    let mut chunks = response.chunks();
    while let Some(chunk) = chunks
        .try_next()
        .await
        .map_err(|error| LogoError::Transport(error.to_string()))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_LOGO_BYTES {
            return Err(LogoError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }

    validate_payload(format, &bytes)?;

    let hash = hex::encode(Sha256::digest(&bytes));
    let short_hash = &hash[..12];
    let new_path = format!("{LOGO_DIR}/{asset_id}-{short_hash}.{}", format.extension());
    let old_path = asset.logo_path.clone();
    let disk = storage::disk(LOGO_DISK).map_err(|error| LogoError::Internal(error.to_string()))?;

    disk.put(&new_path, bytes)
        .await
        .map_err(|error| LogoError::Internal(error.to_string()))?;

    let saved_path = new_path.clone();
    let source_name = source.trim().chars().take(30).collect::<String>();
    db::transaction(async |tx| {
        audit::set_actor(tx, "system", Origin::Api).await?;
        update!(asset {
            logo_path: saved_path,
            logo_source: source_name,
            logo_fetched_at: laravel::now(),
        })
        .await?;
        Ok(())
    })
    .await
    .map_err(|error| LogoError::Internal(error.to_string()))?;

    if let Some(prev) = old_path
        && prev != new_path
    {
        let _ = disk.delete(&prev).await;
    }

    Ok(FetchOutcome::Stored { path: new_path, format })
}

fn version_tag(path: &str) -> Option<&str> {
    let file = path.strip_prefix(&format!("{LOGO_DIR}/"))?;
    let stem = file.rsplit_once('.')?.0;
    let (_, hash) = stem.split_once('-')?;
    (!hash.is_empty() && hash.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(hash)
}

fn is_safe_svg(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if !trimmed.starts_with('<') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.contains("<svg") && !lower.contains("<script") && !lower.contains("javascript:")
}
