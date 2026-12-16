//! Regras compartilhadas de pareamento entre Pluggy e movimentações vindas de arquivo
//! (usadas tanto na sincronização idempotente quanto no comando `statements:reconcile-pluggy`).

use std::collections::{HashMap, HashSet};

use importers::normalize::fold;
use laravel::time::civil::Date;
use providers::pluggy::{Account as PluggyAccount, AccountSubtype, AccountType};

use crate::models::{Account, AccountKind, BankMovement, BankMovementKind, Institution};
use crate::services::statements::names_match;

/// Tolerância de data (em dias) para considerar uma movimentação Pluggy igual a uma de arquivo.
/// Cobre diferenças de fuso horário, compensação bancária e fechamento de fim de semana.
pub const CROSS_SOURCE_DATE_TOLERANCE_DAYS: i64 = 2;

/// Similaridade mínima de tokens na descrição normalizada para casamento cruzado arquivo × Pluggy.
pub const MIN_DESCRIPTION_SIMILARITY: f64 = 0.40;

/// Tolerância estendida na conferência (`reconcile-pluggy`) para reportar divergência de data.
pub const RECONCILE_DATE_DRIFT_DAYS: i64 = 5;

const STOPWORDS: &[&str] = &[
    "pix",
    "enviado",
    "recebido",
    "enviada",
    "recebida",
    "transferencia",
    "pelo",
    "para",
    "compra",
    "debito",
    "credito",
    "pagamento",
    "fatura",
    "cartao",
    "parcela",
    "com",
    "via",
    "bra",
    "sao",
    "paulo",
    "ltda",
    "internacional",
    "dinheiro",
    "reservado",
    "aplicacao",
    "resgate",
    "estorno",
    "reembolso",
];

pub fn pluggy_account_kind(account: &PluggyAccount) -> AccountKind {
    match account.subtype {
        AccountSubtype::CreditCard => AccountKind::CreditCard,
        AccountSubtype::SavingsAccount => AccountKind::Savings,
        AccountSubtype::CheckingAccount => AccountKind::Checking,
    }
}

/// Normaliza número de conta/cartão removendo espaços, traços e asteriscos para comparação.
pub fn normalize_account_number(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .trim_start_matches('0')
        .to_ascii_lowercase()
}

/// Tenta casar uma conta Pluggy com uma conta local existente.
pub fn match_local_account<'a>(
    pluggy_account: &PluggyAccount,
    institution_hint: Option<&str>,
    local_accounts: &'a [Account],
    institutions: &HashMap<i64, Institution>,
) -> Option<&'a Account> {
    // 1. Vínculo explícito já salvo em `pluggy_account_id`
    if let Some(found) = local_accounts
        .iter()
        .find(|a| a.pluggy_account_id.as_deref() == Some(pluggy_account.id.as_str()))
    {
        return Some(found);
    }

    let expected_kind = pluggy_account_kind(pluggy_account);
    let same_kind: Vec<&Account> = local_accounts
        .iter()
        .filter(|a| {
            a.kind == expected_kind
                && (a.pluggy_account_id.is_none() || a.pluggy_account_id.as_deref() == Some(pluggy_account.id.as_str()))
        })
        .collect();

    // 2. Número da conta ou últimos 4 dígitos (cartão)
    if let Some(num) = pluggy_account.number.as_deref().filter(|s| !s.trim().is_empty()) {
        let target = normalize_account_number(num);
        if target.len() >= 4 {
            let tail4 = &target[target.len() - 4..];
            if let Some(found) = same_kind.iter().find(|a| {
                a.account_number.as_deref().is_some_and(|local| {
                    let ln = normalize_account_number(local);
                    !ln.is_empty()
                        && (ln == target || (expected_kind == AccountKind::CreditCard && ln.ends_with(tail4)))
                })
            }) {
                return Some(*found);
            }
        }
    }

    // 3. Instituição + tipo da conta (ex.: Nubank / Inter / Mercado Pago)
    let canonical_inst = canonical_institution_key(institution_hint.unwrap_or(&pluggy_account.name));
    if !canonical_inst.is_empty()
        && let Some(found) = same_kind.iter().find(|a| {
            let inst_name = institutions
                .get(&a.institution_id)
                .map(|i| canonical_institution_key(&i.name))
                .unwrap_or_default();
            let acc_name = canonical_institution_key(&a.name);
            inst_name == canonical_inst || acc_name.contains(&canonical_inst)
        })
    {
        return Some(*found);
    }

    None
}

/// Normaliza aliases comuns de bancos brasileiros para casar nomes de conectores Open Finance
/// (ex.: "Nu Pagamentos S.A." / "Nubank", "Banco Inter S.A." / "Inter", "Mercado Pago").
pub fn canonical_institution_key(name: &str) -> String {
    let f = fold(name);
    if f.contains("nubank") || f.contains("nu pagamentos") {
        return "nubank".into();
    }
    if f.contains("intermedium") || f.contains("banco inter") || f == "inter" || f.starts_with("inter ") {
        return "inter".into();
    }
    if f.contains("mercado pago") || f.contains("mercadopago") {
        return "mercado pago".into();
    }
    f
}

/// Extrai tokens significativos (>= 3 chars, sem stopwords bancárias) para comparação textual.
pub fn significant_tokens(text: &str) -> HashSet<String> {
    fold(text)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|tok| tok.len() >= 3 && !STOPWORDS.contains(tok))
        .map(str::to_string)
        .collect()
}

/// Similaridade entre duas descrições (0.0 a 1.0): combina substring direta e sobreposição de tokens.
pub fn description_similarity(a: &str, b: &str) -> f64 {
    let fa = fold(a);
    let fb = fold(b);
    if fa.is_empty() || fb.is_empty() {
        return 0.0;
    }
    if fa == fb {
        return 1.0;
    }
    if fa.len() >= 5 && fb.len() >= 5 && (fa.contains(&fb) || fb.contains(&fa)) {
        return 0.85;
    }

    let ta = significant_tokens(&fa);
    let tb = significant_tokens(&fb);
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let inter = ta.intersection(&tb).count() as f64;
    let min_len = ta.len().min(tb.len()) as f64;
    let union = ta.union(&tb).count() as f64;
    // Usa o máximo entre Jaccard e coeficiente de cobertura (útil quando um lado traz texto extra como cidade/CPF).
    let jaccard = inter / union;
    let overlap = inter / min_len;
    jaccard.max(overlap * 0.85)
}

pub fn days_diff(a: Date, b: Date) -> i64 {
    a.until(b).map(|s| i64::from(s.get_days()).abs()).unwrap_or(i64::MAX)
}

/// Candidato normalizado do Pluggy usado no casamento com movimentações existentes de arquivo.
pub struct PluggyCandidate<'a> {
    pub external_id: &'a str,
    pub provider_id: Option<&'a str>,
    pub posted_on: Date,
    pub amount: rust_decimal::Decimal,
    pub kind: BankMovementKind,
    pub description_original: &'a str,
    pub description_normalized: &'a str,
    pub counterparty: Option<&'a str>,
    pub installment_number: Option<i16>,
    pub installment_total: Option<i16>,
    pub cycle_month: Option<&'a str>,
    pub is_internal_transfer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchReason {
    ExternalId,
    InstallmentCycle,
    FuzzyDateAmountDescription,
}

/// Encontra o melhor lançamento de arquivo ainda não casado para um lançamento Pluggy.
pub fn find_cross_source_match<'a>(
    candidate: &PluggyCandidate<'_>,
    file_movements: &'a [BankMovement],
    statement_cycles: &HashMap<i64, String>,
    used_ids: &HashSet<i64>,
) -> Option<(&'a BankMovement, MatchReason)> {
    // 1. Preferência absoluta: `external_id` ou `provider_id` igual (mesmo valor e janela de data)
    for m in file_movements {
        if used_ids.contains(&m.id) {
            continue;
        }
        let m_amt = m
            .amount
            .to_string()
            .parse::<rust_decimal::Decimal>()
            .unwrap_or_default()
            .normalize();
        if m_amt != candidate.amount.normalize() {
            continue;
        }
        let ext_matches = m
            .external_id
            .as_deref()
            .is_some_and(|ext| ext == candidate.external_id || candidate.provider_id.is_some_and(|pid| pid == ext));
        if ext_matches && days_diff(m.posted_on, candidate.posted_on) <= CROSS_SOURCE_DATE_TOLERANCE_DAYS {
            return Some((m, MatchReason::ExternalId));
        }
    }

    // 2. Parcela idêntica no mesmo ciclo de fatura + mesmo valor (tolera data original da compra vs fechamento)
    if let (Some(n), Some(t), Some(target_cycle)) = (
        candidate.installment_number,
        candidate.installment_total,
        candidate.cycle_month,
    ) {
        let mut best_inst: Option<(i64, &BankMovement)> = None;
        for m in file_movements {
            if used_ids.contains(&m.id) {
                continue;
            }
            let m_amt = m
                .amount
                .to_string()
                .parse::<rust_decimal::Decimal>()
                .unwrap_or_default()
                .normalize();
            if m_amt != candidate.amount.normalize() {
                continue;
            }
            if m.installment_number == Some(n)
                && m.installment_total == Some(t)
                && m.statement_id
                    .and_then(|sid| statement_cycles.get(&sid))
                    .is_some_and(|c| c == target_cycle)
            {
                let sim = (best_description_similarity(candidate, m) * 1000.0) as i64;
                if best_inst.is_none_or(|(s, _)| sim > s) {
                    best_inst = Some((sim, m));
                }
            }
        }
        if let Some((_, m)) = best_inst {
            return Some((m, MatchReason::InstallmentCycle));
        }
    }

    // 3. Casamento cruzado por valor exato + data (±2 dias) + descrição normalizada / contraparte / tipo especial
    let mut best: Option<((i64, i64), &BankMovement)> = None;
    for m in file_movements {
        if used_ids.contains(&m.id) {
            continue;
        }
        let m_amt = m
            .amount
            .to_string()
            .parse::<rust_decimal::Decimal>()
            .unwrap_or_default()
            .normalize();
        if m_amt != candidate.amount.normalize() {
            continue;
        }
        let diff = days_diff(m.posted_on, candidate.posted_on);
        if diff > CROSS_SOURCE_DATE_TOLERANCE_DAYS {
            continue;
        }

        let sim = best_description_similarity(candidate, m);
        let counterparty_ok = match (candidate.counterparty, m.counterparty.as_deref()) {
            (Some(a), Some(b)) => names_match(a, b),
            _ => false,
        };
        let special_kind_ok = matches!(
            (candidate.kind, m.kind),
            (BankMovementKind::CardPayment, BankMovementKind::CardPayment)
                | (BankMovementKind::Iof, BankMovementKind::Iof)
                | (BankMovementKind::Interest, BankMovementKind::Interest)
        ) || (candidate.is_internal_transfer && m.is_internal_transfer && diff <= 1);

        if sim >= MIN_DESCRIPTION_SIMILARITY || counterparty_ok || special_kind_ok {
            let score_sim = if counterparty_ok {
                (sim.max(0.90) * 1000.0) as i64
            } else {
                (sim * 1000.0) as i64
            };
            // Menor diferença de dias vence; em empate, maior similaridade.
            let rank = (diff, -score_sim);
            if best.is_none_or(|(r, _)| rank < r) {
                best = Some((rank, m));
            }
        }
    }

    best.map(|(_, m)| (m, MatchReason::FuzzyDateAmountDescription))
}

pub fn best_description_similarity(candidate: &PluggyCandidate<'_>, m: &BankMovement) -> f64 {
    let s1 = description_similarity(candidate.description_normalized, &m.description_normalized);
    let s2 = description_similarity(candidate.description_original, &m.description_original);
    let s3 = description_similarity(candidate.description_normalized, &m.description_original);
    s1.max(s2).max(s3)
}

/// Converte o saldo reportado pela Pluggy para a convenção interna de sinais
/// (`BANK` mantém sinal; `CREDIT` inverte porque Pluggy reporta fatura/dívida positiva).
pub fn signed_pluggy_balance(account: &PluggyAccount) -> rust_decimal::Decimal {
    match account.kind {
        AccountType::Bank => account.balance.normalize(),
        AccountType::Credit => (-account.balance).normalize(),
    }
}
