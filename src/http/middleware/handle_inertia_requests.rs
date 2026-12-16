use laravel::inertia::{self, Props, props};
use laravel::prelude::*;
use serde_json::json;

use crate::config::services::Authelia;
use crate::http::actor::Actor;

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let portal = laravel::config()
            .section::<Authelia>()
            .portal_url
            .clone()
            .map(|url| url.trim().trim_end_matches('/').to_owned())
            .filter(|url| !url.is_empty());
        Ok(props! {
            name => laravel::config().app.name.clone(),
            status => request.session().ok().and_then(|session| session.get::<String>("status")),
            user => user(request),
            auth_portal => portal,
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}

/// Quem o Authelia autenticou. Nome e e-mail vêm dos cabeçalhos que o proxy repassa (`Remote-Name`,
/// `Remote-Email`); sem eles, vale o login.
fn user(request: &Request) -> Option<serde_json::Value> {
    let Actor(login) = request.extension::<Actor>()?;
    let header = |name| request.header(name).map(str::trim).filter(|value| !value.is_empty());
    Some(json!({
        "login": login,
        "name": header("remote-name").unwrap_or(login),
        "email": header("remote-email"),
    }))
}
