//! Planilha "Posição": abas Acoes, ETF, Fundo de Investimento e Renda Fixa, cada uma com
//! Código de Negociação, Quantidade, Preço de Fechamento e Valor Atualizado.
//! Serve para conferir a posição calculada pelo sistema; nunca altera lançamentos.

use rust_decimal::Decimal;

use crate::hash::Occurrences;
use crate::normalize::fold;
use crate::xlsx::{Sheet, cell, read_sheets};
use crate::{ImportError, ParsedRow, RowError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PositionSheet {
    Stocks,
    Etf,
    Funds,
    FixedIncome,
}

impl PositionSheet {
    fn from_sheet_name(name: &str) -> Option<Self> {
        match fold(name).as_str() {
            "acoes" => Some(Self::Stocks),
            "etf" => Some(Self::Etf),
            "fundo de investimento" => Some(Self::Funds),
            "renda fixa" => Some(Self::FixedIncome),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PositionRow {
    pub sheet: PositionSheet,
    pub code: String,
    pub qty: Decimal,
    pub close_price: Option<Decimal>,
    pub market_value: Option<Decimal>,
}

/// Resultado da leitura do arquivo de Posição.
#[derive(Debug, Clone)]
pub struct PositionFile {
    pub rows: Vec<ParsedRow<PositionRow>>,
    /// Linhas de total (sem código) puladas.
    pub skipped_totals: usize,
    /// Abas que o sistema não conhece — mostradas na prévia, nunca descartadas em silêncio.
    pub ignored_sheets: Vec<String>,
}

const CODE: &str = "Código de Negociação";
const QTY: &str = "Quantidade";
const CLOSE: &str = "Preço de Fechamento";
const VALUE: &str = "Valor Atualizado";

pub fn parse_positions(bytes: &[u8]) -> Result<PositionFile, ImportError> {
    let mut file = PositionFile {
        rows: vec![],
        skipped_totals: 0,
        ignored_sheets: vec![],
    };
    let mut occurrences = Occurrences::default();

    for sheet in read_sheets(bytes)? {
        match PositionSheet::from_sheet_name(&sheet.name) {
            Some(kind) => parse_sheet(&sheet, kind, &mut occurrences, &mut file)?,
            None => file.ignored_sheets.push(sheet.name.clone()),
        }
    }
    Ok(file)
}

fn parse_sheet(
    sheet: &Sheet,
    kind: PositionSheet,
    occ: &mut Occurrences,
    file: &mut PositionFile,
) -> Result<(), ImportError> {
    let (code, qty, close, value) = (
        sheet.column(CODE)?,
        sheet.column(QTY)?,
        sheet.column(CLOSE)?,
        sheet.column(VALUE)?,
    );

    for (line, cells) in &sheet.rows {
        let c = |idx| cell(cells, idx);
        let code_text = c(code).display();
        if code_text.is_empty() {
            file.skipped_totals += 1;
            continue;
        }
        let key = [fold(&sheet.name), code_text.to_uppercase()];
        let values = [c(qty).display(), c(close).display(), c(value).display()];
        let (key_hash, content_hash) = occ.hashes(&key, &values);
        let raw = sheet
            .header
            .iter()
            .enumerate()
            .filter(|(_, h)| !h.is_empty())
            .map(|(i, h)| (h.clone(), c(i).display()))
            .collect();

        let result = (|| {
            Ok(PositionRow {
                sheet: kind.clone(),
                code: code_text.to_uppercase(),
                qty: c(qty).decimal(QTY)?.ok_or_else(|| RowError::Missing(QTY.into()))?,
                close_price: c(close).decimal(CLOSE)?,
                market_value: c(value).decimal(VALUE)?,
            })
        })();
        file.rows.push(ParsedRow {
            line: *line,
            key_hash,
            content_hash,
            raw,
            result,
        });
    }
    Ok(())
}
