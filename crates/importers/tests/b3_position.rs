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

const FIXED_INCOME: &[&str] = &[
    "Produto",
    "Instituição",
    "Emissor",
    "Código",
    "Indexador",
    "Tipo de regime",
    "Data de Emissão",
    "Vencimento",
    "Quantidade",
    "Quantidade Disponível",
    "Quantidade Indisponível",
    "Motivo",
    "Contraparte",
    "Preço Atualizado MTM",
    "Valor Atualizado MTM",
    "Preço Atualizado CURVA",
    "Valor Atualizado CURVA",
    "Preço Atualizado FECHAMENTO",
    "Valor Atualizado FECHAMENTO",
];

fn fixed_income(price: Cell, value: Cell) -> Vec<Cell> {
    vec![
        Text("CDB"),
        Text("Corretora fictícia"),
        Text("Banco fictício"),
        Text("CDB-FICT-2028"),
        Text("CDI"),
        Text(""),
        Text("01/01/2026"),
        Text("01/01/2028"),
        Num(2.0),
        Num(2.0),
        Num(0.0),
        Text(""),
        Text(""),
        Num(900.0),
        Num(1800.0),
        price,
        value,
        Num(1100.0),
        Num(2200.0),
    ]
}

#[test]
fn reads_all_four_sheets() {
    let stocks = [
        "Produto",
        "Instituição",
        "Conta",
        "Código de Negociação",
        "CNPJ da Empresa",
        "Código ISIN / Distribuição",
        "Tipo",
        "Escriturador",
        "Quantidade",
        "Quantidade Disponível",
        "Quantidade Indisponível",
        "Motivo",
        "Preço de Fechamento",
        "Valor Atualizado",
    ];
    let etf = [
        "Produto",
        "Instituição",
        "Conta",
        "Código de Negociação",
        "CNPJ do Fundo",
        "Código ISIN / Distribuição",
        "Tipo",
        "Quantidade",
        "Quantidade Disponível",
        "Quantidade Indisponível",
        "Motivo",
        "Preço de Fechamento",
        "Valor Atualizado",
    ];
    let mut funds = etf.to_vec();
    funds.insert(7, "Administrador");

    let securities = |header: &[&str], code| {
        let data = header
            .iter()
            .map(|name| match *name {
                "Produto" => Text("Exemplo"),
                "Código de Negociação" => Text(code),
                "Quantidade" => Num(100.0),
                "Preço de Fechamento" => Num(10.5),
                "Valor Atualizado" => Num(1050.0),
                _ => Text(""),
            })
            .collect();
        vec![data, vec![Text("Total")]]
    };
    let bytes = xlsx(&[
        ("Acoes", &stocks, securities(&stocks, "ABCD3")),
        ("ETF", &etf, securities(&etf, "ETFX11")),
        ("Fundo de Investimento", &funds, securities(&funds, "WXYZ11")),
        (
            "Renda Fixa",
            FIXED_INCOME,
            vec![fixed_income(Num(1000.25), Num(2000.5)), vec![Text("Total")]],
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
    assert!(file.ignored_sheets.is_empty());
    assert_eq!(file.skipped_totals, 4);
    let rf = file.rows[3].result.as_ref().unwrap();
    assert_eq!(rf.code, "CDB-FICT-2028");
    assert_eq!(rf.qty, dec!(2));
    assert_eq!(rf.close_price, Some(dec!(1000.25)));
    assert_eq!(rf.market_value, Some(dec!(2000.5)));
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
        FIXED_INCOME,
        vec![
            fixed_income(Text("-"), Num(5123.45)),
            fixed_income(Text("-"), Text("-")),
        ],
    )]))
    .unwrap();
    let rf = file.rows[0].result.as_ref().unwrap();
    assert_eq!(rf.close_price, None);
    assert_eq!(rf.market_value, Some(dec!(5123.45)));
    let missing = file.rows[1].result.as_ref().unwrap();
    assert_eq!((missing.close_price, missing.market_value), (None, None));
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

#[test]
fn incomplete_sheet_is_reported_without_losing_valid_sheets() {
    let file = parse_positions(&xlsx(&[
        ("Renda Fixa", &["Código", "Quantidade"], vec![]),
        ("ETF", HEADER, vec![row("ETFX11", 10.0, Num(100.0), 1000.0)]),
    ]))
    .unwrap();
    assert_eq!(file.rows.len(), 1);
    assert_eq!(file.rows[0].result.as_ref().unwrap().code, "ETFX11");
    assert_eq!(file.ignored_sheets.len(), 1);
    assert!(file.ignored_sheets[0].contains("Renda Fixa"));
    assert!(file.ignored_sheets[0].contains("Preço Atualizado CURVA"));
}

#[test]
fn rejects_workbooks_without_a_usable_position_sheet() {
    let unknown = xlsx(&[("Outra", HEADER, vec![])]);
    assert!(parse_positions(&unknown).is_err());
    let incomplete = xlsx(&[("Renda Fixa", &["Código", "Quantidade"], vec![])]);
    let message = parse_positions(&incomplete).unwrap_err().to_string();
    assert!(message.contains("Renda Fixa") && message.contains("Preço Atualizado CURVA"));
}
