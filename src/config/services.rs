use std::fmt;

use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Sentry {
    #[env("SENTRY_DSN")]
    pub dsn: Option<String>,
}

#[derive(Clone, Section)]
pub struct Authelia {
    #[env("AUTH_PROXY_SECRET")]
    pub proxy_secret: Option<String>,
    #[env("AUTH_ALLOWED_USER")]
    pub allowed_user: Option<String>,
    /// Portal do Authelia (ex.: `https://auth.higorlino.dev`), para os links de sair e de segurança.
    #[env("AUTH_PORTAL_URL")]
    pub portal_url: Option<String>,
}

#[derive(Clone, Section)]
pub struct Brapi {
    #[env("BRAPI_TOKEN")]
    pub token: Option<String>,
    #[env("BRAPI_BASE_URL")]
    pub base_url: Option<String>,
}

#[derive(Clone, Section)]
pub struct CoinGecko {
    #[env("COINGECKO_API_KEY")]
    pub api_key: Option<String>,
    #[env("COINGECKO_BASE_URL")]
    pub base_url: Option<String>,
}

#[derive(Clone, Section)]
pub struct Ptax {
    #[env("PTAX_BASE_URL")]
    pub base_url: Option<String>,
}

/// Firecrawl self-hosted no notebook `serverlocal` (ex.: `http://10.77.0.2:3002`, só pelo WireGuard).
/// Vazio desliga as notícias sem nenhuma requisição.
#[derive(Clone, Debug, Section)]
pub struct Firecrawl {
    #[env("FIRECRAWL_URL")]
    pub base_url: Option<String>,
}

impl Firecrawl {
    pub fn url(&self) -> Option<String> {
        non_empty(self.base_url.as_deref())
    }
}

/// Endereço público do MCP mostrado na tela de tokens: `MCP_PUBLIC_URL`, ou `APP_URL` + `/mcp`.
#[derive(Clone, Debug, Section)]
pub struct Mcp {
    #[env("MCP_PUBLIC_URL")]
    public_url: Option<String>,
    #[env("APP_URL")]
    app_url: Option<String>,
}

impl Mcp {
    pub fn url(&self) -> String {
        non_empty(self.public_url.as_deref()).unwrap_or_else(|| {
            let app = non_empty(self.app_url.as_deref()).unwrap_or_default();
            format!("{}/mcp", app.trim_end_matches('/'))
        })
    }
}

/// Credenciais da OKX API v5 (exclusivamente somente leitura), lidas de secrets/env.
#[derive(Clone, Section)]
pub struct Okx {
    #[env("OKX_API_KEY")]
    pub api_key: Option<String>,
    #[env("OKX_SECRET_KEY")]
    pub secret_key: Option<String>,
    #[env("OKX_PASSPHRASE")]
    pub passphrase: Option<String>,
    #[env("OKX_BASE_URL", default = "https://www.okx.com")]
    pub base_url: String,
    #[env("OKX_ACCOUNT_ID")]
    pub account_id: Option<i64>,
}

#[derive(Clone)]
pub struct OkxCredentials {
    pub api_key: String,
    pub secret_key: String,
    pub passphrase: String,
}

impl Okx {
    /// Devolve as credenciais apenas quando chave, segredo e passphrase estão todos preenchidos.
    pub fn credentials(&self) -> Option<OkxCredentials> {
        let api_key = non_empty(self.api_key.as_deref())?;
        let secret_key = non_empty(self.secret_key.as_deref())?;
        let passphrase = non_empty(self.passphrase.as_deref())?;

        Some(OkxCredentials {
            api_key,
            secret_key,
            passphrase,
        })
    }

    pub fn is_configured(&self) -> bool {
        self.credentials().is_some()
    }
}

impl fmt::Debug for Okx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Okx")
            .field("configured", &self.is_configured())
            .field("base_url", &self.base_url)
            .field("account_id", &self.account_id)
            .finish()
    }
}

impl fmt::Debug for OkxCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OkxCredentials")
            .field("api_key", &"[REDACTED]")
            .field("secret_key", &"[REDACTED]")
            .field("passphrase", &"[REDACTED]")
            .finish()
    }
}

fn non_empty(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[derive(Clone, Section)]
pub struct Pluggy {
    #[env("APP_URL")]
    app_url: Option<String>,
    #[env("PLUGGY_CLIENT_ID")]
    client_id: Option<String>,
    #[env("PLUGGY_CLIENT_SECRET")]
    secret: Option<String>,
}

impl Pluggy {
    pub fn oauth_return(&self) -> Option<String> {
        let url = providers::http::Url::parse(self.app_url.as_deref()?).ok()?;
        if url.scheme() != "https" || matches!(url.host_str()?, "localhost" | "127.0.0.1" | "[::1]") {
            return None;
        }
        Some(url.join("/connections?retorno=pluggy").ok()?.to_string())
    }

    pub fn is_configured(&self) -> bool {
        self.client_id.as_deref().is_some_and(|id| !id.trim().is_empty())
            && self.secret.as_deref().is_some_and(|secret| !secret.trim().is_empty())
    }

    pub(crate) fn client<T: providers::pluggy::Transport>(&self, transport: T) -> Option<providers::pluggy::Client<T>> {
        Some(providers::pluggy::Client::new(
            transport,
            non_empty(self.client_id.as_deref())?,
            non_empty(self.secret.as_deref())?,
        ))
    }
}

impl fmt::Debug for Pluggy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pluggy")
            .field("configured", &self.is_configured())
            .finish()
    }
}
