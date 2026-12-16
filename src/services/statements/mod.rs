//! Serviços de extratos bancários e faturas de cartão: prévia, confirmação idempotente,
//! conferência de saldo, pareamento de transferências internas e consultas/relatórios.

pub mod confirm;
pub mod preview;
pub mod query;
pub mod transfers;

use importers::normalize::fold;
use importers::statements::{MovementKind, ParsedAccountKind, ParsedStatement, TransferCandidateKind};
use laravel::db;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::models::{
    Account, AccountKind, BankMovement, BankMovementKind, Institution, InstitutionKind, Origin, Setting,
};

pub const OWNER_NAME_SETTING_KEY: &str = "statement_owner_name";

/// Sugestão de conta para exibição na prévia e criação automática na confirmação.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestedAccount {
    pub institution_name: String,
    pub account_name: String,
    pub account_kind: AccountKind,
    pub bank_code: Option<String>,
    pub account_number: Option<String>,
    pub currency: String,
    pub due_day: Option<i16>,
    pub credit_limit: Option<String>,
}

impl SuggestedAccount {
    pub fn from_parsed(parsed: &ParsedStatement) -> Self {
        let institution_name = parsed
            .institution_hint
            .clone()
            .unwrap_or_else(|| "Banco importado".to_string());
        let account_kind = match parsed.account_kind {
            ParsedAccountKind::Checking => AccountKind::Checking,
            ParsedAccountKind::CreditCard => AccountKind::CreditCard,
        };
        let suffix = match account_kind {
            AccountKind::CreditCard => "Cartão de crédito",
            _ => "Conta corrente",
        };
        let account_name = format!("{institution_name} — {suffix}");
        let due_day = parsed
            .statement_cycle
            .as_ref()
            .and_then(|c| c.due_date)
            .and_then(|d| d.format("%d").to_string().parse::<i16>().ok());
        let credit_limit = parsed
            .statement_cycle
            .as_ref()
            .and_then(|c| c.credit_limit)
            .map(|v| v.normalize().to_string());

        Self {
            institution_name,
            account_name,
            account_kind,
            bank_code: parsed.bank_code.clone(),
            account_number: parsed.account_number.clone(),
            currency: parsed.currency.clone(),
            due_day,
            credit_limit,
        }
    }

    /// Chave estável de agrupamento na prévia antes da conta existir no banco.
    pub fn scope_key(&self) -> String {
        format!(
            "{}:{:?}:{}:{}",
            fold(&self.institution_name),
            self.account_kind,
            self.bank_code.as_deref().map(normalize_bank_code).unwrap_or_default(),
            self.account_number.as_deref().unwrap_or("")
        )
    }
}

pub(crate) fn sha256_hex(input: &[u8]) -> String {
    hex::encode(Sha256::digest(input))
}

pub fn dedupe_key_for_account(account_id: i64, dedupe_seed: &str) -> String {
    sha256_hex(format!("{account_id}:{dedupe_seed}").as_bytes())
}

pub(crate) fn normalize_bank_code(code: &str) -> String {
    code.trim().trim_start_matches('0').to_string()
}

pub(crate) async fn lock_statement_imports(tx: &mut db::Transaction<'_>) -> laravel::Result<()> {
    db::query!(
        tx,
        "SELECT pg_advisory_xact_lock(hashtext('patrimonio.statement_import'))"
    )
    .statement()
    .await?;
    Ok(())
}

/// Busca lançamento existente pelo `dedupe_key` incluindo excluídos logicamente,
/// para não recriar movimentações que o usuário apagou à mão.
pub(crate) async fn find_movement_by_dedupe_key(dedupe_key: &str) -> laravel::Result<Option<BankMovement>> {
    BankMovement::query()
        .filter(BankMovement::dedupe_key.eq(dedupe_key))
        .order_by(BankMovement::deleted_at.desc())
        .first()
        .await
}

pub async fn get_owner_name() -> laravel::Result<Option<String>> {
    let setting = Setting::query()
        .filter(Setting::key.eq(OWNER_NAME_SETTING_KEY))
        .first()
        .await?;
    Ok(setting
        .and_then(|s| s.value.as_str().map(str::trim).map(str::to_string))
        .filter(|s| !s.is_empty()))
}

pub async fn save_owner_name(name: &str) -> laravel::Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let existing = Setting::query()
        .filter(Setting::key.eq(OWNER_NAME_SETTING_KEY))
        .first()
        .await?;
    let val = serde_json::json!(trimmed);
    match existing {
        Some(mut setting) => {
            update!(setting { value: val }).await?;
        }
        None => {
            create!(Setting {
                key: OWNER_NAME_SETTING_KEY,
                value: val,
            })
            .await?;
        }
    }
    Ok(())
}

/// Busca lançamento existente pelo `pluggy_transaction_id` na conta (incluindo excluídos logicamente).
pub(crate) async fn find_movement_by_pluggy_tx_id(
    account_id: i64,
    pluggy_tx_id: &str,
) -> laravel::Result<Option<BankMovement>> {
    BankMovement::query()
        .filter(BankMovement::account_id.eq(account_id) & BankMovement::pluggy_transaction_id.eq(pluggy_tx_id))
        .order_by(BankMovement::deleted_at.desc())
        .first()
        .await
}

/// Deriva o `cycle_month` (`YYYY-MM`, mês de vencimento da fatura) para um lançamento de cartão
/// sem `bill_id`/ciclo explícito, respeitando `closing_day` e `due_day` da conta quando conhecidos.
pub fn derive_card_cycle_month(posted_on: Date, closing_day: Option<i16>, due_day: Option<i16>) -> String {
    let mut year = posted_on.year();
    let mut month = posted_on.month();
    let day = i16::from(posted_on.day());

    let add_month = |y: &mut i16, m: &mut i8| {
        if *m >= 12 {
            *y += 1;
            *m = 1;
        } else {
            *m += 1;
        }
    };

    if let Some(close) = closing_day.filter(|&d| (1..=31).contains(&d)) {
        if day > close {
            add_month(&mut year, &mut month);
        }
        // Quando o vencimento cai no mês seguinte ao fechamento (ex.: fecha dia 25, vence dia 2)
        if let Some(due) = due_day.filter(|&d| (1..=31).contains(&d))
            && due < close
        {
            add_month(&mut year, &mut month);
        }
    } else if let Some(due) = due_day.filter(|&d| (1..=15).contains(&d))
        && day > due
    {
        add_month(&mut year, &mut month);
    }

    format!("{year:04}-{month:02}")
}

/// Verifica se uma conta existente é compatível com o tipo de extrato/fatura importado.
pub fn account_kind_compatible(account_kind: AccountKind, suggested_kind: AccountKind) -> bool {
    match suggested_kind {
        AccountKind::CreditCard => account_kind == AccountKind::CreditCard,
        _ => matches!(
            account_kind,
            AccountKind::Checking | AccountKind::Savings | AccountKind::Other
        ),
    }
}

/// Tenta localizar uma conta existente para o extrato/fatura (sem criar nada).
pub async fn find_matching_account(
    suggested: &SuggestedAccount,
    explicit_account_id: Option<i64>,
) -> laravel::Result<Option<Account>> {
    if let Some(id) = explicit_account_id {
        let acc = Account::query()
            .filter(Account::id.eq(id) & Account::deleted_at.is_null())
            .first()
            .await?;
        return match acc {
            Some(a) if account_kind_compatible(a.kind, suggested.account_kind) => Ok(Some(a)),
            Some(_) => Err(laravel::Error::msg(
                "A conta selecionada não é compatível com o tipo de arquivo (conta bancária × cartão de crédito).",
            )),
            None => Err(laravel::Error::msg("Conta selecionada não existe ou foi excluída.")),
        };
    }

    let accounts = Account::query()
        .filter(Account::deleted_at.is_null() & Account::kind.eq(suggested.account_kind))
        .get()
        .await?;

    let target_num = suggested.account_number.as_deref().filter(|s| !s.is_empty());

    // 1. Match exato por número de conta / identificador do cartão
    if let Some(num) = target_num
        && let Some(found) = accounts.iter().find(|a| a.account_number.as_deref() == Some(num))
    {
        return Ok(Some(found.clone()));
    }

    // Quando o arquivo informa um número de conta explícito, passos 2 e 3 só podem casar
    // candidatas que ainda NÃO possuem número cadastrado (evita jogar um extrato na conta errada do mesmo banco).
    let allow_candidate = |a: &&Account| target_num.is_none() || a.account_number.is_none();

    // 2. Match por código do banco + tipo da conta
    if let Some(code) = suggested.bank_code.as_deref().map(normalize_bank_code)
        && !code.is_empty()
        && let Some(found) = accounts.iter().filter(allow_candidate).find(|a| {
            a.bank_code
                .as_deref()
                .map(normalize_bank_code)
                .is_some_and(|c| c == code)
        })
    {
        return Ok(Some(found.clone()));
    }

    // 3. Match pelo nome da instituição + tipo da conta
    let target_inst = fold(&suggested.institution_name);
    let institutions = Institution::query()
        .filter(Institution::deleted_at.is_null())
        .get()
        .await?;
    let inst_ids: Vec<i64> = institutions
        .iter()
        .filter(|i| {
            let n = fold(&i.name);
            n == target_inst || n.contains(&target_inst) || target_inst.contains(&n)
        })
        .map(|i| i.id)
        .collect();

    if let Some(found) = accounts
        .iter()
        .filter(allow_candidate)
        .find(|a| inst_ids.contains(&a.institution_id))
    {
        return Ok(Some(found.clone()));
    }

    Ok(None)
}

/// Localiza ou cria a instituição e a conta correspondente (usado na confirmação).
pub async fn resolve_or_create_account(
    suggested: &SuggestedAccount,
    explicit_account_id: Option<i64>,
) -> laravel::Result<Account> {
    if let Some(mut existing) = find_matching_account(suggested, explicit_account_id).await? {
        // Completa metadados faltantes sem sobrescrever nada já preenchido.
        let mut changed = false;
        let bank_code = if existing.bank_code.is_none() && suggested.bank_code.is_some() {
            changed = true;
            suggested.bank_code.clone()
        } else {
            existing.bank_code.clone()
        };
        let account_number = if existing.account_number.is_none() && suggested.account_number.is_some() {
            changed = true;
            suggested.account_number.clone()
        } else {
            existing.account_number.clone()
        };
        let due_day = if existing.due_day.is_none() && suggested.due_day.is_some() {
            changed = true;
            suggested.due_day
        } else {
            existing.due_day
        };
        let credit_limit = if existing.credit_limit.is_none()
            && let Some(lim) = &suggested.credit_limit
            && let Ok(parsed) = lim.parse::<Decimal>()
        {
            changed = true;
            Some(parsed)
        } else {
            existing.credit_limit.clone()
        };

        if changed {
            update!(existing {
                bank_code,
                account_number,
                due_day,
                credit_limit,
            })
            .await?;
        }
        return Ok(existing);
    }

    let target_inst = fold(&suggested.institution_name);
    let institutions = Institution::query()
        .filter(Institution::deleted_at.is_null())
        .get()
        .await?;

    let institution = match institutions.into_iter().find(|i| {
        let n = fold(&i.name);
        n == target_inst || n.contains(&target_inst) || target_inst.contains(&n)
    }) {
        Some(inst) => inst,
        None => {
            create!(Institution {
                name: &suggested.institution_name,
                kind: InstitutionKind::Bank,
                country: "BR",
                origin: Origin::ImportStatement,
            })
            .await?
        }
    };

    let credit_limit = suggested
        .credit_limit
        .as_deref()
        .and_then(|s| s.parse::<Decimal>().ok());

    create!(Account {
        institution_id: institution.id,
        name: &suggested.account_name,
        currency: &suggested.currency,
        kind: suggested.account_kind,
        bank_code: suggested.bank_code.clone(),
        account_number: suggested.account_number.clone(),
        due_day: suggested.due_day,
        credit_limit,
        origin: Origin::ImportStatement,
    })
    .await
}

pub(crate) fn map_movement_kind(kind: MovementKind) -> BankMovementKind {
    match kind {
        MovementKind::Income => BankMovementKind::Income,
        MovementKind::Expense => BankMovementKind::Expense,
        MovementKind::TransferIn => BankMovementKind::TransferIn,
        MovementKind::TransferOut => BankMovementKind::TransferOut,
        MovementKind::CardPurchase => BankMovementKind::CardPurchase,
        MovementKind::CardPayment => BankMovementKind::CardPayment,
        MovementKind::CardRefund => BankMovementKind::CardRefund,
        MovementKind::Iof => BankMovementKind::Iof,
        MovementKind::Fee => BankMovementKind::Fee,
        MovementKind::Interest => BankMovementKind::Interest,
        MovementKind::Adjustment => BankMovementKind::Adjustment,
    }
}

pub(crate) fn is_definitely_internal(
    candidate: Option<TransferCandidateKind>,
    counterparty: Option<&str>,
    owner_name: Option<&str>,
) -> bool {
    match candidate {
        Some(
            TransferCandidateKind::BillPayment
            | TransferCandidateKind::CardPaymentReceived
            | TransferCandidateKind::ReserveBox,
        ) => true,
        Some(TransferCandidateKind::OwnAccountPix) => match (counterparty, owner_name) {
            (Some(cp), Some(owner)) => names_match(cp, owner),
            _ => false,
        },
        None => false,
    }
}

/// Compara dois nomes de pessoa exigindo igualdade normalizada ou mesmo núcleo de CPF mascarado
/// (`•••.NNN.NNN-••` / `NNN.NNN.NNN-NN`), ou truncamento bancário de sufixo longo (>= 20 chars em fronteira de palavra).
pub(crate) fn names_match(a: &str, b: &str) -> bool {
    let fa = fold(a);
    let fb = fold(b);
    if fa.is_empty() || fb.is_empty() {
        return false;
    }
    if fa == fb {
        return true;
    }
    if let (Some(cpf_a), Some(cpf_b)) = (extract_cpf_core(a), extract_cpf_core(b)) {
        return cpf_a == cpf_b;
    }
    // Alguns bancos truncam nomes completos longos no final (ex.: 24 caracteres).
    let (short, long) = if fa.len() <= fb.len() { (&fa, &fb) } else { (&fb, &fa) };
    short.len() >= 20
        && short.split_whitespace().count() >= 3
        && long.starts_with(short.as_str())
        && long[short.len()..].starts_with(' ')
}

/// Extrai os 6 dígitos centrais de um CPF completo ou mascarado (`123.456.789-00` ou `•••.456.789-••`).
fn extract_cpf_core(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len() {
        // Procura padrão `.DDD.DDD-`
        if chars.get(i) == Some(&'.')
            && i + 8 < chars.len()
            && chars[i + 1..i + 4].iter().all(|c| c.is_ascii_digit())
            && chars[i + 4] == '.'
            && chars[i + 5..i + 8].iter().all(|c| c.is_ascii_digit())
            && chars[i + 8] == '-'
        {
            let core: String = chars[i + 1..i + 4].iter().chain(chars[i + 5..i + 8].iter()).collect();
            return Some(core);
        }
    }
    None
}

pub(crate) fn to_framework_decimal(v: rust_decimal::Decimal) -> Decimal {
    v.normalize()
        .to_string()
        .parse()
        .expect("rust_decimal válido converte para Decimal")
}

pub(crate) fn to_rust_decimal(v: &Decimal) -> rust_decimal::Decimal {
    v.to_string()
        .parse::<rust_decimal::Decimal>()
        .expect("Decimal do banco cabe em rust_decimal")
        .normalize()
}

pub(crate) fn to_framework_date(d: impl std::fmt::Display) -> laravel::Result<Date> {
    Ok(d.to_string().parse::<Date>()?)
}
