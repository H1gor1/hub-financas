//! Normalização de descrição, extração de parcelas/contraparte, categoria padrão e detecção de
//! candidatas a transferência interna.

use rust_decimal::Decimal;

use crate::normalize::fold;
use crate::statements::{MovementKind, TransferCandidateKind};

/// Resultado da classificação heurística de um lançamento de extrato ou fatura.
#[derive(Debug, Clone)]
pub struct Classification {
    pub kind: MovementKind,
    pub description_normalized: String,
    pub category: Option<String>,
    pub installment_number: Option<i16>,
    pub installment_total: Option<i16>,
    pub counterparty: Option<String>,
    pub transfer_candidate: Option<TransferCandidateKind>,
}

/// Remove espaços duplicados e NBSP preservando caixa legível para exibição.
pub fn clean_description(raw: &str) -> String {
    raw.replace('\u{a0}', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Extrai `(parcela, total)` de trechos como `"Parcela 1/5"`, `"Parcela 2 de 6"`,
/// `"Farmacia Exemplo - NuPay - 1/3"` ou `"ESTABELECIMENTO 11/12"`.
pub fn extract_installment(text: &str) -> Option<(i16, i16)> {
    let folded = fold(text);
    if let Some(idx) = folded.find("parcela ") {
        let rest = folded[idx + "parcela ".len()..].trim_start();
        if let Some((a, b)) = split_pair(rest, '/')
            && let Some(pair) = parse_installment_pair(a, b)
        {
            return Some(pair);
        }
        if let Some((a, b)) = split_pair_str(rest, " de ")
            && let Some(pair) = parse_installment_pair(a, b)
        {
            return Some(pair);
        }
    }

    // Fallback para formatos sem a palavra "Parcela" no final da descrição
    // (ex.: "Farmacia Exemplo - NuPay - 1/3", "SERVICO EXEMPLO 11/12").
    let trimmed = folded.trim_end();
    let last_token = trimmed.split_whitespace().last()?;
    if let Some((a, b)) = last_token.split_once('/')
        && !a.is_empty()
        && !b.is_empty()
        && a.bytes().all(|c| c.is_ascii_digit())
        && b.bytes().all(|c| c.is_ascii_digit())
    {
        let before = trimmed[..trimmed.len() - last_token.len()].trim_end();
        let preceded_by_date_word =
            before.ends_with(" em") || before.ends_with(" dia") || before == "em" || before == "dia";
        if !preceded_by_date_word
            && let Some((num, total)) = parse_installment_pair(a, b)
            && (2..=48).contains(&total)
        {
            return Some((num, total));
        }
    }

    None
}

fn split_pair(s: &str, sep: char) -> Option<(&str, &str)> {
    let pos = s.find(sep)?;
    let left = s[..pos].trim();
    let right = s[pos + sep.len_utf8()..]
        .trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()?;
    Some((left, right))
}

fn split_pair_str<'a>(s: &'a str, sep: &str) -> Option<(&'a str, &'a str)> {
    let pos = s.find(sep)?;
    let left = s[..pos].trim();
    let right = s[pos + sep.len()..]
        .trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()?;
    Some((left, right))
}

fn parse_installment_pair(a: &str, b: &str) -> Option<(i16, i16)> {
    let num: i16 = a.parse().ok()?;
    let total: i16 = b.parse().ok()?;
    if num >= 1 && total >= num && total <= 120 {
        Some((num, total))
    } else {
        None
    }
}

/// Extrai nome da contraparte a partir de memos bancários comuns (Nubank, Inter, Mercado Pago).
pub fn extract_counterparty(raw: &str, name_hint: Option<&str>) -> Option<String> {
    if let Some(hint) = name_hint {
        let cleaned = clean_description(hint);
        if !cleaned.is_empty() && !is_generic_name(&cleaned) {
            return Some(cleaned);
        }
    }

    let cleaned = clean_description(raw);
    let folded = fold(&cleaned);

    // Nubank Pluggy com separador `|`: "Transferência enviada pelo Pix|NOME", "Compra no débito|ESTABELECIMENTO"
    if let Some((_, right)) = cleaned.split_once('|') {
        let candidate = right.trim();
        if !candidate.is_empty() && !is_generic_name(candidate) {
            return Some(candidate.to_string());
        }
    }

    // Nubank OFX: "Transferência enviada pelo Pix - NOME - CPF..."
    if folded.starts_with("transferencia enviada pelo pix - ")
        || folded.starts_with("transferencia recebida pelo pix - ")
        || folded.starts_with("transferencia recebida - ")
        || folded.starts_with("reembolso recebido pelo pix - ")
    {
        let parts: Vec<&str> = cleaned.split(" - ").collect();
        if parts.len() >= 2 {
            let candidate = parts[1].trim();
            if !candidate.is_empty() {
                return Some(candidate.to_string());
            }
        }
    }

    // Mercado Pago: "Pix recebido NOME" / "Pix enviado NOME" / "Dinheiro reservado NOME" / "Dinheiro retirado NOME"
    for prefix in [
        "Pix recebido ",
        "Pix enviado ",
        "Dinheiro reservado ",
        "Dinheiro retirado ",
        "Pagamento com Pix ",
        "Pagamento ",
        "Reembolso de pagamento ",
    ] {
        if let Some(rest) = strip_prefix_case_insensitive(&cleaned, prefix) {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }

    // Inter OFX sem NAME: `Pix enviado: "Cp :10573521-Nome"`
    if let Some(start) = cleaned.find("\"Cp :") {
        let after = &cleaned[start + 5..];
        if let Some(dash) = after.find('-') {
            let name = after[dash + 1..].trim_end_matches('"').trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }

    None
}

fn strip_prefix_case_insensitive<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let prefix_len = prefix.len();
    if text.len() >= prefix_len && text.is_char_boundary(prefix_len) && text[..prefix_len].eq_ignore_ascii_case(prefix)
    {
        return Some(&text[prefix_len..]);
    }
    None
}

fn is_generic_name(name: &str) -> bool {
    let f = fold(name);
    f.starts_with("fatura cartao") || f.starts_with("pagamento fatura") || f.starts_with("nota bov")
}

/// Verifica se `word` aparece como palavra inteira no texto já normalizado (`fold`),
/// evitando falsos positivos como `"pixel"` ao procurar `"pix"`.
pub fn has_word(folded_text: &str, word: &str) -> bool {
    folded_text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok == word)
}

/// Classifica uma movimentação de conta corrente / poupança.
pub fn classify_bank(raw: &str, amount: Decimal, name_hint: Option<&str>) -> Classification {
    let normalized = clean_description(raw);
    let f = fold(&normalized);
    let counterparty = extract_counterparty(raw, name_hint);

    // 1. Caixinha / reserva / aplicação RDB / porquinho / cofrinho
    if f.starts_with("aplicacao rdb")
        || f.starts_with("resgate rdb")
        || f.starts_with("dinheiro reservado")
        || f.starts_with("dinheiro retirado")
        || f.starts_with("aplicacao:")
        || f.starts_with("resgate:")
        || f.contains("cdb porquinho")
    {
        let kind = if amount.is_sign_negative() {
            MovementKind::TransferOut
        } else {
            MovementKind::TransferIn
        };
        return Classification {
            kind,
            description_normalized: normalized,
            category: Some("reserve".to_string()),
            installment_number: None,
            installment_total: None,
            counterparty,
            transfer_candidate: Some(TransferCandidateKind::ReserveBox),
        };
    }

    // 2. Pagamento de fatura de cartão a partir da conta corrente
    if f.contains("pagamento de fatura")
        || f.contains("pagamento fatura")
        || f.contains("fatura cartao")
        || f.contains("debito automatico fatura")
        || f.starts_with("pagto fatura")
    {
        return Classification {
            kind: MovementKind::TransferOut,
            description_normalized: normalized,
            category: Some("bill_payment".to_string()),
            installment_number: None,
            installment_total: None,
            counterparty,
            transfer_candidate: Some(TransferCandidateKind::BillPayment),
        };
    }

    // 3. Rendimentos / juros
    if f.starts_with("rendimentos") || f.starts_with("rendimento liquido") {
        return Classification {
            kind: MovementKind::Interest,
            description_normalized: normalized,
            category: Some("yield".to_string()),
            installment_number: None,
            installment_total: None,
            counterparty,
            transfer_candidate: None,
        };
    }

    // 4. Pix (palavra inteira, para não confundir com "Google Pixel" etc.)
    let is_pix = has_word(&f, "pix");
    let transfer_candidate = if is_pix {
        Some(TransferCandidateKind::OwnAccountPix)
    } else {
        None
    };

    let kind = if amount > Decimal::ZERO {
        MovementKind::Income
    } else if amount < Decimal::ZERO {
        MovementKind::Expense
    } else {
        MovementKind::Adjustment
    };

    let category = infer_category(&f, None);

    Classification {
        kind,
        description_normalized: normalized,
        category,
        installment_number: None,
        installment_total: None,
        counterparty,
        transfer_candidate,
    }
}

/// Classifica uma movimentação de cartão de crédito.
pub fn classify_card(
    raw: &str,
    amount: Decimal,
    external_category: Option<&str>,
    installment_override: Option<(i16, i16)>,
) -> Classification {
    let normalized = clean_description(raw);
    let f = fold(&normalized);
    let installment = installment_override.or_else(|| extract_installment(&normalized));

    // 1. Pagamento da fatura no cartão (sempre positivo)
    if is_card_bill_payment(&f) {
        return Classification {
            kind: MovementKind::CardPayment,
            description_normalized: normalized,
            category: Some("bill_payment".to_string()),
            installment_number: None,
            installment_total: None,
            counterparty: None,
            transfer_candidate: Some(TransferCandidateKind::CardPaymentReceived),
        };
    }

    // 2. IOF internacional / encargo
    if f.starts_with("iof ") || f == "iof" || f.contains("iof internacional") {
        return Classification {
            kind: MovementKind::Iof,
            description_normalized: normalized,
            category: Some("taxes_fees".to_string()),
            installment_number: installment.map(|(n, _)| n),
            installment_total: installment.map(|(_, t)| t),
            counterparty: None,
            transfer_candidate: None,
        };
    }

    // 3. Estorno / crédito no cartão (estritamente positivo; R$ 0,00 não é estorno)
    if amount > Decimal::ZERO || f.starts_with("credito de ") || f.starts_with("estorno") || f.starts_with("reembolso")
    {
        return Classification {
            kind: MovementKind::CardRefund,
            description_normalized: normalized,
            category: infer_category(&f, external_category),
            installment_number: installment.map(|(n, _)| n),
            installment_total: installment.map(|(_, t)| t),
            counterparty: None,
            transfer_candidate: None,
        };
    }

    Classification {
        kind: MovementKind::CardPurchase,
        description_normalized: normalized,
        category: infer_category(&f, external_category),
        installment_number: installment.map(|(n, _)| n),
        installment_total: installment.map(|(_, t)| t),
        counterparty: None,
        transfer_candidate: None,
    }
}

/// Reconhece descrições de pagamento de fatura no lado do cartão de crédito.
pub fn is_card_bill_payment(folded_desc: &str) -> bool {
    folded_desc.starts_with("pagamento recebido")
        || folded_desc.starts_with("pagamento da fatura")
        || folded_desc == "pagto debito automatico"
        || folded_desc == "pagamento on line"
        || folded_desc.starts_with("pagamento de fatura")
}

/// Mapeia categoria externa (ex.: CSV do Inter) ou palavras-chave da descrição para categorias internas.
pub fn infer_category(folded_desc: &str, external_category: Option<&str>) -> Option<String> {
    if let Some(ext) = external_category {
        let e = fold(ext);
        let mapped = match e.as_str() {
            "transporte" => Some("transport"),
            "restaurante" | "alimentacao" | "supermercado" | "mercado" => Some("food"),
            "servicos" | "servico" => Some("services"),
            "compras" | "vestuario" | "eletronicos" => Some("shopping"),
            "saude" | "farmacia" => Some("health"),
            "casa" | "moradia" => Some("housing"),
            "educacao" => Some("education"),
            "lazer" | "viagem" | "entretenimento" => Some("leisure"),
            _ => None,
        };
        if let Some(cat) = mapped {
            return Some(cat.to_string());
        }
    }

    if folded_desc.contains("evento b3")
        || folded_desc.contains("debito b3")
        || folded_desc.contains("okx")
        || folded_desc.contains("venda de ethereum")
    {
        return Some("investments".to_string());
    }
    if folded_desc.contains("uber")
        || folded_desc.contains("99app")
        || folded_desc.contains("99 ride")
        || folded_desc.contains("99negocia")
        || folded_desc.contains("bus servicos")
        || folded_desc.contains("gol linhas")
    {
        return Some("transport".to_string());
    }
    if folded_desc.contains("ifood") || folded_desc.contains("ifd*") || folded_desc.contains("restaurante") {
        return Some("food".to_string());
    }
    if folded_desc.contains("netflix")
        || folded_desc.contains("spotify")
        || folded_desc.contains("melimais")
        || folded_desc.contains("claude")
        || folded_desc.contains("openai")
        || folded_desc.contains("google")
        || folded_desc.contains("tencent cloud")
        || folded_desc.contains("stripe")
    {
        return Some("subscriptions".to_string());
    }
    if folded_desc.contains("mercadolivre") || folded_desc.contains("tiktok shop") || folded_desc.contains("amazon") {
        return Some("shopping".to_string());
    }
    if folded_desc.contains("iof") {
        return Some("taxes_fees".to_string());
    }
    None
}
