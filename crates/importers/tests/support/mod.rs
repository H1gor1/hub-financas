//! Gera planilhas .xlsx fictícias em memória para os testes (nenhum arquivo real no repo).
#![allow(dead_code)]

use rust_xlsxwriter::Workbook;

/// Uma célula de teste: texto ou número (o Excel da B3 traz os dois).
pub enum Cell {
    Text(&'static str),
    Num(f64),
}
pub use Cell::{Num, Text};

/// Uma aba de teste: (nome, cabeçalho, linhas).
pub type SheetSpec<'a> = (&'a str, &'a [&'a str], Vec<Vec<Cell>>);

/// Monta um .xlsx com uma aba por item de `sheets`.
pub fn xlsx(sheets: &[SheetSpec]) -> Vec<u8> {
    let mut wb = Workbook::new();
    for (name, header, rows) in sheets {
        let ws = wb.add_worksheet();
        ws.set_name(*name).unwrap();
        for (col, h) in header.iter().enumerate() {
            ws.write_string(0, col as u16, *h).unwrap();
        }
        for (r, row) in rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let (r, c) = (r as u32 + 1, c as u16);
                match cell {
                    Text(s) => ws.write_string(r, c, *s).unwrap(),
                    Num(n) => ws.write_number(r, c, *n).unwrap(),
                };
            }
        }
    }
    wb.save_to_buffer().unwrap()
}

pub const MOVEMENT_HEADER: &[&str] = &[
    "Entrada/Saída",
    "Data",
    "Movimentação",
    "Produto",
    "Instituição",
    "Quantidade",
    "Preço unitário",
    "Valor da Operação",
];

/// Linha da Movimentação no formato da B3 (dados fictícios).
pub fn movement(
    dir: &'static str,
    date: &'static str,
    kind: &'static str,
    product: &'static str,
    qty: Cell,
    price: Cell,
    value: Cell,
) -> Vec<Cell> {
    vec![
        Text(dir),
        Text(date),
        Text(kind),
        Text(product),
        Text("CORRETORA FICTICIA S.A."),
        qty,
        price,
        value,
    ]
}
