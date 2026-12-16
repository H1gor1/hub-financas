use laravel::http::HeaderMap;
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
            .filter(|url| url.starts_with("https://") || url.starts_with("http://"));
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
    let headers = request.headers();
    Some(json!({
        "login": login,
        "name": display_header(headers, "remote-name").unwrap_or(login),
        "email": display_header(headers, "remote-email"),
    }))
}

/// O Authelia manda o nome em UTF-8 cru ("João"); `Request::header` só aceita ASCII e o descartaria.
fn display_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let value = std::str::from_utf8(headers.get(name)?.as_bytes()).ok()?.trim();
    (!value.is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    use laravel::http::{HeaderMap, HeaderValue};

    use super::display_header;

    #[test]
    fn accented_names_from_the_proxy_are_kept() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "remote-name",
            HeaderValue::from_bytes(" João Conceição ".as_bytes()).unwrap(),
        );
        headers.insert("remote-email", HeaderValue::from_bytes(&[0xff, 0xfe]).unwrap());
        assert_eq!(display_header(&headers, "remote-name"), Some("João Conceição"));
        assert_eq!(display_header(&headers, "remote-email"), None);
        assert_eq!(display_header(&headers, "remote-user"), None);
    }
}
