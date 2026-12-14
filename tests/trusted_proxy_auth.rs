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

fn with_actor_route() -> Application {
    app::testing::configure()
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/actor", async |request: Request| Actor::from_request(&request).0);
            });
        })
        .create()
}

#[laravel::test(app = with_actor_route)]
async fn valid_headers_pass_and_set_actor(app: Application) {
    let response = via_proxy(app.get("/actor")).await;
    response.assert_ok();
    assert_eq!(response.text(), ALLOWED_USER);
}
