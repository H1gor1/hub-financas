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

/// Tenta localizar uma conta existente para o extrato/fatura (sem criar nada).
pub async fn find_matching_account(
    suggested: &SuggestedAccount,
    explicit_account_id: Option<i64>,
) -> laravel::Result<Option<Account>> {
    if let Some(id) = explicit_account_id {
        return Account::query()
            .filter(Account::id.eq(id) & Account::deleted_at.is_null())
            .first()
            .await;
    }

    let accounts = Account::query()
        .filter(Account::deleted_at.is_null() & Account::kind.eq(suggested.account_kind))
        .get()
        .await?;

    // 1. Match exato por número de conta / identificador do cartão
    if let Some(target_num) = suggested.account_number.as_deref().filter(|s| !s.is_empty())
        && let Some(found) = accounts
            .iter()
            .find(|a| a.account_number.as_deref() == Some(target_num))
    {
        return Ok(Some(found.clone()));
    }

    // 2. Match por código do banco + tipo da conta
    if let Some(code) = suggested.bank_code.as_deref().map(normalize_bank_code)
        && !code.is_empty()
        && let Some(found) = accounts.iter().find(|a| {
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

    if let Some(found) = accounts.iter().find(|a| inst_ids.contains(&a.institution_id)) {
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

/// Compara dois nomes de pessoa ignorando caixa, acentos e espaços repetidos.
pub(crate) fn names_match(a: &str, b: &str) -> bool {
    let fa = fold(a);
    let fb = fold(b);
    if fa.is_empty() || fb.is_empty() {
        return false;
    }
    fa == fb || (fa.len() >= 10 && fb.len() >= 10 && (fa.contains(&fb) || fb.contains(&fa)))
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
