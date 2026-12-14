use app::testing::via_proxy;
use laravel::testing::prelude::*;

#[laravel::test]
async fn home_redirects_to_portfolio(app: Application) {
    via_proxy(app.get("/")).await.assert_redirect_to("/portfolio");
}
