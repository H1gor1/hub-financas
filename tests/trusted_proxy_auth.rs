use app::http::actor::Actor;
use app::testing::{ALLOWED_USER, PROXY_SECRET, via_proxy};
use laravel::http::Request;
use laravel::testing::prelude::*;

#[laravel::test]
async fn missing_headers_return_401(app: Application) {
    app.get("/").await.assert_unauthorized();
    app.post("/accounts").await.assert_unauthorized();
}

#[laravel::test]
async fn missing_secret_is_401(app: Application) {
    app.get("/")
        .header("Remote-User", ALLOWED_USER)
        .await
        .assert_unauthorized();
}

#[laravel::test]
async fn missing_user_is_401(app: Application) {
    app.get("/")
        .header("X-Proxy-Secret", PROXY_SECRET)
        .await
        .assert_unauthorized();
}

#[laravel::test]
async fn wrong_secret_is_401(app: Application) {
    app.get("/")
        .header("Remote-User", ALLOWED_USER)
        .header("X-Proxy-Secret", "test-proxy-wrong!")
        .await
        .assert_unauthorized();
}

#[laravel::test]
async fn wrong_user_is_401(app: Application) {
    app.get("/")
        .header("Remote-User", "bob")
        .header("X-Proxy-Secret", PROXY_SECRET)
        .await
        .assert_unauthorized();
}

fn without_secret() -> Application {
    app::testing::configure().with_env("AUTH_PROXY_SECRET", "").create()
}

#[laravel::test(app = without_secret)]
async fn unconfigured_proxy_denies_access(app: Application) {
    via_proxy(app.get("/")).await.assert_unauthorized();
    app.get("/")
        .header("Remote-User", ALLOWED_USER)
        .header("X-Proxy-Secret", "")
        .await
        .assert_unauthorized();
}

#[laravel::test(app = without_secret)]
async fn up_is_public(app: Application) {
    app.get("/up").await.assert_ok();
}

fn with_proxy_routes() -> Application {
    app::testing::configure()
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/actor", async |request: Request| Actor::from_request(&request).0);
                route.get("/proxy-info", async |request: Request| {
                    format!("{} {}", request.ip(), request.url())
                });
            });
        })
        .create()
}

#[laravel::test(app = with_proxy_routes)]
async fn valid_headers_pass_and_set_actor(app: Application) {
    let response = via_proxy(app.get("/actor")).await;
    response.assert_ok();
    assert_eq!(response.text(), ALLOWED_USER);
}

#[laravel::test(app = with_proxy_routes)]
async fn authenticated_caddy_request_keeps_client_ip_and_https(app: Application) {
    let response = via_proxy(app.get("/proxy-info"))
        .with_ip([10, 89, 0, 1])
        .header("X-Forwarded-For", "203.0.113.7")
        .header("X-Forwarded-Host", "patrimonio.example.test")
        .header("X-Forwarded-Proto", "https")
        .await;

    response.assert_ok();
    assert_eq!(
        response.text(),
        "203.0.113.7 https://patrimonio.example.test/proxy-info"
    );
}

fn with_portal() -> Application {
    app::testing::configure()
        .with_env("AUTH_PORTAL_URL", "https://auth.example.test/")
        .create()
}

#[laravel::test(app = with_portal)]
async fn pages_share_the_authenticated_user_and_the_auth_portal(app: Application) {
    via_proxy(app.get("/"))
        .header("Remote-Name", "Higor Lino")
        .header("Remote-Email", "higor@example.test")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("user.login", ALLOWED_USER)
        .equals("user.name", "Higor Lino")
        .equals("user.email", "higor@example.test")
        .equals("auth_portal", "https://auth.example.test");
}

#[laravel::test]
async fn without_name_headers_the_login_is_the_display_name(app: Application) {
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("user.name", ALLOWED_USER)
        .equals("user.email", json!(null))
        .equals("auth_portal", json!(null));
}

fn with_portal_without_scheme() -> Application {
    app::testing::configure()
        .with_env("AUTH_PORTAL_URL", "auth.example.test")
        .create()
}

#[laravel::test(app = with_portal_without_scheme)]
async fn a_portal_without_scheme_is_not_turned_into_a_relative_link(app: Application) {
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("auth_portal", json!(null));
}
