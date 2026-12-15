use laravel::prelude::*;

use crate::http::handlers::{
    account_balances, accounts, assets, imports, institutions, okx, portfolio, portfolio_exports, transactions,
};

pub fn routes(route: &mut Router) {
    route.redirect("/", "/portfolio");

    route.post("/institutions", institutions::store);
    route.patch("/institutions/{institution}", institutions::update);
    route.delete("/institutions/{institution}", institutions::destroy);

    route.get("/accounts", accounts::index);
    route.post("/accounts", accounts::store);
    route.patch("/accounts/{account}", accounts::update);
    route.delete("/accounts/{account}", accounts::destroy);
    route.post("/accounts/{account}/balance", account_balances::store);

    route.get("/assets", assets::index);
    route.post("/assets", assets::store);
    route.patch("/assets/{asset}", assets::update);
    route.delete("/assets/{asset}", assets::destroy);

    route.get("/transactions", transactions::index);
    route.post("/transactions", transactions::store);
    route.patch("/transactions/{transaction}", transactions::update);
    route.delete("/transactions/{transaction}", transactions::destroy);

    route.get("/portfolio", portfolio::index);
    route.get("/portfolio/export.csv", portfolio_exports::csv);
    route.get("/portfolio/export.xlsx", portfolio_exports::xlsx);

    route.get("/imports", imports::index);
    route.post("/imports", imports::store);
    route.get("/imports/review", imports::review);
    route.get("/imports/{import_batch}", imports::show);
    route.post("/imports/{import_batch}/confirm", imports::confirm);
    route.post("/import-rows/{import_row}/resolve", imports::resolve);

    route.get("/integrations/okx", okx::index);
    route.post("/integrations/okx", okx::store);

    route.fallback(async || laravel::abort(404));
}
