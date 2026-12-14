use app::testing::via_proxy;
use laravel::testing::prelude::*;

#[laravel::test]
async fn home_renders_the_vue_page(app: Application) {
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Home")
        .has("laravelVersion");
}
