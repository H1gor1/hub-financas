use laravel::prelude::*;

use crate::http::handlers::{
    account_balances, account_holdings, account_net_worth, accounts, asset_logos, assets, bank_movements,
    connection_syncs, connections, imports, institutions, mcp_tokens, meal_card_entries, meal_cards, news,
    news_refreshes, news_sources, okx, okx_syncs, overview, portfolio, portfolio_exports, portfolio_status, quotes,
    statement_import_confirmations, statement_imports, statement_transfers, statements, status, transactions,
};

pub fn routes(route: &mut Router) {
    route.get("/", overview::index);

    route.post("/institutions", institutions::store);
    route.patch("/institutions/{institution}", institutions::update);
    route.delete("/institutions/{institution}", institutions::destroy);

    route.get("/accounts", accounts::index);
    route.post("/accounts", accounts::store);
    route.patch("/accounts/{account}", accounts::update);
    route.delete("/accounts/{account}", accounts::destroy);
    route.post("/accounts/{account}/balance", account_balances::store);
    route.post("/accounts/{account}/holdings", account_holdings::store);
    route.put("/accounts/{account}/net-worth", account_net_worth::update);

    route.get("/meal-cards", meal_cards::index);
    route.post("/meal-cards", meal_cards::store);
    route.get("/meal-cards/{meal_card}", meal_cards::show);
    route.patch("/meal-cards/{meal_card}", meal_cards::update);
    route.post("/meal-cards/{meal_card}/entries", meal_card_entries::store);

    route.get("/assets", assets::index);
    route.post("/assets", assets::store);
    route.get("/assets/{asset}/logo", asset_logos::show);
    route.patch("/assets/{asset}", assets::update);
    route.delete("/assets/{asset}", assets::destroy);

    route.get("/transactions", transactions::index);
    route.post("/transactions", transactions::store);
    route.patch("/transactions/{transaction}", transactions::update);
    route.delete("/transactions/{transaction}", transactions::destroy);

    route.get("/portfolio", portfolio::index);
    route.get("/portfolio/status", portfolio_status::show);
    route.post("/quotes/refresh", quotes::store);
    route.get("/portfolio/export.csv", portfolio_exports::csv);
    route.get("/portfolio/export.xlsx", portfolio_exports::xlsx);

    route.get("/imports", imports::index);
    route.post("/imports", imports::store);
    route.get("/imports/review", imports::review);
    route.get("/imports/{import_batch}", imports::show);
    route.post("/imports/{import_batch}/confirm", imports::confirm);
    route.post("/import-rows/{import_row}/resolve", imports::resolve);

    route.get("/connections", connections::index);
    route.post("/connections", connections::store);
    route.post("/connections/token", connections::tokens::store);
    route.post("/connections/syncs", connection_syncs::store);

    route.get("/statements", statements::index);
    route.get("/statements/imports", statement_imports::index);
    route.post("/statements/imports", statement_imports::store);
    route.get("/statements/imports/{import_batch}", statement_imports::show);
    route.post(
        "/statements/imports/{import_batch}/confirm",
        statement_import_confirmations::store,
    );
    route.patch("/statements/movements/{bank_movement}", bank_movements::update);
    route.delete("/statements/movements/{bank_movement}", bank_movements::destroy);
    route.post("/statements/transfers/pair", statement_transfers::store);

    route.get("/news", news::index);
    route.post("/news/refresh", news_refreshes::store);
    route.post("/news/sources", news_sources::store);
    route.delete("/news/sources/{news_source}", news_sources::destroy);

    route.get("/status", status::index);

    route.get("/integrations/okx", okx::index);
    route.post("/integrations/okx", okx_syncs::store_json);
    route.post("/integrations/okx/syncs", okx_syncs::store);

    // Fora de `/mcp*`: esse caminho vai direto do Caddy para o servidor MCP, sem Authelia.
    route.get("/integrations/mcp", mcp_tokens::index);
    route.post("/integrations/mcp", mcp_tokens::store);
    route.delete("/integrations/mcp/{mcp_token}", mcp_tokens::destroy);

    route.fallback(async || laravel::abort(404));
}
