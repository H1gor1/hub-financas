use laravel::config::Section;
use laravel::http::{Method, Next, Request, Response, middleware};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::services::Authelia;
use crate::http::actor::Actor;

#[middleware]
pub async fn require_trusted_proxy(
    config: Section<Authelia>,
    mut request: Request,
    next: Next,
) -> laravel::Result<Response> {
    if request.path() == "/up" && matches!(*request.method(), Method::GET | Method::HEAD) {
        return Ok(next.run(request).await);
    }

    let actor = authenticate(&request, &config).ok_or_else(|| laravel::abort(401))?;
    request.headers_mut().remove("x-proxy-secret");
    request.extensions_mut().insert(actor);
    Ok(next.run(request).await)
}

fn authenticate(request: &Request, config: &Authelia) -> Option<Actor> {
    let expected = config.proxy_secret.as_deref()?;
    let secret = single_header(request, "x-proxy-secret")?;
    let user = single_header(request, "remote-user")?;
    if expected.trim().is_empty() || user.trim().is_empty() {
        return None;
    }

    // Com hashes de tamanho fixo, a comparação não termina antes se os comprimentos diferirem.
    let valid_secret = Sha256::digest(expected).ct_eq(&Sha256::digest(secret));
    (bool::from(valid_secret) && user == config.allowed_user.as_deref()?).then(|| Actor(user.to_owned()))
}

fn single_header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    let mut values = request.headers().get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}
