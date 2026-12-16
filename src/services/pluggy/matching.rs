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
/// Suporta reconexão do item Pluggy (quando o `pluggy_account_id` muda mas o número/instituição batem).
pub fn match_local_account<'a>(
    pluggy_account: &PluggyAccount,
    institution_hint: Option<&str>,
    local_accounts: &'a [Account],
    institutions: &HashMap<i64, Institution>,
) -> Option<&'a Account> {
    // Ignora subcontas sintéticas de reserva/cofrinho (`rsv:...`)
    let regular_accounts: Vec<&Account> = local_accounts
        .iter()
        .filter(|a| !a.pluggy_account_id.as_deref().is_some_and(|id| id.starts_with("rsv:")))
        .collect();

    // 1. Vínculo explícito já salvo em `pluggy_account_id`
    if let Some(found) = regular_accounts
        .iter()
        .find(|a| a.pluggy_account_id.as_deref() == Some(pluggy_account.id.as_str()))
    {
        return Some(*found);
    }

    let expected_kind = pluggy_account_kind(pluggy_account);
    let same_kind: Vec<&Account> = regular_accounts
        .into_iter()
        .filter(|a| a.kind == expected_kind)
        .collect();

    let canonical_inst = canonical_institution_key(institution_hint.unwrap_or(&pluggy_account.name));
    let same_institution = |a: &&Account| -> bool {
        if canonical_inst.is_empty() {
            return true;
        }
        let inst_name = institutions
            .get(&a.institution_id)
            .map(|i| canonical_institution_key(&i.name))
            .unwrap_or_default();
        let acc_name = canonical_institution_key(&a.name);
        inst_name == canonical_inst || acc_name.contains(&canonical_inst)
    };

    // 2. Número da conta ou últimos 4 dígitos (cartão) — funciona inclusive em reconexões com novo `pluggy_account_id`
    let pluggy_num = pluggy_account
        .number
        .as_deref()
        .map(normalize_account_number)
        .filter(|s| s.len() >= 4);

    if let Some(ref target) = pluggy_num {
        let tail4 = &target[target.len() - 4..];
        let mut num_matches: Vec<&Account> = same_kind
            .iter()
            .copied()
            .filter(|a| {
                a.account_number.as_deref().is_some_and(|local| {
                    let ln = normalize_account_number(local);
                    !ln.is_empty()
                        && (ln == *target || (expected_kind == AccountKind::CreditCard && ln.ends_with(tail4)))
                })
            })
            .collect();
        if let Some(found) = num_matches.iter().find(|a| same_institution(a)) {
            return Some(*found);
        }
        if num_matches.len() == 1 {
            return Some(num_matches.remove(0));
        }
    }

    // 3. Instituição + tipo da conta (ex.: Nubank / Inter / Mercado Pago), sem colidir com número distinto
    //    (cartões OFX do Nubank usam UUID interno em `account_number`, não os 4 dígitos do cartão,
    //    então só consideramos conflito quando ambos os lados são números puramente numéricos distintos).
    if !canonical_inst.is_empty() {
        let candidates: Vec<&Account> = same_kind
            .into_iter()
            .filter(|a| {
                same_institution(a)
                    && match (&pluggy_num, a.account_number.as_deref().map(normalize_account_number)) {
                        (Some(pn), Some(ln))
                            if !ln.is_empty()
                                && pn.bytes().all(|b| b.is_ascii_digit())
                                && ln.bytes().all(|b| b.is_ascii_digit()) =>
                        {
                            ln == *pn || (expected_kind == AccountKind::CreditCard && ln.ends_with(&pn[pn.len() - 4..]))
                        }
                        _ => true,
                    }
            })
            .collect();
        // Prefere conta ainda sem vínculo Pluggy; se não houver (reconexão), religa conta única da instituição.
        if let Some(found) = candidates.iter().find(|a| a.pluggy_account_id.is_none()) {
            return Some(*found);
        }
        if candidates.len() == 1 {
            return Some(candidates[0]);
        }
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

/// Bancos conhecidos pelo código COMPE (primeiro trecho do `bankData.transferNumber`).
const COMPE_BANKS: &[(&str, &str)] = &[
    ("001", "Banco do Brasil"),
    ("033", "Santander"),
    ("077", "Inter"),
    ("104", "Caixa"),
    ("208", "BTG Pactual"),
    ("237", "Bradesco"),
    ("260", "Nubank"),
    ("290", "PagBank"),
    ("323", "Mercado Pago"),
    ("336", "C6 Bank"),
    ("341", "Itaú"),
    ("380", "PicPay"),
];

/// Conector agregador ("Meu Pluggy"): o nome dele não diz qual é o banco.
pub fn is_aggregator_name(name: &str) -> bool {
    let compact: String = fold(name).chars().filter(char::is_ascii_alphanumeric).collect();
    compact.is_empty() || compact == "pluggy" || compact.contains("meupluggy")
}

/// Nome de exibição do banco a partir de qualquer nome que o identifique ("BANCO INTER" → "Inter").
pub fn institution_display_name(name: &str) -> Option<&'static str> {
    let key = canonical_institution_key(name);
    COMPE_BANKS
        .iter()
        .map(|(_, display)| *display)
        .find(|display| canonical_institution_key(display) == key)
}

/// Descobre o banco real de um item Pluggy pelas contas: primeiro o código COMPE de uma conta
/// bancária, depois o nome comercial ou o nome de alguma conta. Cartões não trazem `bankData`,
/// por isso o banco vale para o item inteiro.
pub fn detect_institution(accounts: &[&PluggyAccount]) -> Option<String> {
    let by_compe = accounts.iter().find_map(|account| {
        let transfer = account.bank_data.as_ref()?.transfer_number.as_deref()?;
        let code = transfer.split(['/', '-', ' ']).next()?.trim();
        let code = format!("{:0>3}", code.trim_start_matches('0'));
        COMPE_BANKS
            .iter()
            .find(|(compe, _)| *compe == code)
            .map(|(_, name)| (*name).to_string())
    });
    by_compe.or_else(|| {
        accounts
            .iter()
            .flat_map(|account| [account.marketing_name.as_deref(), Some(account.name.as_str())])
            .flatten()
            .find_map(institution_display_name)
            .map(str::to_string)
    })
}

/// Nome legível de uma conta nova criada pela Pluggy ("Conta Inter", "Cartão Nubank").
pub fn account_display_name(kind: AccountKind, institution: &str) -> String {
    let prefix = match kind {
        AccountKind::CreditCard => "Cartão",
        AccountKind::Savings => "Poupança",
        _ => "Conta",
    };
    format!("{prefix} {institution}")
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

/// Tolerância de arredondamento de 1 centavo para IOF internacional e parcelas NuPay.
pub const CENT_ROUNDING_TOLERANCE: rust_decimal::Decimal = rust_decimal::Decimal::from_parts(1, 0, 0, false, 2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchReason {
    ExternalId,
    InstallmentCycle,
    InstallmentPurchase,
    FuzzyDateAmountDescription,
    IofRounding,
    UniqueExactDateAmount,
}

fn movement_decimal(m: &BankMovement) -> rust_decimal::Decimal {
    m.amount
        .to_string()
        .parse::<rust_decimal::Decimal>()
        .unwrap_or_default()
        .round_dp(2)
        .normalize()
}

/// Encontra o melhor lançamento existente ainda não casado para um candidato (Pluggy → Arquivo ou Arquivo → Pluggy).
pub fn find_cross_source_match<'a>(
    candidate: &PluggyCandidate<'_>,
    file_movements: &'a [BankMovement],
    statement_cycles: &HashMap<i64, String>,
    used_ids: &HashSet<i64>,
) -> Option<(&'a BankMovement, MatchReason)> {
    let cand_amt = candidate.amount.round_dp(2).normalize();

    // 1. Preferência absoluta: `pluggy_transaction_id`, `external_id` ou `provider_id` igual (mesmo valor e janela de data)
    for m in file_movements {
        if used_ids.contains(&m.id) {
            continue;
        }
        if movement_decimal(m) != cand_amt {
            continue;
        }
        let pluggy_id_matches =
            !candidate.external_id.is_empty() && m.pluggy_transaction_id.as_deref() == Some(candidate.external_id);
        let ext_matches = !candidate.external_id.is_empty()
            && m.external_id
                .as_deref()
                .is_some_and(|ext| ext == candidate.external_id || candidate.provider_id.is_some_and(|pid| pid == ext));
        if (pluggy_id_matches || ext_matches)
            && days_diff(m.posted_on, candidate.posted_on) <= CROSS_SOURCE_DATE_TOLERANCE_DAYS
        {
            return Some((m, MatchReason::ExternalId));
        }
    }

    // 2. Parcela idêntica (n/m) no mesmo ciclo de fatura (tolera data original da compra vs fechamento
    //    e até R$ 0,01 de arredondamento em parcelas NuPay quando a descrição também bate).
    if let (Some(n), Some(t)) = (candidate.installment_number, candidate.installment_total) {
        if let Some(target_cycle) = candidate.cycle_month {
            let mut best_inst: Option<((i64, i64), &BankMovement)> = None;
            for m in file_movements {
                if used_ids.contains(&m.id) {
                    continue;
                }
                if m.installment_number != Some(n) || m.installment_total != Some(t) {
                    continue;
                }
                let same_cycle = m
                    .statement_id
                    .and_then(|sid| statement_cycles.get(&sid))
                    .is_some_and(|c| c == target_cycle);
                if !same_cycle {
                    continue;
                }
                let amt_diff = (movement_decimal(m) - cand_amt).abs();
                let sim = best_description_similarity(candidate, m);
                let ok =
                    amt_diff.is_zero() || (amt_diff <= CENT_ROUNDING_TOLERANCE && sim >= MIN_DESCRIPTION_SIMILARITY);
                if ok {
                    let exact_pen = if amt_diff.is_zero() { 0 } else { 1 };
                    let rank = (exact_pen, -(sim * 1000.0) as i64);
                    if best_inst.is_none_or(|(r, _)| rank < r) {
                        best_inst = Some((rank, m));
                    }
                }
            }
            if let Some((_, m)) = best_inst {
                return Some((m, MatchReason::InstallmentCycle));
            }
        }

        // 2b. Parcela (n/m) quando o Pluggy ainda não vinculou `billId` (ex.: fatura aberta/pendente)
        //     ou o ciclo diverge por virada de mês: casa por compra + n/m + valor (±R$ 0,01) dentro de 31 dias.
        let mut best_open_inst: Option<((i64, i64, i64), &BankMovement)> = None;
        for m in file_movements {
            if used_ids.contains(&m.id) {
                continue;
            }
            if m.installment_number != Some(n) || m.installment_total != Some(t) {
                continue;
            }
            let diff = days_diff(m.posted_on, candidate.posted_on);
            if diff > 31 {
                continue;
            }
            let amt_diff = (movement_decimal(m) - cand_amt).abs();
            let sim = best_description_similarity(candidate, m);
            if amt_diff <= CENT_ROUNDING_TOLERANCE && sim >= MIN_DESCRIPTION_SIMILARITY {
                let exact_pen = if amt_diff.is_zero() { 0 } else { 1 };
                let rank = (exact_pen, diff, -(sim * 1000.0) as i64);
                if best_open_inst.is_none_or(|(r, _)| rank < r) {
                    best_open_inst = Some((rank, m));
                }
            }
        }
        if let Some((_, m)) = best_open_inst {
            return Some((m, MatchReason::InstallmentPurchase));
        }
    }

    // 3. Casamento cruzado por valor exato + data (±2 dias) + descrição normalizada / contraparte / tipo especial
    let mut best: Option<((i64, i64), &BankMovement)> = None;
    for m in file_movements {
        if used_ids.contains(&m.id) {
            continue;
        }
        if movement_decimal(m) != cand_amt {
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

    if let Some((_, m)) = best {
        return Some((m, MatchReason::FuzzyDateAmountDescription));
    }

    // 3b. IOF internacional com arredondamento de até R$ 0,01 (comum entre OFX e Pluggy Nubank)
    if candidate.kind == BankMovementKind::Iof {
        let mut best_iof: Option<((i64, rust_decimal::Decimal), &BankMovement)> = None;
        for m in file_movements {
            if used_ids.contains(&m.id) || m.kind != BankMovementKind::Iof {
                continue;
            }
            let diff = days_diff(m.posted_on, candidate.posted_on);
            if diff > CROSS_SOURCE_DATE_TOLERANCE_DAYS {
                continue;
            }
            let amt_diff = (movement_decimal(m) - cand_amt).abs();
            if amt_diff <= CENT_ROUNDING_TOLERANCE {
                let rank = (diff, amt_diff);
                if best_iof.is_none_or(|(r, _)| rank < r) {
                    best_iof = Some((rank, m));
                }
            }
        }
        if let Some((_, m)) = best_iof {
            return Some((m, MatchReason::IofRounding));
        }
    }

    None
}

/// Passada complementar (após os casamentos fortes): casa pares **únicos** com data exata (0 dias)
/// e valor exato mesmo quando a descrição difere (ex.: razão social vs. nome fantasia, ou
/// `"Pagamento efetuado - Pagamento Fatura"` vs. `"Debito Automatico Fatura Cartao"`).
pub fn find_unique_date_amount_match<'a>(
    candidate: &PluggyCandidate<'_>,
    unmatched_pluggy_same_key: usize,
    file_movements: &'a [BankMovement],
    used_ids: &HashSet<i64>,
) -> Option<(&'a BankMovement, MatchReason)> {
    if unmatched_pluggy_same_key != 1 {
        return None;
    }
    let cand_amt = candidate.amount.round_dp(2).normalize();
    let mut matches = file_movements
        .iter()
        .filter(|m| !used_ids.contains(&m.id) && m.posted_on == candidate.posted_on && movement_decimal(m) == cand_amt);

    let first = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some((first, MatchReason::UniqueExactDateAmount))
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

/// Detecta crédito espelho do lado do cofrinho vazado pela API Open Finance na lista da conta
/// corrente (ex.: Mercado Pago emite `+300 "Dinheiro reservado"` `OUTROS` milissegundos depois
/// do débito `-300 "Dinheiro reservado <nome>"` `TRANSFERENCIA_SALDO_RESERVADO`).
pub fn is_reserve_mirror_credit(
    tx: &providers::pluggy::Transaction,
    all_txs: &[providers::pluggy::Transaction],
    has_reserved_balance: bool,
) -> bool {
    if !has_reserved_balance || !tx.amount.is_sign_positive() {
        return false;
    }
    if fold(&tx.description) != "dinheiro reservado" {
        return false;
    }
    if tx.operation_type.as_deref() == Some("TRANSFERENCIA_SALDO_RESERVADO") {
        return false;
    }
    let mirror_amt = -tx.amount.normalize();
    all_txs.iter().any(|other| {
        other.id != tx.id
            && other.operation_type.as_deref() == Some("TRANSFERENCIA_SALDO_RESERVADO")
            && other.amount.normalize() == mirror_amt
            && tx.date.duration_since(other.date).as_secs().abs() <= 10
    })
}

/// Retorna o conjunto de timestamps exatos em que uma conta com cofrinhos/reservas emitiu
/// múltiplos lançamentos `"Rendimentos"` simultâneos (1 rendimento da conta corrente + N
/// rendimentos internos dos cofrinhos já embutidos em `bankData.reservedBalances`).
pub fn multi_yield_timestamps(
    all_txs: &[providers::pluggy::Transaction],
    has_reserved_balance: bool,
) -> HashSet<laravel::time::Timestamp> {
    if !has_reserved_balance {
        return HashSet::new();
    }
    let mut counts: HashMap<laravel::time::Timestamp, usize> = HashMap::new();
    for tx in all_txs {
        if is_yield_tx(tx) {
            *counts.entry(tx.date).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .filter_map(|(ts, cnt)| (cnt > 1).then_some(ts))
        .collect()
}

pub fn is_yield_tx(tx: &providers::pluggy::Transaction) -> bool {
    tx.amount.is_sign_positive() && fold(&tx.description).starts_with("rendimentos")
}

/// Encontra uma movimentação `PENDING` pré-existente do Pluggy que corresponde a uma transação
/// agora `POSTED` (inclusive quando o banco troca o `id` na liquidação), evitando duplicação.
pub fn find_pending_upgrade_match<'a>(
    candidate: &PluggyCandidate<'_>,
    pending_movements: &'a [BankMovement],
    used_pending_ids: &HashSet<i64>,
) -> Option<&'a BankMovement> {
    let cand_amt = candidate.amount.round_dp(2).normalize();
    let mut best: Option<((i64, i64, i64), &BankMovement)> = None;
    for m in pending_movements {
        if used_pending_ids.contains(&m.id) {
            continue;
        }
        let amt_diff = (movement_decimal(m) - cand_amt).abs();
        let diff = days_diff(m.posted_on, candidate.posted_on);
        let same_inst = candidate.installment_number.is_some()
            && m.installment_number == candidate.installment_number
            && m.installment_total == candidate.installment_total;

        let max_days = if same_inst { 31 } else { RECONCILE_DATE_DRIFT_DAYS };
        if diff > max_days {
            continue;
        }

        let sim = best_description_similarity(candidate, m);
        let amt_ok = amt_diff.is_zero()
            || (amt_diff <= CENT_ROUNDING_TOLERANCE && (same_inst || candidate.kind == BankMovementKind::Iof));
        let text_ok = sim >= MIN_DESCRIPTION_SIMILARITY
            || same_inst
            || (candidate.kind == BankMovementKind::Iof && m.kind == BankMovementKind::Iof)
            || (candidate.kind == BankMovementKind::CardPayment && m.kind == BankMovementKind::CardPayment);

        if amt_ok && text_ok {
            let exact_pen = if amt_diff.is_zero() { 0 } else { 1 };
            let rank = (exact_pen, diff, -(sim * 1000.0) as i64);
            if best.is_none_or(|(r, _)| rank < r) {
                best = Some((rank, m));
            }
        }
    }
    best.map(|(_, m)| m)
}
