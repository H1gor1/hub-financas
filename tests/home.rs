use laravel::testing::prelude::*;

#[laravel::test]
async fn home_renders_the_vue_page(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_inertia()
        .component("Home")
        .has("laravelVersion");
}

#[laravel::test]
async fn health_check_is_up(app: Application) {
    app.get("/up").await.assert_ok();
}
