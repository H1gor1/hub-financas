use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub fn protect(app: Router, token: &str) -> Router {
    assert!(
        !token.is_empty() && !token.contains(char::is_whitespace),
        "MCP_BEARER_TOKEN inválido"
    );
    let digest: [u8; 32] = Sha256::digest(token).into();
    app.layer(middleware::from_fn_with_state(digest, authorize))
}

async fn authorize(State(expected): State<[u8; 32]>, mut req: Request, next: Next) -> Response {
    let mut headers = req.headers().get_all(header::AUTHORIZATION).iter();
    let valid = headers
        .next()
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.split_once(' '))
        .is_some_and(|(scheme, token)| {
            scheme.eq_ignore_ascii_case("Bearer")
                && headers.next().is_none()
                && bool::from(expected.ct_eq(&Sha256::digest(token)))
        });
    if !valid {
        return (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "Bearer")]).into_response();
    }
    req.headers_mut().remove(header::AUTHORIZATION);
    next.run(req).await
}
