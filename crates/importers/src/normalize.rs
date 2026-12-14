//! Conversões de formatos brasileiros ("R$ 1.234,56", "dd/mm/aaaa", "-") para tipos.

use std::str::FromStr;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::RowError;

/// "R$ 1.234,56" → 1234.56; "10.05" → 10.05; "-" ou vazio → None.
pub fn decimal_br(s: &str) -> Result<Option<Decimal>, RowError> {
    let cleaned: String = s.replace("R$", "").chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.is_empty() || cleaned == "-" {
        return Ok(None);
    }
    let canonical = if cleaned.contains(',') {
        cleaned.replace('.', "").replace(',', ".")
    } else {
        cleaned
    };
    Decimal::from_str(&canonical)
        .map(|d| Some(d.normalize()))
        .map_err(|_| RowError::InvalidNumber {
            column: String::new(),
            value: s.to_string(),
        })
}

/// "dd/mm/aaaa" → data.
pub fn date_br(s: &str) -> Result<NaiveDate, RowError> {
    NaiveDate::parse_from_str(s.trim(), "%d/%m/%Y").map_err(|_| RowError::InvalidDate(s.to_string()))
}

/// Remove acentos, caixa e espaços repetidos: "Bonificação  em Ativos" → "bonificacao em ativos".
pub fn fold(s: &str) -> String {
    let no_accents: String = s.nfd().filter(|c| !is_combining_mark(*c)).collect();
    no_accents
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
