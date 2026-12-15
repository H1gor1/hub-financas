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
