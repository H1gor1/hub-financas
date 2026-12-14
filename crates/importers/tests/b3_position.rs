mod support;

use importers::b3::{PositionSheet, parse_positions};
use rust_decimal_macros::dec;
use support::*;

const HEADER: &[&str] = &[
    "Produto",
    "Instituição",
    "Código de Negociação",
    "Quantidade",
    "Preço de Fechamento",
    "Valor Atualizado",
];

fn row(code: &'static str, qty: f64, price: Cell, value: f64) -> Vec<Cell> {
    vec![
        Text("PRODUTO FICTICIO"),
        Text("CORRETORA FICTICIA S.A."),
        Text(code),
        Num(qty),
        price,
        Num(value),
    ]
}

#[test]
fn reads_all_four_sheets() {
    let bytes = xlsx(&[
        ("Acoes", HEADER, vec![row("ABCD3", 100.0, Num(10.5), 1050.0)]),
        ("ETF", HEADER, vec![row("ETFX11", 10.0, Num(100.0), 1000.0)]),
        (
            "Fundo de Investimento",
            HEADER,
            vec![row("WXYZ11", 50.0, Num(9.8), 490.0)],
        ),
        (
            "Renda Fixa",
            HEADER,
            vec![row("CDB-FICT-2028", 1.0, Text("-"), 5123.45)],
        ),
    ]);
    let file = parse_positions(&bytes).unwrap();
    let sheets: Vec<_> = file
        .rows
        .iter()
        .map(|r| r.result.as_ref().unwrap().sheet.clone())
        .collect();
    assert_eq!(
        sheets,
        vec![
            PositionSheet::Stocks,
            PositionSheet::Etf,
            PositionSheet::Funds,
            PositionSheet::FixedIncome
        ]
    );
    let stock = file.rows[0].result.as_ref().unwrap();
    assert_eq!(stock.code, "ABCD3");
    assert_eq!(stock.qty, dec!(100));
    assert_eq!(stock.close_price, Some(dec!(10.5)));
    assert_eq!(stock.market_value, Some(dec!(1050)));
}

#[test]
fn missing_sheet_is_fine() {
    let file = parse_positions(&xlsx(&[("Acoes", HEADER, vec![row("ABCD3", 1.0, Num(1.0), 1.0)])])).unwrap();
    assert_eq!(file.rows.len(), 1);
    assert!(file.ignored_sheets.is_empty());
}

#[test]
fn total_row_is_skipped_and_counted() {
    let total = vec![Text(""), Text(""), Text(""), Text(""), Text(""), Num(1050.0)];
    let file = parse_positions(&xlsx(&[(
        "Acoes",
        HEADER,
        vec![row("ABCD3", 100.0, Num(10.5), 1050.0), total],
    )]))
    .unwrap();
    assert_eq!(file.rows.len(), 1);
    assert_eq!(file.skipped_totals, 1);
}

#[test]
fn fixed_income_without_close_price() {
    let file = parse_positions(&xlsx(&[(
        "Renda Fixa",
        HEADER,
        vec![row("CDB-FICT-2028", 1.0, Text("-"), 5123.45)],
    )]))
    .unwrap();
    let rf = file.rows[0].result.as_ref().unwrap();
    assert_eq!(rf.close_price, None);
    assert_eq!(rf.market_value, Some(dec!(5123.45)));
}

#[test]
fn unknown_sheet_is_reported_not_silently_dropped() {
    let file = parse_positions(&xlsx(&[
        ("Acoes", HEADER, vec![row("ABCD3", 1.0, Num(1.0), 1.0)]),
        ("Tesouro Direto", HEADER, vec![row("TESOURO-FICT", 1.0, Num(1.0), 1.0)]),
    ]))
    .unwrap();
    assert_eq!(file.ignored_sheets, vec!["Tesouro Direto".to_string()]);
}

#[test]
fn reimport_gives_same_hashes() {
    let bytes = xlsx(&[("Acoes", HEADER, vec![row("ABCD3", 100.0, Num(10.5), 1050.0)])]);
    let (a, b) = (parse_positions(&bytes).unwrap(), parse_positions(&bytes).unwrap());
    assert_eq!(a.rows[0].content_hash, b.rows[0].content_hash);
}
