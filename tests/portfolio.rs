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

/// Compra via HTTP (o recálculo roda na hora) e uma Posição B3 com o preço de fechamento.
async fn scenario(app: &Application) {
    let broker = create!(Institution {
        name: "Corretora",
        kind: InstitutionKind::BrBroker
    })
    .await
    .unwrap();
    let account = create!(Account {
        institution_id: broker.id,
        name: "Conta A",
        kind: AccountKind::Brokerage
    })
    .await
    .unwrap();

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

    let batch = create!(ImportBatch {
        kind: ImportKind::B3Position,
        file_name: "posicao.xlsx",
        file_sha256: "teste",
        created_by: "local"
    })
    .await
    .unwrap();
    create!(B3PositionSnapshot {
        import_batch_id: batch.id,
        snapshot_on: date(2026, 12, 14),
        sheet: SnapshotSheet::Stocks,
        code: "EXMP3",
        quantity: "100".parse::<Decimal>().unwrap(),
        close_price: Some("12.5".parse::<Decimal>().unwrap()),
    })
    .await
    .unwrap();
}

fn text(value: &Option<Decimal>) -> String {
    value.as_ref().map(|v| v.normalized().to_string()).unwrap_or_default()
}
