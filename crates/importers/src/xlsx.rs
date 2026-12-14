//! Abre a planilha e entrega cada aba como cabeçalho + linhas de células simples.

use std::collections::HashMap;
use std::io::Cursor;

use calamine::{Data, Reader, open_workbook_auto_from_rs};
use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::normalize::{date_br, decimal_br, fold};
use crate::{ImportError, RowError};

/// Célula já sem os detalhes do calamine.
#[derive(Debug, Clone)]
pub(crate) enum Cell {
    Empty,
    Text(String),
    Number(f64),
    Date(NaiveDate),
}

impl Cell {
    fn from_data(d: &Data) -> Self {
        match d {
            Data::Empty => Cell::Empty,
            Data::String(s) if s.trim().is_empty() => Cell::Empty,
            Data::String(s) => Cell::Text(s.trim().to_string()),
            Data::Float(f) => Cell::Number(*f),
            Data::Int(i) => Cell::Number(*i as f64),
            Data::DateTime(dt) => dt.as_datetime().map(|d| Cell::Date(d.date())).unwrap_or(Cell::Empty),
            other => Cell::Text(other.to_string()),
        }
    }

    /// Texto para exibir na prévia e para compor o hash.
    pub fn display(&self) -> String {
        match self {
            Cell::Empty => String::new(),
            Cell::Text(s) => s.clone(),
            Cell::Number(n) => format!("{n}"),
            Cell::Date(d) => d.format("%d/%m/%Y").to_string(),
        }
    }

    pub fn decimal(&self, column: &str) -> Result<Option<Decimal>, RowError> {
        let text = match self {
            Cell::Number(n) => format!("{n}"), // menor representação exata do f64 do Excel
            other => other.display(),
        };
        decimal_br(&text).map_err(|_| RowError::InvalidNumber {
            column: column.into(),
            value: text,
        })
    }

    pub fn date(&self) -> Result<NaiveDate, RowError> {
        match self {
            Cell::Date(d) => Ok(*d),
            other => date_br(&other.display()),
        }
    }
}

pub(crate) struct Sheet {
    pub name: String,
    /// Nome normalizado da coluna → índice.
    columns: HashMap<String, usize>,
    pub header: Vec<String>,
    /// (linha no Excel, células)
    pub rows: Vec<(usize, Vec<Cell>)>,
}

impl Sheet {
    /// Índice de uma coluna pelo nome, ignorando acento/caixa e a ordem das colunas.
    pub fn column(&self, name: &str) -> Result<usize, ImportError> {
        self.columns
            .get(&fold(name))
            .copied()
            .ok_or_else(|| ImportError::MissingColumn(name.to_string()))
    }

    pub fn has_column(&self, name: &str) -> bool {
        self.columns.contains_key(&fold(name))
    }
}

/// Lê todas as abas. A primeira linha não vazia de cada aba é o cabeçalho.
pub(crate) fn read_sheets(bytes: &[u8]) -> Result<Vec<Sheet>, ImportError> {
    let mut wb = open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|e| ImportError::Unreadable(e.to_string()))?;
    let names = wb.sheet_names().to_vec();
    if names.is_empty() {
        return Err(ImportError::NoSheet);
    }
    let mut sheets = Vec::new();
    for name in names {
        let range = wb
            .worksheet_range(&name)
            .map_err(|e| ImportError::Unreadable(e.to_string()))?;
        let first_row = range.start().map(|(r, _)| r as usize).unwrap_or(0);
        let mut rows = range
            .rows()
            .enumerate()
            .map(|(i, r)| (first_row + i + 1, r.iter().map(Cell::from_data).collect::<Vec<_>>()));

        let Some((_, header_cells)) = rows
            .by_ref()
            .find(|(_, cells)| cells.iter().any(|c| !matches!(c, Cell::Empty)))
        else {
            sheets.push(Sheet {
                name,
                columns: HashMap::new(),
                header: vec![],
                rows: vec![],
            });
            continue;
        };
        let header: Vec<String> = header_cells.iter().map(Cell::display).collect();
        let columns = header
            .iter()
            .enumerate()
            .filter(|(_, h)| !h.is_empty())
            .map(|(i, h)| (fold(h), i))
            .collect();
        let rows = rows
            .filter(|(_, cells)| cells.iter().any(|c| !matches!(c, Cell::Empty)))
            .collect();
        sheets.push(Sheet {
            name,
            columns,
            header,
            rows,
        });
    }
    Ok(sheets)
}

/// Célula da coluna `idx` (vazia se a linha for mais curta).
pub(crate) fn cell(cells: &[Cell], idx: usize) -> &Cell {
    cells.get(idx).unwrap_or(&Cell::Empty)
}
