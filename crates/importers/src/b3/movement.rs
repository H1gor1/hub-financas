//! Planilha "Movimentação": colunas Entrada/Saída, Data, Movimentação, Produto,
//! Quantidade, Preço unitário e Valor da Operação (em qualquer ordem; colunas extras são ignoradas).

use chrono::NaiveDate;
use rust_decimal::Decimal;

use super::MovementKind;
use crate::hash::Occurrences;
use crate::normalize::fold;
use crate::xlsx::{Cell, cell, read_sheets};
use crate::{ImportError, ParsedRow, RowError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// "Credito"
    In,
    /// "Debito"
    Out,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MovementRow {
    pub direction: Direction,
    pub date: NaiveDate,
    pub kind: MovementKind,
    pub raw_kind: String,
    /// "ABCD3" extraído de "ABCD3 - EMPRESA S.A.".
    pub ticker: Option<String>,
    pub product: String,
    pub qty: Option<Decimal>,
    pub unit_price: Option<Decimal>,
    pub amount: Option<Decimal>,
}

const DIRECTION: &str = "Entrada/Saída";
const DATE: &str = "Data";
const KIND: &str = "Movimentação";
const PRODUCT: &str = "Produto";
const QTY: &str = "Quantidade";
const PRICE: &str = "Preço unitário";
const AMOUNT: &str = "Valor da Operação";

pub fn parse_movements(bytes: &[u8]) -> Result<Vec<ParsedRow<MovementRow>>, ImportError> {
    let sheets = read_sheets(bytes)?;
    let sheet = sheets
        .into_iter()
        .find(|s| s.has_column(KIND))
        .ok_or_else(|| ImportError::MissingColumn(KIND.into()))?;
    let col = |name| sheet.column(name);
    let (dir, date, kind, product, qty, price, amount) = (
        col(DIRECTION)?,
        col(DATE)?,
        col(KIND)?,
        col(PRODUCT)?,
        col(QTY)?,
        col(PRICE)?,
        col(AMOUNT)?,
    );

    let mut occurrences = Occurrences::default();
    let parsed = sheet.rows.iter().map(|(line, cells)| {
        let c = |idx| cell(cells, idx);
        let key = [
            c(date).display(),
            fold(&c(kind).display()),
            fold(&c(product).display()),
            fold(&c(dir).display()),
        ];
        let values = [hash_value(c(qty)), hash_value(c(price)), hash_value(c(amount))];
        let (key_hash, content_hash) = occurrences.hashes(&key, &values);
        let raw = sheet
            .header
            .iter()
            .enumerate()
            .filter(|(_, h)| !h.is_empty())
            .map(|(i, h)| (h.clone(), c(i).display()))
            .collect();

        let result = (|| {
            let product_text = c(product).display();
            let raw_kind = c(kind).display();
            Ok(MovementRow {
                direction: parse_direction(&c(dir).display())?,
                date: c(date).date()?,
                kind: MovementKind::from_b3(&raw_kind),
                raw_kind,
                ticker: ticker_of(&product_text),
                product: product_text,
                qty: c(qty).decimal(QTY)?,
                unit_price: c(price).decimal(PRICE)?,
                amount: c(amount).decimal(AMOUNT)?,
            })
        })();
        ParsedRow {
            line: *line,
            key_hash,
            content_hash,
            raw,
            result,
        }
    });
    Ok(parsed.collect())
}

fn parse_direction(text: &str) -> Result<Direction, RowError> {
    match fold(text).as_str() {
        "credito" => Ok(Direction::In),
        "debito" => Ok(Direction::Out),
        _ => Err(RowError::InvalidDirection(text.to_string())),
    }
}

/// "ABCD3 - EMPRESA FICTICIA S.A." → "ABCD3".
fn ticker_of(product: &str) -> Option<String> {
    let code = product.split(" - ").next()?.trim();
    (!code.is_empty() && !code.contains(' ')).then(|| code.to_uppercase())
}

/// Valor numérico normalizado para o hash (10, "10,00" e 10.0 dão o mesmo hash).
fn hash_value(c: &Cell) -> String {
    match c.decimal("") {
        Ok(Some(d)) => d.normalize().to_string(),
        Ok(None) => String::new(),
        Err(_) => c.display(),
    }
}
