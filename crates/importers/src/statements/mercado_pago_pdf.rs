//! Parser PDF da fatura do cartão de crédito Mercado Pago.
//!
//! Usa `pdf-extract` em memória (Rust puro, sem dependência externa) para extrair o texto da fatura
//! e interpretar cabeçalho (`Emitida em`, `Vence em`, `Total a pagar`, `Consumos de`), seção
//! `Movimentações na fatura` (pagamentos) e seção `Cartão ...` (compras, parcelas e compras em USD).

use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;

use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;

use crate::hash::sha256;
use crate::normalize::{date_br, decimal_br, fold};
use crate::statements::classify::{classify_card, extract_installment};
use crate::statements::{
    BalanceInfo, MovementKind, ParsedAccountKind, ParsedMovement, ParsedStatement, StatementCycle, StatementError,
    StatementFormat,
};

pub fn parse(file_name: &str, bytes: &[u8]) -> Result<ParsedStatement, StatementError> {
    let text = pdf_extract::extract_text_from_mem(bytes).map_err(|e| StatementError::InvalidPdf(e.to_string()))?;
    parse_extracted_text(file_name, &text)
}

/// Função pura separada para facilitar testes e auditoria do texto extraído.
pub fn parse_extracted_text(file_name: &str, text: &str) -> Result<ParsedStatement, StatementError> {
    let folded_all = fold(text);
    if !folded_all.contains("mercado pago") && !folded_all.contains("detalhes de consumo") {
        return Err(StatementError::UnsupportedPdfLayout(
            "PDF não contém marcadores da fatura Mercado Pago (`Mercado Pago` / `Detalhes de consumo`)".into(),
        ));
    }

    let lines: Vec<String> = text
        .lines()
        .map(|l| l.replace('\u{a0}', " ").trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    let issued_on = find_date_after_label(&lines, "emitida em:");
    let due_date = find_date_after_label(&lines, "vencimento:").or_else(|| find_date_after_heading(&lines, "vence em"));
    let reference_date = issued_on.or(due_date).ok_or_else(|| {
        StatementError::UnsupportedPdfLayout("data de emissão ou vencimento não encontrada no PDF".into())
    })?;

    let owner_hint = extract_owner_name(&lines);
    let account_number = extract_card_last_four(&lines);
    let credit_limit = find_money_after_heading(&lines, "limite total");
    let total_to_pay = extract_total_to_pay(&lines);
    let (period_start, period_end, reported_consumos) = extract_consumos_period(&lines, reference_date);

    let cycle_month = due_date.unwrap_or(reference_date).format("%Y-%m").to_string();

    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    let mut occurrences: HashMap<String, u32> = HashMap::new();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Section {
        Header,
        BillMovements,
        CardCharges,
    }

    let mut section = Section::Header;
    let mut i = 0;

    while i < lines.len() {
        let line = &lines[i];
        let fl = fold(line);

        if fl.starts_with("parcele a fatura") {
            break;
        }
        if fl == "movimentacoes na fatura" {
            section = Section::BillMovements;
            i += 1;
            continue;
        }
        if fl.starts_with("cartao ") && (line.contains('[') || fl.contains("visa") || fl.contains("master")) {
            section = Section::CardCharges;
            i += 1;
            continue;
        }

        if section == Section::Header {
            i += 1;
            continue;
        }

        // Ignora cabeçalhos repetidos de página dentro da tabela
        if fl.starts_with("data") && fl.contains("movimentacoes")
            || fl.starts_with("vencimento:")
            || fl.starts_with("detalhes de consumo")
            || fl == "valor em r$"
            || fl == "movimentacoes"
            || fl == "data"
            || fl.starts_with("total")
        {
            i += 1;
            continue;
        }

        // Tenta ler uma transação: pode vir em uma linha (`02/08 MP*MERCADOLIVRE Parcela 1 de 6 R$ 79,65`)
        // ou quebrada em várias linhas pelo extrator de PDF (`02/08`, `MP*MERCADOLIVRE`, `R$ 79,65`).
        if let Some((day_month, mut rest_tokens, consumed)) = consume_entry(&lines, i) {
            i += consumed;

            // Verifica se a próxima linha traz cotação internacional (`USD 1 = R$ 5.20 ... USD 16.20`).
            let mut fx_info: Option<(Option<Decimal>, Option<String>, Option<Decimal>)> = None;
            if i < lines.len()
                && let Some(fx) = parse_fx_line(&lines[i])
            {
                fx_info = Some(fx);
                i += 1;
            } else if i + 1 < lines.len()
                && looks_like_fx_start(&lines[i])
                && let Some(fx) = parse_fx_line(&format!("{} {}", lines[i], lines[i + 1]))
            {
                fx_info = Some(fx);
                i += 2;
            }

            let Some((desc_part, value_raw, is_negative_in_pdf)) = split_description_and_brl(&mut rest_tokens) else {
                warnings.push(format!(
                    "PDF linha {}: não foi possível separar valor em `{}`",
                    i, day_month
                ));
                continue;
            };

            let Ok(Some(abs_val)) = decimal_br(&value_raw) else {
                warnings.push(format!("PDF linha {}: valor inválido ({value_raw})", i));
                continue;
            };

            let installment = extract_installment(&desc_part);
            let Some(posted_on) = resolve_day_month(&day_month, reference_date, installment.map(|(n, _)| n)) else {
                warnings.push(format!("PDF linha {}: data inválida ({day_month})", i));
                continue;
            };
            // O PDF mostra a data da compra; a parcela 2 em diante entra na fatura no fechamento
            // (mesma data usada pela Pluggy e pelo OFX do Nubank). A chave de dedupe segue a compra.
            let billed_on = match (installment, period_end) {
                (Some((n, _)), Some(closing)) if n >= 2 => closing,
                _ => posted_on,
            };

            let signed_amount = match section {
                Section::BillMovements => {
                    // Pagamentos na fatura reduzem o saldo devedor (+)
                    if is_negative_in_pdf {
                        (-abs_val.abs()).normalize()
                    } else {
                        abs_val.abs().normalize()
                    }
                }
                Section::CardCharges => {
                    // Compras aumentam a fatura (-); estornos com `- R$` no PDF viram crédito (+)
                    if is_negative_in_pdf {
                        abs_val.abs().normalize()
                    } else {
                        (-abs_val.abs()).normalize()
                    }
                }
                _ => continue,
            };

            let cls = classify_card(&desc_part, signed_amount, None, installment);
            let kind = if section == Section::BillMovements && signed_amount.is_sign_positive() {
                MovementKind::CardPayment
            } else {
                cls.kind
            };

            let inst_key = match (cls.installment_number, cls.installment_total) {
                (Some(n), Some(t)) => format!("{n}/{t}"),
                _ => String::new(),
            };
            let base_key = if section == Section::BillMovements {
                format!(
                    "mp_cc_pay:{posted_on}:{}:{}",
                    signed_amount.normalize(),
                    fold(&desc_part)
                )
            } else {
                format!(
                    "mp_cc:{cycle_month}:{posted_on}:{}:{}:{inst_key}",
                    signed_amount.normalize(),
                    fold(&desc_part)
                )
            };
            let occ = occurrences.entry(base_key.clone()).and_modify(|n| *n += 1).or_insert(1);
            let dedupe_seed = format!("{base_key}#{occ}");
            let content_hash = sha256(&format!(
                "{dedupe_seed}|{}|{}|{}",
                signed_amount.normalize(),
                cls.description_normalized,
                cls.category.as_deref().unwrap_or("")
            ));

            let (fx_rate, original_currency, original_amount) = fx_info.unwrap_or((None, None, None));

            let mut raw = BTreeMap::new();
            raw.insert("Data".into(), day_month);
            raw.insert("Movimentação".into(), desc_part.clone());
            raw.insert("Valor".into(), value_raw);
            raw.insert(
                "Seção".into(),
                if section == Section::BillMovements {
                    "Movimentações na fatura".into()
                } else {
                    "Cartão".into()
                },
            );

            entries.push(ParsedMovement {
                line: entries.len() + 1,
                posted_on: billed_on,
                amount: signed_amount,
                currency: "BRL".into(),
                original_amount,
                original_currency,
                fx_rate,
                kind,
                external_id: None,
                description_original: desc_part,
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
            continue;
        }

        i += 1;
    }

    let computed_purchases: Decimal = entries
        .iter()
        .filter(|e| e.kind != MovementKind::CardPayment)
        .map(|e| (-e.amount).normalize())
        .sum();

    if let Some(expected_consumos) = reported_consumos
        && computed_purchases.normalize() != expected_consumos.normalize()
    {
        warnings.push(format!(
            "Soma das compras ({computed_purchases}) difere dos Consumos do resumo ({expected_consumos})"
        ));
    }

    let reported_balance = total_to_pay.map(|t| (-t.abs()).normalize());
    let as_of_date = period_end.or(issued_on).or(due_date).unwrap_or(reference_date);

    let balance_info = reported_balance.map(|bal| BalanceInfo {
        opening_balance: None,
        reported_balance: bal,
        as_of_date,
        reported_credits: None,
        reported_debits: reported_consumos.map(|c| (-c.abs()).normalize()),
        extra_yield: None,
    });

    let statement_cycle = Some(StatementCycle {
        cycle_month,
        period_start,
        period_end,
        due_date,
        issued_on,
        reported_total: reported_balance,
        purchases_total: Some((-computed_purchases).normalize()),
        credit_limit,
    });

    Ok(ParsedStatement {
        format: StatementFormat::MercadoPagoCardPdf,
        file_name: file_name.to_string(),
        institution_hint: Some("Mercado Pago".into()),
        account_kind: ParsedAccountKind::CreditCard,
        bank_code: Some("323".into()),
        account_number,
        owner_hint,
        currency: "BRL".into(),
        period_start,
        period_end,
        statement_cycle,
        balance_info,
        entries,
        warnings,
    })
}

fn find_date_after_label(lines: &[String], label: &str) -> Option<NaiveDate> {
    for (idx, line) in lines.iter().enumerate() {
        let f = fold(line);
        if let Some(pos) = f.find(label) {
            let after = line[pos..].split(':').nth(1).unwrap_or("").trim();
            if let Some(date) = find_full_date_in_str(after) {
                return Some(date);
            }
            if let Some(next) = lines.get(idx + 1)
                && let Some(date) = find_full_date_in_str(next)
            {
                return Some(date);
            }
        }
    }
    None
}

fn find_date_after_heading(lines: &[String], heading: &str) -> Option<NaiveDate> {
    for (idx, line) in lines.iter().enumerate() {
        if fold(line).contains(heading) {
            for candidate in lines.iter().skip(idx).take(4) {
                if let Some(date) = find_full_date_in_str(candidate) {
                    return Some(date);
                }
            }
        }
    }
    None
}

fn find_full_date_in_str(s: &str) -> Option<NaiveDate> {
    for token in s.split_whitespace() {
        let clean = token.trim_matches(|c: char| !c.is_ascii_digit() && c != '/');
        if clean.len() == 10
            && let Ok(d) = date_br(clean)
        {
            return Some(d);
        }
    }
    None
}

fn find_money_after_heading(lines: &[String], heading: &str) -> Option<Decimal> {
    for (idx, line) in lines.iter().enumerate() {
        if fold(line).contains(heading) {
            for candidate in lines.iter().skip(idx).take(4) {
                if let Some((_, val, _)) = extract_brl_amount(candidate)
                    && let Ok(Some(d)) = decimal_br(&val)
                {
                    return Some(d);
                }
            }
        }
    }
    None
}

fn extract_total_to_pay(lines: &[String]) -> Option<Decimal> {
    for (idx, line) in lines.iter().enumerate() {
        let f = fold(line);
        if f.contains("total a pagar") {
            for candidate in lines.iter().skip(idx).take(6) {
                if let Some((_, val, _)) = extract_brl_amount(candidate)
                    && let Ok(Some(d)) = decimal_br(&val)
                {
                    return Some(d);
                }
            }
        }
    }
    None
}

fn extract_consumos_period(
    lines: &[String],
    reference: NaiveDate,
) -> (Option<NaiveDate>, Option<NaiveDate>, Option<Decimal>) {
    for (idx, line) in lines.iter().enumerate() {
        let f = fold(line);
        if let Some(pos) = f.find("consumos de ") {
            let tail = &line[pos..];
            let dates: Vec<&str> = tail.split_whitespace().filter(|t| is_day_month(t)).collect();
            let start = dates.first().and_then(|d| resolve_day_month(d, reference, None));
            let end = dates.get(1).and_then(|d| resolve_day_month(d, reference, None));
            let mut amount = extract_brl_amount(line).and_then(|(_, v, _)| decimal_br(&v).ok().flatten());
            if amount.is_none()
                && let Some(next) = lines.get(idx + 1)
            {
                amount = extract_brl_amount(next).and_then(|(_, v, _)| decimal_br(&v).ok().flatten());
            }
            return (start, end, amount);
        }
    }
    (None, None, None)
}

fn extract_card_last_four(lines: &[String]) -> Option<String> {
    for line in lines {
        if let (Some(start), Some(end)) = (line.find('['), line.find(']'))
            && end > start
        {
            let digits: String = line[start + 1..end].chars().filter(|c| c.is_ascii_digit()).collect();
            if digits.len() >= 4 {
                return Some(digits[digits.len() - 4..].to_string());
            }
        }
    }
    None
}

fn extract_owner_name(lines: &[String]) -> Option<String> {
    for (idx, line) in lines.iter().enumerate() {
        let f = fold(line);
        if (f.starts_with("emitida em:") || f.starts_with("vencimento:")) && idx > 0 {
            let prev = lines[idx - 1].trim();
            let pf = fold(prev);
            if prev.len() >= 5
                && prev.contains(' ')
                && !pf.contains("fatura")
                && !pf.contains("mercado pago")
                && !pf.contains("vencimento")
                && prev.chars().all(|c| c.is_alphabetic() || c.is_whitespace())
            {
                return Some(prev.to_string());
            }
        }
    }
    None
}

fn is_day_month(token: &str) -> bool {
    let b = token.as_bytes();
    b.len() == 5
        && b[2] == b'/'
        && b[0].is_ascii_digit()
        && b[1].is_ascii_digit()
        && b[3].is_ascii_digit()
        && b[4].is_ascii_digit()
}

fn resolve_day_month(dm: &str, reference: NaiveDate, installment_number: Option<i16>) -> Option<NaiveDate> {
    if !is_day_month(dm) {
        return None;
    }
    let day: u32 = dm[0..2].parse().ok()?;
    let month: u32 = dm[3..5].parse().ok()?;

    // Para parcelas antigas (`Parcela n/m` com n >= 2), a compra original ocorreu aproximadamente
    // `n - 1` meses antes da emissão da fatura (podendo cruzar 1 ou mais viradas de ano).
    if let Some(n) = installment_number
        && n >= 2
    {
        let total_months = reference.year() * 12 + (reference.month() as i32 - 1) - i32::from(n - 1);
        let expected_year = total_months.div_euclid(12);
        let expected_month = (total_months.rem_euclid(12) + 1) as u32;
        let expected_approx = NaiveDate::from_ymd_opt(expected_year, expected_month, day.min(28)).unwrap_or(reference);

        let mut best: Option<(i64, NaiveDate)> = None;
        for delta_year in -1..=1 {
            let candidate_year = expected_year + delta_year;
            if let Some(candidate) = NaiveDate::from_ymd_opt(candidate_year, month, day)
                && candidate <= reference
            {
                let dist = (candidate - expected_approx).num_days().abs();
                if best.is_none_or(|(d, _)| dist < d) {
                    best = Some((dist, candidate));
                }
            }
        }
        if let Some((_, d)) = best {
            return Some(d);
        }
    }

    let year = if (month, day) > (reference.month(), reference.day()) {
        reference.year() - 1
    } else {
        reference.year()
    };
    NaiveDate::from_ymd_opt(year, month, day)
}

/// Consome uma linha de lançamento (ou sequência de linhas quando `pdf-extract` quebra colunas).
fn consume_entry(lines: &[String], start: usize) -> Option<(String, String, usize)> {
    let first = lines[start].trim();
    let first_token = first.split_whitespace().next()?;
    if !is_day_month(first_token) {
        return None;
    }

    let mut combined = first[first_token.len()..].trim().to_string();
    let mut consumed = 1;

    // Se a linha já tem `R$`, está completa.
    if extract_brl_amount(&combined).is_some() {
        return Some((first_token.to_string(), combined, consumed));
    }

    // Caso contrário, acumula linhas seguintes até encontrar `R$ ...` (limite de 4 linhas).
    while start + consumed < lines.len() && consumed < 5 {
        let next = lines[start + consumed].trim();
        let next_tok = next.split_whitespace().next().unwrap_or("");
        if is_day_month(next_tok) || fold(next).starts_with("total") || fold(next).starts_with("cartao ") {
            break;
        }
        if !combined.is_empty() {
            combined.push(' ');
        }
        combined.push_str(next);
        consumed += 1;
        if extract_brl_amount(&combined).is_some() {
            return Some((first_token.to_string(), combined, consumed));
        }
    }

    None
}

fn split_description_and_brl(text: &mut str) -> Option<(String, String, bool)> {
    let (pos, val, is_neg) = extract_brl_amount(text)?;
    let desc = text[..pos].trim().trim_end_matches('-').trim().to_string();
    if desc.is_empty() {
        return None;
    }
    Some((desc, val, is_neg))
}

/// Localiza o último `R$ 1.234,56` (com possível sinal `-` antes) na string.
fn extract_brl_amount(text: &str) -> Option<(usize, String, bool)> {
    let pos = text.rfind("R$")?;
    let before = text[..pos].trim_end();
    let is_neg = before.ends_with('-');
    let after = text[pos + 2..].trim_start();
    let neg_after = after.starts_with('-');
    let num_str: String = after
        .trim_start_matches('-')
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .collect();
    if num_str.is_empty() || !num_str.contains(',') {
        return None;
    }
    let start_pos = if is_neg { before.len().saturating_sub(1) } else { pos };
    Some((start_pos, format!("R$ {num_str}"), is_neg || neg_after))
}

fn looks_like_fx_start(line: &str) -> bool {
    let u = line.to_ascii_uppercase();
    (u.starts_with("USD ") || u.starts_with("EUR ") || u.starts_with("BRL ")) && u.contains('=')
}

fn parse_fx_line(line: &str) -> Option<(Option<Decimal>, Option<String>, Option<Decimal>)> {
    if !looks_like_fx_start(line) {
        return None;
    }
    let tokens: Vec<&str> = line.split_whitespace().collect();
    // Ex.: `USD 1 = R$ 5.2 USD 16.20` ou `BRL 0 = USD 1 = R$ 0 BRL 110.00`
    let mut fx_rate: Option<Decimal> = None;
    for win in tokens.windows(2) {
        if win[0] == "R$"
            && let Ok(rate) = Decimal::from_str(&win[1].replace(',', "."))
            && !rate.is_zero()
        {
            fx_rate = Some(rate.normalize());
        }
    }

    let (orig_curr, orig_amt) = if tokens.len() >= 2 {
        let last_amt = Decimal::from_str(&tokens[tokens.len() - 1].replace(',', ".")).ok();
        let curr = tokens[tokens.len() - 2].to_ascii_uppercase();
        if curr.len() == 3 && curr.chars().all(|c| c.is_ascii_alphabetic()) {
            (Some(curr), last_amt.map(|d| d.normalize()))
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    Some((fx_rate, orig_curr, orig_amt))
}
