//! Carteira e exportação. Cenário: 100 EXMP3 a R$ 10 (custo 1000), Posição B3 com fechamento R$ 12,50.

use std::io::Cursor;

use app::models::{
    Account, AccountKind, Asset, AssetClass, B3PositionSnapshot, ImportBatch, ImportKind, Institution, InstitutionKind,
    SnapshotSheet,
};
use app::services::{export, portfolio};
use app::testing::via_proxy;
use calamine::{Data, Reader, Xlsx, open_workbook_from_rs};
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::civil::date;

#[laravel::test]
async fn portfolio_shows_value_and_result_from_last_b3_price(app: Application) {
    scenario(&app).await;

    via_proxy(app.get("/portfolio"))
        .await
        .assert_inertia()
        .component("Portfolio/Index")
        .has("holdings")
        .has("summary");

    let holdings = portfolio::holdings().await.unwrap();
    assert_eq!(holdings.len(), 2, "o ativo sem preço também aparece");

    let priced = holdings.iter().find(|h| h.symbol == "EXMP3").unwrap();
    assert_eq!(priced.accounts, "Conta A");
    assert_eq!(text(&priced.market_value), "1250");
    assert_eq!(text(&priced.result), "250");
    assert_eq!(text(&priced.result_pct), "0.25");

    let unpriced = holdings.iter().find(|h| h.symbol == "SEMP3").unwrap();
    assert!(unpriced.market_value.is_none());

    let summary = portfolio::summarize(&holdings);
    assert_eq!(summary.market_value.normalized().to_string(), "1250");
    assert_eq!(summary.unpriced_cost.normalized().to_string(), "40");
}

#[laravel::test]
async fn csv_uses_semicolon_and_decimal_comma(app: Application) {
    scenario(&app).await;

    let response = via_proxy(app.get("/portfolio/export.csv")).await;
    response.assert_ok().assert_download("carteira.csv");

    let body = response.text();
    assert!(body.contains("SEMP3;Sem preço;Ação;Conta A;10;4;40;;;;;\r\n"));
    let mut lines = body.lines();
    assert!(
        lines
            .next()
            .unwrap()
            .starts_with("\u{FEFF}Ativo;Nome;Classe;Contas;Quantidade")
    );
    assert!(
        body.contains("EXMP3;Exemplo;Ação;Conta A;100;10;1000;12,5;14/12/2026;1250;250;25\r\n"),
        "linha inesperada:\n{body}"
    );
}

#[laravel::test]
async fn xlsx_export_has_numeric_cells(app: Application) {
    scenario(&app).await;

    via_proxy(app.get("/portfolio/export.xlsx"))
        .await
        .assert_ok()
        .assert_download("carteira.xlsx");

    let bytes = export::xlsx(&portfolio::holdings().await.unwrap()).unwrap();
    let mut workbook: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes)).unwrap();
    let sheet = workbook.worksheet_range("Carteira").unwrap();

    assert_eq!(sheet.get_value((1, 0)), Some(&Data::String("EXMP3".into())));
    assert_eq!(sheet.get_value((1, 4)), Some(&Data::Float(100.0)), "quantidade");
    assert_eq!(sheet.get_value((1, 9)), Some(&Data::Float(1250.0)), "valor");
    assert_eq!(
        sheet.get_value((1, 11)),
        Some(&Data::Float(0.25)),
        "resultado em fração (formato %)"
    );
    assert!(
        matches!(sheet.get_value((1, 8)), Some(Data::DateTime(_))),
        "data do preço como data, não texto"
    );
}

async fn account(name: &str) -> Account {
    let broker = create!(Institution {
        name: "Corretora",
        kind: InstitutionKind::BrBroker
    })
    .await
    .unwrap();
    create!(Account {
        institution_id: broker.id,
        name,
        kind: AccountKind::Brokerage
    })
    .await
    .unwrap()
}

async fn scenario(app: &Application) {
    let account = account("Conta A").await;
    for (symbol, name, price) in [("EXMP3", "Exemplo", "10"), ("SEMP3", "Sem preço", "4")] {
        let asset = create!(Asset {
            symbol,
            name,
            class: AssetClass::Stock
        })
        .await
        .unwrap();
        via_proxy(app.post("/transactions"))
            .json(json!({
                "account_id": account.id, "asset_id": asset.id, "kind": "buy",
                "trade_date": "2026-12-01", "quantity": if symbol == "EXMP3" { "100" } else { "10" },
                "unit_price": price, "fees": "0",
            }))
            .await
            .assert_redirect();
    }

    snapshot("EXMP3", 14, Some("12.5")).await;
}

async fn snapshot(code: &str, day: i8, price: Option<&str>) {
    let batch = create!(ImportBatch {
        kind: ImportKind::B3Position,
        file_name: "posicao.xlsx",
        file_sha256: format!("{code}-{day}-{price:?}"),
        created_by: "local"
    })
    .await
    .unwrap();
    create!(B3PositionSnapshot {
        import_batch_id: batch.id,
        snapshot_on: date(2026, 12, day),
        sheet: SnapshotSheet::Stocks,
        code,
        quantity: "100".parse::<Decimal>().unwrap(),
        close_price: price.map(|p| p.parse::<Decimal>().unwrap()),
    })
    .await
    .unwrap();
}

fn text(value: &Option<Decimal>) -> String {
    value.as_ref().map(|v| v.normalized().to_string()).unwrap_or_default()
}

#[laravel::test]
async fn selling_one_account_removes_it_and_rounds_remaining_cost_before_result(app: Application) {
    let a = account("Conta A").await;
    let b = create!(Account {
        institution_id: a.institution_id,
        name: "Conta B",
        kind: AccountKind::Brokerage
    })
    .await
    .unwrap();
    let asset = create!(Asset {
        symbol: "exmp3",
        name: "Exemplo",
        class: AssetClass::Stock
    })
    .await
    .unwrap();

    for (account, day, kind, fees) in [
        (&a, "01", "buy", "0.03"),
        (&b, "02", "buy", "0"),
        (&a, "03", "sell", "0"),
    ] {
        via_proxy(app.post("/transactions"))
            .json(json!({
                "asset_id": asset.id, "account_id": account.id, "kind": kind,
                "trade_date": format!("2026-12-{day}"), "quantity": "1", "unit_price": "10", "fees": fees
            }))
            .await
            .assert_redirect();
    }

    snapshot("EXMP3", 12, Some("10.03")).await;
    let holdings = portfolio::holdings().await.unwrap();
    assert_eq!(holdings.len(), 1);
    let row = &holdings[0];
    assert_eq!(row.accounts, "Conta B");
    assert_eq!(row.total_cost.to_string(), "10.02");
    assert_eq!(text(&row.result), "0.01");
    assert_eq!(text(&row.result_pct), "0.000998");
    let summary = portfolio::summarize(&holdings);
    assert_eq!(Some(summary.result), row.result);
    assert_eq!(summary.result_pct, row.result_pct);
}

#[laravel::test]
async fn sold_and_deleted_assets_leave_an_empty_portfolio(app: Application) {
    scenario(&app).await;
    let account = Account::query().first().await.unwrap().unwrap();
    let holdings = portfolio::holdings().await.unwrap();
    let sold = &holdings[0];
    via_proxy(app.post("/transactions"))
        .json(json!({
            "account_id": account.id, "asset_id": sold.asset_id, "kind": "sell",
            "trade_date": "2026-12-10", "quantity": sold.quantity, "unit_price": "11"
        }))
        .await
        .assert_redirect();
    via_proxy(app.delete(format!("/assets/{}", holdings[1].asset_id)))
        .await
        .assert_redirect();

    let remaining = portfolio::holdings().await.unwrap();
    assert!(remaining.is_empty());
    let summary = portfolio::summarize(&remaining);
    assert!(summary.total_cost.is_zero() && summary.unpriced_cost.is_zero());
    assert!(summary.market_value.is_zero() && summary.result.is_zero());
    assert!(summary.result_pct.is_none());
}

#[laravel::test]
async fn latest_non_null_price_wins_by_date_then_id_and_exports_losses(app: Application) {
    scenario(&app).await;
    snapshot("exmp3", 14, Some("9")).await;
    snapshot("EXMP3", 12, Some("8")).await;
    snapshot("EXMP3", 15, None).await;

    let holdings = portfolio::holdings().await.unwrap();
    let row = &holdings[0];
    assert_eq!(row.price_on, Some(date(2026, 12, 14)));
    assert_eq!(text(&row.last_price), "9");
    assert_eq!(text(&row.result), "-100");
    assert!(export::csv(&holdings).contains(";900;-100;-10\r\n"));
    let bytes = export::xlsx(&holdings).unwrap();
    let mut workbook: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes)).unwrap();
    let sheet = workbook.worksheet_range("Carteira").unwrap();
    assert_eq!(sheet.get_value((1, 10)), Some(&Data::Float(-100.0)));
    assert_eq!(sheet.get_value((1, 11)), Some(&Data::Float(-0.1)));
}

#[laravel::test]
async fn zero_cost_has_no_percentage_and_csv_escapes_text(app: Application) {
    let account = account("+Banco").await;
    let asset = create!(Asset {
        symbol: "ZERO3",
        name: "=A;\"B\"\nC",
        class: AssetClass::Stock
    })
    .await
    .unwrap();
    via_proxy(app.post("/transactions"))
        .json(json!({
            "account_id": account.id, "asset_id": asset.id, "kind": "initial_balance",
            "trade_date": "2026-12-01", "quantity": "1.5", "unit_price": "0"
        }))
        .await
        .assert_redirect();
    snapshot("ZERO3", 14, Some("10")).await;
    let mut holdings = portfolio::holdings().await.unwrap();
    assert!(holdings[0].result_pct.is_none());
    assert!(portfolio::summarize(&holdings).result_pct.is_none());
    assert!(
        export::csv(&holdings).contains("ZERO3;\"'=A;\"\"B\"\"\nC\";Ação;'+Banco;1,5;0;0;10;14/12/2026;15;15;\r\n")
    );
    for (name, escaped) in [("-A", "'-A"), ("@A", "'@A"), ("\tA", "'\tA"), ("\rA", "\"'\rA\"")] {
        holdings[0].name = name.into();
        assert!(export::csv(&holdings).contains(&format!("ZERO3;{escaped};")));
    }
}
