//! Parser CSV da conta Mercado Pago (`INITIAL_BALANCE;CREDITS;DEBITS;FINAL_BALANCE` + tabela `RELEASE_DATE;...`).
//!
//! Trata arquivos vazios (0 lançamentos), números pt-BR (`1.091,39`), datas `dd-mm-yyyy`,
//! `REFERENCE_ID` repetido entre pagamento e reembolso, e conferência linha a linha de `PARTIAL_BALANCE`.

use std::collections::{BTreeMap, HashMap};

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::hash::sha256;
use crate::normalize::decimal_br;
use crate::statements::classify::classify_bank;
use crate::statements::{
    BalanceInfo, ParsedAccountKind, ParsedMovement, ParsedStatement, StatementError, StatementFormat,
};

pub fn matches(text: &str) -> bool {
    let head: String = text.lines().take(6).collect::<Vec<_>>().join("\n");
    head.contains("INITIAL_BALANCE;CREDITS;DEBITS;FINAL_BALANCE")
        || head.contains("RELEASE_DATE;TRANSACTION_TYPE;REFERENCE_ID")
}

pub fn parse(file_name: &str, text: &str) -> Result<ParsedStatement, StatementError> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return Err(StatementError::InvalidCsv("arquivo Mercado Pago vazio".into()));
    }

    let mut opening_balance: Option<Decimal> = None;
    let mut reported_credits: Option<Decimal> = None;
    let mut reported_debits: Option<Decimal> = None;
    let mut final_balance: Option<Decimal> = None;
    let mut warnings = Vec::new();

    if let Some(sum_idx) = lines
        .iter()
        .position(|l| l.trim().starts_with("INITIAL_BALANCE;CREDITS;DEBITS;FINAL_BALANCE"))
        && let Some(val_line) = lines.get(sum_idx + 1)
    {
        let parts: Vec<&str> = val_line.split(';').map(str::trim).collect();
        if parts.len() >= 4 {
            opening_balance = decimal_br(parts[0]).ok().flatten();
            reported_credits = decimal_br(parts[1]).ok().flatten();
            reported_debits = decimal_br(parts[2]).ok().flatten();
            final_balance = decimal_br(parts[3]).ok().flatten();
        }
    }

    let table_header_idx = lines
        .iter()
        .position(|l| l.trim().starts_with("RELEASE_DATE;TRANSACTION_TYPE;REFERENCE_ID"))
        .ok_or_else(|| StatementError::InvalidCsv("cabeçalho RELEASE_DATE;TRANSACTION_TYPE ausente".into()))?;

    let mut entries = Vec::new();
    let mut occurrences: HashMap<String, u32> = HashMap::new();
    let mut min_date: Option<NaiveDate> = None;
    let mut max_date: Option<NaiveDate> = None;
    let mut running = opening_balance;

    for (offset, raw_line) in lines[table_header_idx + 1..].iter().enumerate() {
        let line = table_header_idx + offset + 2;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<&str> = trimmed.split(';').map(str::trim).collect();
        if parts.len() < 5 {
            warnings.push(format!("Linha {line}: menos de 5 colunas ({trimmed})"));
            continue;
        }

        let date_raw = parts[0];
        let desc_raw = parts[1];
        let ref_id = parts[2];
        let amount_raw = parts[3];
        let partial_raw = parts[4];

        let Some(posted_on) = parse_mp_date(date_raw) else {
            warnings.push(format!("Linha {line}: data inválida ({date_raw})"));
            continue;
        };
        let amount = match decimal_br(amount_raw) {
            Ok(Some(v)) => v.normalize(),
            _ => {
                warnings.push(format!("Linha {line}: valor inválido ({amount_raw})"));
                continue;
            }
        };
        let partial_balance = decimal_br(partial_raw).ok().flatten().map(|v| v.normalize());

        if let (Some(prev), Some(partial)) = (running, partial_balance) {
            let expected = (prev + amount).normalize();
            if expected != partial {
                warnings.push(format!(
                    "Linha {line}: saldo parcial esperado {expected}, mas arquivo informou {partial}"
                ));
            }
            running = Some(partial);
        } else if let Some(partial) = partial_balance {
            running = Some(partial);
        }

        min_date = Some(min_date.map_or(posted_on, |d| d.min(posted_on)));
        max_date = Some(max_date.map_or(posted_on, |d| d.max(posted_on)));

        let cls = classify_bank(desc_raw, amount, None);
        let external_id = if ref_id.is_empty() {
            None
        } else {
            Some(ref_id.to_string())
        };

        // O mesmo REFERENCE_ID pode aparecer no pagamento (-40,99) e no reembolso (+40,99);
        // combinar reference_id + data + valor + ocorrência preserva ambos sem duplicar reimportações.
        let base_key = format!("mp_bank:{ref_id}:{posted_on}:{}", amount.normalize());
        let occ = occurrences.entry(base_key.clone()).and_modify(|n| *n += 1).or_insert(1);
        let dedupe_seed = format!("{base_key}#{occ}");
        let content_hash = sha256(&format!(
            "{dedupe_seed}|{}|{}|{}",
            amount.normalize(),
            cls.description_normalized,
            cls.category.as_deref().unwrap_or("")
        ));

        let mut raw = BTreeMap::new();
        raw.insert("RELEASE_DATE".into(), date_raw.to_string());
        raw.insert("TRANSACTION_TYPE".into(), desc_raw.to_string());
        raw.insert("REFERENCE_ID".into(), ref_id.to_string());
        raw.insert("TRANSACTION_NET_AMOUNT".into(), amount_raw.to_string());
        raw.insert("PARTIAL_BALANCE".into(), partial_raw.to_string());

        entries.push(ParsedMovement {
            line,
            posted_on,
            amount,
            currency: "BRL".into(),
            original_amount: None,
            original_currency: None,
            fx_rate: None,
            kind: cls.kind,
            external_id,
            description_original: desc_raw.to_string(),
            description_normalized: cls.description_normalized,
            category: cls.category,
            installment_number: None,
            installment_total: None,
            counterparty: cls.counterparty,
            transfer_candidate: cls.transfer_candidate,
            dedupe_seed,
            content_hash,
            raw,
        });
    }

    if entries.is_empty() {
        warnings.push("Extrato Mercado Pago sem lançamentos no período.".into());
    } else if let (Some(open), Some(final_bal)) = (opening_balance, final_balance) {
        let sum: Decimal = entries.iter().map(|e| e.amount).sum();
        let computed = (open + sum).normalize();
        if computed != final_bal.normalize() {
            warnings.push(format!(
                "Saldo final divergente no arquivo: inicial ({open}) + lançamentos ({sum}) = {computed}, arquivo informou {final_bal}"
            ));
        }
    }

    let balance_info = match (final_balance, max_date) {
        (Some(bal), Some(as_of)) => Some(BalanceInfo {
            opening_balance,
            reported_balance: bal.normalize(),
            as_of_date: as_of,
            reported_credits,
            reported_debits,
            extra_yield: None,
        }),
        _ => None,
    };

    Ok(ParsedStatement {
        format: StatementFormat::MercadoPagoAccountCsv,
        file_name: file_name.to_string(),
        institution_hint: Some("Mercado Pago".into()),
        account_kind: ParsedAccountKind::Checking,
        bank_code: Some("323".into()),
        account_number: None,
        owner_hint: None,
        currency: "BRL".into(),
        period_start: min_date,
        period_end: max_date,
        statement_cycle: None,
        balance_info,
        entries,
        warnings,
    })
}

fn parse_mp_date(raw: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(raw.trim(), "%d-%m-%Y")
        .or_else(|_| NaiveDate::parse_from_str(raw.trim(), "%d/%m/%Y"))
        .ok()
}
