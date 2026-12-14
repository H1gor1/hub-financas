use laravel::prelude::*;

use crate::http::handlers::{accounts, assets, home, institutions, transactions};

pub fn routes(route: &mut Router) {
    route.get("/", home::show);

    route.post("/institutions", institutions::store);
    route.patch("/institutions/{institution}", institutions::update);
    route.delete("/institutions/{institution}", institutions::destroy);

    route.get("/accounts", accounts::index);
    route.post("/accounts", accounts::store);
    route.patch("/accounts/{account}", accounts::update);
    route.delete("/accounts/{account}", accounts::destroy);

    route.get("/assets", assets::index);
    route.post("/assets", assets::store);
    route.patch("/assets/{asset}", assets::update);
    route.delete("/assets/{asset}", assets::destroy);

    route.get("/transactions", transactions::index);
    route.post("/transactions", transactions::store);
    route.patch("/transactions/{transaction}", transactions::update);
    route.delete("/transactions/{transaction}", transactions::destroy);

    route.fallback(async || laravel::abort(404));
}
