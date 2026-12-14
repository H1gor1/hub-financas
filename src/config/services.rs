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
