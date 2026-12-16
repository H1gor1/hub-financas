//! Parser CSV do cartão de crédito Inter (`"Data","Lançamento","Categoria","Tipo","Valor"`).
//!
//! O Inter não inclui ID externo e permite exportar períodos sobrepostos; duas compras idênticas
//! no mesmo dia são legítimas, então o dedupe usa `(data, valor, descrição, tipo) + ocorrência`.

use std::collections::{BTreeMap, HashMap};

use chrono::NaiveDate;
use csv::ReaderBuilder;

use crate::hash::sha256;
use crate::normalize::{date_br, decimal_br, fold};
use crate::statements::classify::{classify_card, extract_installment, is_card_bill_payment};
use crate::statements::{ParsedAccountKind, ParsedMovement, ParsedStatement, StatementError, StatementFormat};

pub fn matches(text: &str) -> bool {
    let Some(first_line) = text.lines().next() else {
        return false;
    };
    let f = fold(first_line);
    f.contains("data")
        && f.contains("lancamento")
        && f.contains("categoria")
        && f.contains("tipo")
        && f.contains("valor")
}

pub fn parse(file_name: &str, text: &str) -> Result<ParsedStatement, StatementError> {
    let mut reader = ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_reader(text.as_bytes());

    let headers: Vec<String> = reader
        .headers()
        .map_err(|e| StatementError::InvalidCsv(e.to_string()))?
        .iter()
        .map(|h| h.trim().to_string())
        .collect();

    let col = |target: &str| -> Result<usize, StatementError> {
        headers
            .iter()
            .position(|h| fold(h) == target)
            .ok_or_else(|| StatementError::InvalidCsv(format!("coluna `{target}` ausente")))
    };

    let idx_date = col("data")?;
    let idx_desc = col("lancamento")?;
    let idx_cat = col("categoria")?;
    let idx_type = col("tipo")?;
    let idx_value = col("valor")?;

    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    let mut occurrences: HashMap<String, u32> = HashMap::new();
    let mut min_date: Option<NaiveDate> = None;
    let mut max_date: Option<NaiveDate> = None;

    for (idx, record) in reader.records().enumerate() {
        let line = idx + 2;
        let record = match record {
            Ok(r) => r,
            Err(e) => {
                warnings.push(format!("Linha {line}: erro ao ler CSV ({e})"));
                continue;
            }
        };

        let get = |i: usize| record.get(i).map(str::trim).unwrap_or("");
        let date_raw = get(idx_date);
        let desc_raw = get(idx_desc);
        let cat_raw = get(idx_cat);
        let type_raw = get(idx_type);
        let value_raw = get(idx_value);

        if date_raw.is_empty() && desc_raw.is_empty() && value_raw.is_empty() {
            continue;
        }

        let posted_on = match date_br(date_raw) {
            Ok(d) => d,
            Err(_) => {
                warnings.push(format!("Linha {line}: data inválida ({date_raw})"));
                continue;
            }
        };

        let parsed_val = match decimal_br(value_raw) {
            Ok(Some(v)) => v,
            _ => {
                warnings.push(format!("Linha {line}: valor inválido ({value_raw})"));
                continue;
            }
        };

        min_date = Some(min_date.map_or(posted_on, |d| d.min(posted_on)));
        max_date = Some(max_date.map_or(posted_on, |d| d.max(posted_on)));

        // No CSV do Inter, todos os valores vêm positivos; compras e IOF são despesas (−)
        // enquanto pagamentos da fatura e estornos são créditos (+).
        let folded_desc = fold(desc_raw);
        let is_credit = is_card_bill_payment(&folded_desc)
            || folded_desc.starts_with("estorno")
            || folded_desc.starts_with("credito")
            || parsed_val.is_sign_negative();
        let signed_amount = if is_credit {
            parsed_val.abs().normalize()
        } else {
            (-parsed_val.abs()).normalize()
        };

        let installment_from_type = extract_installment(type_raw).or_else(|| parse_short_installment(type_raw));
        let cls = classify_card(desc_raw, signed_amount, Some(cat_raw), installment_from_type);

        // Dedupe por ocorrência no dia: preserva duas compras idênticas legítimas no mesmo dia,
        // mas deduplica perfeitamente quando arquivos de períodos sobrepostos são reimportados.
        let base_key = format!(
            "inter_cc:{}:{}:{}:{}",
            posted_on,
            signed_amount.normalize(),
            fold(desc_raw),
            fold(type_raw)
        );
        let occ = occurrences.entry(base_key.clone()).and_modify(|n| *n += 1).or_insert(1);
        let dedupe_seed = format!("{base_key}#{occ}");
        let content_hash = sha256(&format!(
            "{dedupe_seed}|{}|{}|{}",
            signed_amount.normalize(),
            cls.description_normalized,
            cls.category.as_deref().unwrap_or("")
        ));

        let mut raw = BTreeMap::new();
        raw.insert("Data".into(), date_raw.to_string());
        raw.insert("Lançamento".into(), desc_raw.to_string());
        raw.insert("Categoria".into(), cat_raw.to_string());
        raw.insert("Tipo".into(), type_raw.to_string());
        raw.insert("Valor".into(), value_raw.to_string());

        entries.push(ParsedMovement {
            line,
            posted_on,
            amount: signed_amount,
            currency: "BRL".into(),
            original_amount: None,
            original_currency: None,
            fx_rate: None,
            kind: cls.kind,
            external_id: None,
            description_original: desc_raw.to_string(),
            description_normalized: cls.description_normalized,
            category: cls.category,
            installment_number: cls.installment_number,
            installment_total: cls.installment_total,
            counterparty: cls.counterparty,
            transfer_candidate: cls.transfer_candidate,
            dedupe_seed,
            content_hash,
            raw,
        });
    }

    Ok(ParsedStatement {
        format: StatementFormat::InterCardCsv,
        file_name: file_name.to_string(),
        institution_hint: Some("Inter".into()),
        account_kind: ParsedAccountKind::CreditCard,
        bank_code: Some("077".into()),
        account_number: None,
        owner_hint: None,
        currency: "BRL".into(),
        period_start: min_date,
        period_end: max_date,
        statement_cycle: None,
        balance_info: None,
        entries,
        warnings,
    })
}

/// Reconhece formatos curtos na coluna `Tipo` como `"2/6"` ou `"Parcela 2/6"`.
fn parse_short_installment(s: &str) -> Option<(i16, i16)> {
    let trimmed = s.trim();
    let (a, b) = trimmed.split_once('/')?;
    let num: i16 = a.trim().parse().ok()?;
    let total: i16 = b.trim().parse().ok()?;
    if num >= 1 && total >= num && total <= 120 {
        Some((num, total))
    } else {
        None
    }
}
