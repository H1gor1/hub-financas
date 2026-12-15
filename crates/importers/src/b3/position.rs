//! Posição B3: preços na curva para renda fixa e de fechamento para os demais ativos.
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
    /// Nomes das abas desconhecidas e avisos de colunas ausentes nas abas conhecidas.
    pub ignored_sheets: Vec<String>,
}

const QTY: &str = "Quantidade";

pub fn parse_positions(bytes: &[u8]) -> Result<PositionFile, ImportError> {
    let mut file = PositionFile {
        rows: vec![],
        skipped_totals: 0,
        ignored_sheets: vec![],
    };
    let mut occurrences = Occurrences::default();

    let mut has_valid_sheet = false;
    for sheet in read_sheets(bytes)? {
        let Some(kind) = PositionSheet::from_sheet_name(&sheet.name) else {
            file.ignored_sheets.push(sheet.name);
            continue;
        };
        match parse_sheet(&sheet, kind, &mut occurrences, &mut file) {
            Ok(()) => has_valid_sheet = true,
            Err(error @ ImportError::MissingColumn(_)) => {
                file.ignored_sheets.push(format!("{} — {error}", sheet.name));
            }
            Err(error) => return Err(error),
        }
    }
    if !has_valid_sheet {
        return Err(ImportError::NoPositionSheet(file.ignored_sheets.join("; ")));
    }
    Ok(file)
}

fn parse_sheet(
    sheet: &Sheet,
    kind: PositionSheet,
    occ: &mut Occurrences,
    file: &mut PositionFile,
) -> Result<(), ImportError> {
    let (code_column, price_column, value_column) = match kind {
        PositionSheet::FixedIncome => ("Código", "Preço Atualizado CURVA", "Valor Atualizado CURVA"),
        _ => ("Código de Negociação", "Preço de Fechamento", "Valor Atualizado"),
    };
    let (code, qty, close, value) = (
        sheet.column(code_column)?,
        sheet.column(QTY)?,
        sheet.column(price_column)?,
        sheet.column(value_column)?,
    );

    for (line, cells) in &sheet.rows {
        let c = |idx| cell(cells, idx);
        let code_text = c(code).display();
        if code_text.is_empty() || code_text.eq_ignore_ascii_case("total") {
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
                close_price: c(close).decimal(price_column)?,
                market_value: c(value).decimal(value_column)?,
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
