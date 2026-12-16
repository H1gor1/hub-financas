//! Parser OFX (SGML/XML) para conta corrente (`BANKMSGSRSV1`) e cartão de crédito (`CREDITCARDMSGSRSV1`).

use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::hash::sha256;
use crate::normalize::fold;
use crate::statements::classify::{classify_bank, classify_card};
use crate::statements::{
    BalanceInfo, MovementKind, ParsedAccountKind, ParsedMovement, ParsedStatement, StatementCycle, StatementError,
    StatementFormat,
};

pub fn parse(file_name: &str, text: &str) -> Result<ParsedStatement, StatementError> {
    let ofx_start = text
        .find("<OFX>")
        .or_else(|| find_ascii_ci(text, "<OFX>"))
        .ok_or_else(|| StatementError::InvalidOfx("tag <OFX> não encontrada".into()))?;
    let body = &text[ofx_start..];

    let is_credit_card = find_ascii_ci(body, "<CREDITCARDMSGSRSV1>").is_some();
    let is_bank = find_ascii_ci(body, "<BANKMSGSRSV1>").is_some();
    if !is_credit_card && !is_bank {
        return Err(StatementError::InvalidOfx(
            "bloco BANKMSGSRSV1 ou CREDITCARDMSGSRSV1 ausente".into(),
        ));
    }

    let format = if is_credit_card {
        StatementFormat::OfxCreditCard
    } else {
        StatementFormat::OfxBank
    };
    let account_kind = if is_credit_card {
        ParsedAccountKind::CreditCard
    } else {
        ParsedAccountKind::Checking
    };

    let org = extract_tag(body, "ORG");
    let fid = extract_tag(body, "FID");
    let bank_id = extract_tag(body, "BANKID").or(fid.clone());
    let acct_id = extract_tag(body, "ACCTID");
    let currency = extract_tag(body, "CURDEF")
        .map(|c| c.to_uppercase())
        .filter(|c| c.len() == 3)
        .unwrap_or_else(|| "BRL".to_string());

    let institution_hint = infer_institution(org.as_deref(), bank_id.as_deref());

    let tranlist = extract_block(body, "BANKTRANLIST").unwrap_or(body);
    let period_start = extract_tag(tranlist, "DTSTART").and_then(|s| parse_ofx_date(&s));
    let period_end = extract_tag(tranlist, "DTEND").and_then(|s| parse_ofx_date(&s));

    let extra_yield = extract_rendimento_liquido(body);
    let balance_info = extract_block(body, "LEDGERBAL").and_then(|bal| {
        let amt = extract_tag(bal, "BALAMT").and_then(|v| parse_ofx_decimal(&v))?;
        let as_of = extract_tag(bal, "DTASOF")
            .and_then(|v| parse_ofx_date(&v))
            .or(period_end)?;
        Some(BalanceInfo {
            opening_balance: None,
            reported_balance: amt,
            as_of_date: as_of,
            reported_credits: None,
            reported_debits: None,
            extra_yield,
        })
    });

    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    let mut occurrences: HashMap<String, u32> = HashMap::new();

    for (idx, block) in extract_blocks(tranlist, "STMTTRN").into_iter().enumerate() {
        let line = idx + 1;
        let trntype = extract_tag(block, "TRNTYPE").unwrap_or_default();
        let dtposted_raw = extract_tag(block, "DTPOSTED").unwrap_or_default();
        let trnamt_raw = extract_tag(block, "TRNAMT").unwrap_or_default();
        let fitid = extract_tag(block, "FITID").filter(|s| !s.is_empty());
        let memo = extract_tag(block, "MEMO").unwrap_or_default();
        let name = extract_tag(block, "NAME").filter(|s| !s.is_empty());

        let Some(posted_on) = parse_ofx_date(&dtposted_raw) else {
            warnings.push(format!("STMTTRN #{line}: data DTPOSTED inválida ({dtposted_raw})"));
            continue;
        };
        let Some(amount) = parse_ofx_decimal(&trnamt_raw) else {
            warnings.push(format!("STMTTRN #{line}: valor TRNAMT inválido ({trnamt_raw})"));
            continue;
        };

        let description_original = if !memo.is_empty() {
            memo.clone()
        } else {
            name.clone().unwrap_or_else(|| trntype.clone())
        };

        let cls = if is_credit_card {
            classify_card(&description_original, amount, None, None)
        } else {
            classify_bank(&description_original, amount, name.as_deref())
        };

        // No cartão Nubank, o mesmo FITID se repete entre parcelas e entre compra + IOF;
        // incluir data, valor, descrição normalizada e ocorrência garante dedupe estável sem colapso.
        let base_key = if is_credit_card {
            format!(
                "ofx_cc:{}:{}:{}:{}",
                fitid.as_deref().unwrap_or(""),
                posted_on,
                amount.normalize(),
                fold(&description_original)
            )
        } else {
            format!(
                "ofx_bank:{}:{}:{}",
                fitid.as_deref().unwrap_or(""),
                posted_on,
                amount.normalize()
            )
        };
        let occ = occurrences.entry(base_key.clone()).and_modify(|n| *n += 1).or_insert(1);
        let dedupe_seed = format!("{base_key}#{occ}");
        let content_hash = sha256(&format!(
            "{dedupe_seed}|{}|{}|{}",
            amount.normalize(),
            cls.description_normalized,
            cls.category.as_deref().unwrap_or("")
        ));

        let mut raw = BTreeMap::new();
        raw.insert("TRNTYPE".into(), trntype);
        raw.insert("DTPOSTED".into(), dtposted_raw);
        raw.insert("TRNAMT".into(), trnamt_raw);
        if let Some(id) = &fitid {
            raw.insert("FITID".into(), id.clone());
        }
        if let Some(n) = &name {
            raw.insert("NAME".into(), n.clone());
        }
        raw.insert("MEMO".into(), memo);

        entries.push(ParsedMovement {
            line,
            posted_on,
            amount: amount.normalize(),
            currency: currency.clone(),
            original_amount: None,
            original_currency: None,
            fx_rate: None,
            kind: cls.kind,
            external_id: fitid,
            description_original,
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

    // No Nubank conta corrente, `RENDIMENTO LIQUIDO` aparece em `<BALLIST>` fora do `<BANKTRANLIST>`,
    // mas compõe o `LEDGERBAL`. Quando diferente de zero, geramos um lançamento de rendimento sintético.
    if !is_credit_card
        && let Some(yield_amt) = extra_yield
        && !yield_amt.is_zero()
        && let Some(posted_on) = period_end.or_else(|| balance_info.as_ref().map(|b| b.as_of_date))
    {
        let start_str = period_start.map(|d| d.to_string()).unwrap_or_default();
        let dedupe_seed = format!("ofx_yield:{start_str}:{posted_on}:{}", yield_amt.normalize());
        let description_original = "Rendimento líquido no período (RDB)".to_string();
        let content_hash = sha256(&format!("{dedupe_seed}|{}", yield_amt.normalize()));
        let mut raw = BTreeMap::new();
        raw.insert("SOURCE".into(), "BALLIST:RENDIMENTO LIQUIDO".into());
        raw.insert("VALUE".into(), yield_amt.normalize().to_string());
        raw.insert("DTEND".into(), posted_on.to_string());

        entries.push(ParsedMovement {
            line: entries.len() + 1,
            posted_on,
            amount: yield_amt.normalize(),
            currency: currency.clone(),
            original_amount: None,
            original_currency: None,
            fx_rate: None,
            kind: MovementKind::Interest,
            external_id: None,
            description_original: description_original.clone(),
            description_normalized: description_original,
            category: Some("yield".into()),
            installment_number: None,
            installment_total: None,
            counterparty: None,
            transfer_candidate: None,
            dedupe_seed,
            content_hash,
            raw,
        });
    }

    let statement_cycle = if is_credit_card {
        let due_date = extract_date_from_filename(file_name);
        let cycle_month = due_date
            .map(|d| d.format("%Y-%m").to_string())
            .or_else(|| {
                period_end
                    .or_else(|| balance_info.as_ref().map(|b| b.as_of_date))
                    .map(|d| d.format("%Y-%m").to_string())
            })
            .unwrap_or_else(|| "unknown".to_string());
        let purchases_total: Decimal = entries
            .iter()
            .filter(|e| e.kind != MovementKind::CardPayment)
            .map(|e| e.amount)
            .sum();
        Some(StatementCycle {
            cycle_month,
            period_start,
            period_end,
            due_date,
            issued_on: period_end,
            reported_total: balance_info.as_ref().map(|b| b.reported_balance),
            purchases_total: Some(purchases_total.normalize()),
            credit_limit: None,
        })
    } else {
        None
    };

    Ok(ParsedStatement {
        format,
        file_name: file_name.to_string(),
        institution_hint,
        account_kind,
        bank_code: bank_id,
        account_number: acct_id,
        owner_hint: None,
        currency,
        period_start,
        period_end,
        statement_cycle,
        balance_info,
        entries,
        warnings,
    })
}

fn infer_institution(org: Option<&str>, bank_id: Option<&str>) -> Option<String> {
    if let Some(code) = bank_id {
        let trimmed = code.trim().trim_start_matches('0');
        match trimmed {
            "260" => return Some("Nubank".into()),
            "77" => return Some("Inter".into()),
            "323" => return Some("Mercado Pago".into()),
            _ => {}
        }
    }
    let org = org?.trim();
    let f = fold(org);
    if f.contains("nu pagamentos") || f.contains("nubank") {
        return Some("Nubank".into());
    }
    if f.contains("intermedium") || f.contains("banco inter") {
        return Some("Inter".into());
    }
    if f.contains("mercado pago") {
        return Some("Mercado Pago".into());
    }
    if org.is_empty() { None } else { Some(org.to_string()) }
}

fn extract_rendimento_liquido(body: &str) -> Option<Decimal> {
    let ballist = extract_block(body, "BALLIST")?;
    for bal in extract_blocks(ballist, "BAL") {
        let name = extract_tag(bal, "NAME").unwrap_or_default();
        if fold(&name).contains("rendimento liquido") {
            return extract_tag(bal, "VALUE").and_then(|v| parse_ofx_decimal(&v));
        }
    }
    None
}

fn extract_date_from_filename(file_name: &str) -> Option<NaiveDate> {
    let bytes = file_name.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    for i in 0..=bytes.len() - 10 {
        let slice = &file_name[i..i + 10];
        if slice.as_bytes()[4] == b'-'
            && slice.as_bytes()[7] == b'-'
            && let Ok(date) = NaiveDate::parse_from_str(slice, "%Y-%m-%d")
        {
            return Some(date);
        }
    }
    None
}

fn parse_ofx_date(raw: &str) -> Option<NaiveDate> {
    let digits: String = raw.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() < 8 {
        return None;
    }
    NaiveDate::parse_from_str(&digits[..8], "%Y%m%d").ok()
}

fn parse_ofx_decimal(raw: &str) -> Option<Decimal> {
    let cleaned = raw.trim().replace(',', ".");
    Decimal::from_str(&cleaned).ok().map(|d| d.normalize())
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w.eq_ignore_ascii_case(n))
}

/// Extrai o conteúdo entre `<TAG>` e `</TAG>` (ou até a próxima tag `<` / quebra de linha no SGML).
fn extract_tag(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = find_ascii_ci(text, &open)? + open.len();
    let rest = &text[start..];

    let end = if let Some(close_pos) = find_ascii_ci(rest, &close) {
        close_pos
    } else {
        rest.find(['\n', '\r', '<']).unwrap_or(rest.len())
    };

    Some(unescape_xml(rest[..end].trim()))
}

fn extract_block<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = find_ascii_ci(text, &open)? + open.len();
    let rest = &text[start..];
    let end = find_ascii_ci(rest, &close).unwrap_or(rest.len());
    Some(&rest[..end])
}

fn extract_blocks<'a>(text: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut blocks = Vec::new();
    let mut cursor = text;

    while let Some(pos) = find_ascii_ci(cursor, &open) {
        let after_open = &cursor[pos + open.len()..];
        if let Some(end) = find_ascii_ci(after_open, &close) {
            blocks.push(&after_open[..end]);
            cursor = &after_open[end + close.len()..];
        } else {
            // SGML sem fechamento explícito: vai até a próxima abertura da mesma tag.
            let next = find_ascii_ci(after_open, &open).unwrap_or(after_open.len());
            blocks.push(&after_open[..next]);
            cursor = &after_open[next..];
        }
    }
    blocks
}

fn unescape_xml(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}
