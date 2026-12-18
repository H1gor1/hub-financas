mod support;

use importers::ImportError;
use importers::b3::{Direction, MovementKind, parse_movements};
use rust_decimal_macros::dec;
use support::*;

fn sample() -> Vec<u8> {
    xlsx(&[(
        "Movimentação",
        MOVEMENT_HEADER,
        vec![
            movement(
                "Credito",
                "02/01/2026",
                "Transferência - Liquidação",
                "ABCD3 - EMPRESA FICTICIA S.A.",
                Num(100.0),
                Num(10.05),
                Num(1005.0),
            ),
            movement(
                "Credito",
                "15/01/2026",
                "Dividendo",
                "ABCD3 - EMPRESA FICTICIA S.A.",
                Num(100.0),
                Text("-"),
                Text("R$ 32,10"),
            ),
            movement(
                "Credito",
                "20/01/2026",
                "Cessão de Direitos",
                "ABCD3 - EMPRESA FICTICIA S.A.",
                Num(1.0),
                Text("-"),
                Num(9.9),
            ),
        ],
    )])
}

#[test]
fn parses_known_columns_in_any_order() {
    let header: &[&str] = &[
        "Valor da Operação",
        "Produto",
        "Data",
        "Coluna Nova",
        "Movimentação",
        "Quantidade",
        "Entrada/Saída",
        "Preço unitário",
    ];
    let bytes = xlsx(&[(
        "Movimentação",
        header,
        vec![vec![
            Num(1300.0),
            Text("WXYZ11 - FUNDO FICTICIO FII"),
            Text("03/02/2026"),
            Text("x"),
            Text("Transferência - Liquidação"),
            Num(100.0),
            Text("Debito"),
            Num(13.0),
        ]],
    )]);
    let rows = parse_movements(&bytes).unwrap();
    let row = rows[0].result.as_ref().unwrap();
    assert_eq!(row.direction, Direction::Out);
    assert_eq!(row.kind, MovementKind::Settlement);
    assert_eq!(row.ticker.as_deref(), Some("WXYZ11"));
    assert_eq!(row.date, chrono::NaiveDate::from_ymd_opt(2026, 2, 3).unwrap());
    assert_eq!(row.qty, Some(dec!(100)));
    assert_eq!(row.unit_price, Some(dec!(13)));
    assert_eq!(row.amount, Some(dec!(1300)));
}

#[test]
fn dash_means_missing_price_and_text_money_is_parsed() {
    let rows = parse_movements(&sample()).unwrap();
    let dividend = rows[1].result.as_ref().unwrap();
    assert_eq!(dividend.kind, MovementKind::Dividend);
    assert_eq!(dividend.unit_price, None);
    assert_eq!(dividend.amount, Some(dec!(32.10)));
}

#[test]
fn identical_rows_get_distinct_key_hashes() {
    let buy = || {
        movement(
            "Credito",
            "02/01/2026",
            "Transferência - Liquidação",
            "ABCD3 - EMPRESA FICTICIA S.A.",
            Num(10.0),
            Num(10.0),
            Num(100.0),
        )
    };
    let rows = parse_movements(&xlsx(&[("Movimentação", MOVEMENT_HEADER, vec![buy(), buy()])])).unwrap();
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].key_hash, rows[1].key_hash);
    assert_ne!(rows[0].content_hash, rows[1].content_hash);
}

#[test]
fn same_file_twice_yields_same_hashes() {
    let a = parse_movements(&sample()).unwrap();
    let b = parse_movements(&sample()).unwrap();
    let hashes = |rows: &Vec<_>| {
        rows.iter()
            .map(|r: &importers::ParsedRow<_>| (r.key_hash.clone(), r.content_hash.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(hashes(&a), hashes(&b));
}

#[test]
fn changed_value_keeps_key_hash_but_changes_content_hash() {
    let one = |price: f64| {
        xlsx(&[(
            "Movimentação",
            MOVEMENT_HEADER,
            vec![movement(
                "Credito",
                "02/01/2026",
                "Transferência - Liquidação",
                "ABCD3 - EMPRESA FICTICIA S.A.",
                Num(10.0),
                Num(price),
                Num(price * 10.0),
            )],
        )])
    };
    let a = &parse_movements(&one(10.0)).unwrap()[0];
    let b = &parse_movements(&one(11.0)).unwrap()[0];
    assert_eq!(a.key_hash, b.key_hash);
    assert_ne!(a.content_hash, b.content_hash);
}

#[test]
fn unknown_kind_is_kept_not_dropped() {
    let rows = parse_movements(&sample()).unwrap();
    assert_eq!(rows.len(), 3);
    let row = rows[2].result.as_ref().unwrap();
    assert_eq!(row.kind, MovementKind::Unknown("Cessão de Direitos".into()));
    assert_eq!(row.raw_kind, "Cessão de Direitos");
}

#[test]
fn kind_matching_ignores_accents_and_case() {
    let bytes = xlsx(&[(
        "Movimentação",
        MOVEMENT_HEADER,
        vec![movement(
            "Credito",
            "02/01/2026",
            "JUROS SOBRE CAPITAL PROPRIO",
            "ABCD3 - EMPRESA FICTICIA S.A.",
            Num(1.0),
            Text("-"),
            Num(5.0),
        )],
    )]);
    assert_eq!(
        parse_movements(&bytes).unwrap()[0].result.as_ref().unwrap().kind,
        MovementKind::Jcp
    );
}

#[test]
fn bad_date_is_row_error_not_file_error() {
    let bytes = xlsx(&[(
        "Movimentação",
        MOVEMENT_HEADER,
        vec![
            movement(
                "Credito",
                "31/02/2026",
                "Dividendo",
                "ABCD3 - EMPRESA FICTICIA S.A.",
                Num(1.0),
                Text("-"),
                Num(5.0),
            ),
            movement(
                "Credito",
                "02/03/2026",
                "Dividendo",
                "ABCD3 - EMPRESA FICTICIA S.A.",
                Num(1.0),
                Text("-"),
                Num(5.0),
            ),
        ],
    )]);
    let rows = parse_movements(&bytes).unwrap();
    assert!(rows[0].result.is_err());
    assert!(rows[1].result.is_ok());
    assert_eq!(
        rows[0].line, 2,
        "linha 1 é o cabeçalho; números de linha iguais aos do Excel"
    );
}

#[test]
fn missing_required_column_is_file_error() {
    let header: &[&str] = &[
        "Entrada/Saída",
        "Data",
        "Produto",
        "Quantidade",
        "Preço unitário",
        "Valor da Operação",
    ];
    let err = parse_movements(&xlsx(&[("Movimentação", header, vec![])])).unwrap_err();
    assert_eq!(err, ImportError::MissingColumn("Movimentação".into()));
}

#[test]
fn fraction_and_plain_transfer_kinds_are_recognized() {
    let kinds = [
        ("Transferência", MovementKind::Transfer),
        ("Transferência - Liquidação", MovementKind::Settlement),
        ("Fração em Ativos", MovementKind::FractionToAuction),
        ("Leilão de Fração", MovementKind::FractionAuction),
    ];
    for (text, expected) in kinds {
        assert_eq!(MovementKind::from_b3(text), expected, "{text}");
    }
}
