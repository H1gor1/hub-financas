use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use std::{
    fmt::Write,
    sync::Arc,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::Mutex;
use tokio_postgres::Client;

/// Revogar um token na tela leva no máximo isso para valer aqui.
const CACHE_TTL: Duration = Duration::from_secs(30);
/// Um token desconhecido recarrega a lista (um token recém-criado vale na hora), no máximo uma vez
/// por intervalo, para bearers inválidos não virarem uma consulta por request.
const MISS_RELOAD: Duration = Duration::from_secs(1);

/// Bearers aceitos: os tokens ativos de `mcp_tokens` e, opcionalmente, o `MCP_BEARER_TOKEN` legado.
pub struct Tokens {
    legacy: Option<[u8; 32]>,
    db: Option<Arc<Client>>,
    cache: Mutex<Option<Cache>>,
}

struct Cache {
    loaded_at: Instant,
    active: Vec<Active>,
}

struct Active {
    id: i64,
    prefix: String,
    hash: String,
    expires_at: Option<DateTime<Utc>>,
    /// Já registrado no log nesta janela do cache (um aviso por token a cada 30 s, não por request).
    logged: bool,
}

impl Tokens {
    pub fn new(db: Option<Arc<Client>>, legacy: Option<&str>) -> Self {
        let legacy = legacy.map(|token| {
            assert!(
                !token.is_empty() && !token.contains(char::is_whitespace),
                "MCP_BEARER_TOKEN inválido"
            );
            Sha256::digest(token).into()
        });
        Self {
            legacy,
            db,
            cache: Mutex::new(None),
        }
    }

    async fn accepts(&self, token: &str) -> Result<bool, tokio_postgres::Error> {
        let digest: [u8; 32] = Sha256::digest(token).into();
        if self.legacy.is_some_and(|legacy| bool::from(legacy.ct_eq(&digest))) {
            return Ok(true);
        }
        let Some(db) = &self.db else { return Ok(false) };
        let hash = hex(&digest);
        let mut cache = self.cache.lock().await;
        let older_than = |c: &Option<Cache>, age| c.as_ref().is_none_or(|c| c.loaded_at.elapsed() >= age);
        let known = |c: &Option<Cache>| c.as_ref().is_some_and(|c| c.active.iter().any(|t| t.hash == hash));
        if older_than(&cache, CACHE_TTL) || (!known(&cache) && older_than(&cache, MISS_RELOAD)) {
            *cache = Some(load(db).await?);
        }
        let now = Utc::now();
        let found = cache.as_mut().and_then(|c| {
            c.active
                .iter_mut()
                .find(|t| bool::from(t.hash.as_bytes().ct_eq(hash.as_bytes())))
        });
        Ok(match found {
            Some(token) if token.expires_at.is_none_or(|at| at > now) => {
                if !std::mem::replace(&mut token.logged, true) {
                    eprintln!("MCP: acesso com o token #{} ({}…)", token.id, token.prefix);
                }
                true
            }
            _ => false,
        })
    }
}

async fn load(db: &Client) -> Result<Cache, tokio_postgres::Error> {
    let rows = db
        .query(
            // As colunas `timestamp` guardam UTC sem fuso (padrão do Laravel for Rust).
            "SELECT id, prefix, token_hash, expires_at AT TIME ZONE 'UTC'
             FROM mcp_tokens WHERE revoked_at IS NULL",
            &[],
        )
        .await?;
    let active = rows
        .iter()
        .map(|row| {
            Ok(Active {
                id: row.try_get(0)?,
                prefix: row.try_get(1)?,
                hash: row.try_get(2)?,
                expires_at: row.try_get(3)?,
                logged: false,
            })
        })
        .collect::<Result<_, tokio_postgres::Error>>()?;
    Ok(Cache {
        loaded_at: Instant::now(),
        active,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(64), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

pub fn protect(app: Router, tokens: Tokens) -> Router {
    app.layer(middleware::from_fn_with_state(Arc::new(tokens), authorize))
}

async fn authorize(State(tokens): State<Arc<Tokens>>, mut req: Request, next: Next) -> Response {
    let mut headers = req.headers().get_all(header::AUTHORIZATION).iter();
    let bearer = headers
        .next()
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
        .map(|(_, token)| token.to_owned());
    let single = headers.next().is_none();
    let valid = match bearer {
        Some(token) if single => match tokens.accepts(&token).await {
            Ok(valid) => valid,
            Err(error) => {
                eprintln!("MCP: falha ao ler mcp_tokens: {error}");
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        },
        _ => false,
    };
    if !valid {
        return (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "Bearer")]).into_response();
    }
    req.headers_mut().remove(header::AUTHORIZATION);
    next.run(req).await
}
