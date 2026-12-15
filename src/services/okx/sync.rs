//! Importação idempotente da OKX API v5 (somente leitura) para `transactions`.
//!
//! Disciplina alinhada à importação B3 (`src/services/import/`):
//! - Toda transação gravada recebe `origin = Origin::ImportOkx`;
//! - Chave idempotente: `SHA-256("okx:<account_id>:<tipo>:<external_id>")`;
//! - Campos em `locked_fields` nunca são sobrescritos;
//! - Lançamentos excluídos à mão (`deleted_at IS NOT NULL`) nunca são recriados;
//! - `RecalculatePositions` é despachado após o commit para cada ativo tocado;
//! - Ao final, executa conciliação somente leitura sem alterar o livro-razão.

use std::collections::{BTreeSet, HashSet};

use laravel::db;
use laravel::model::{create, update};
use laravel::numeric::Decimal as FrameworkDecimal;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::client::OkxReadOnlyClient;
use super::fx::{DatabasePtaxProvider, PtaxProvider};
use super::reconcile::{self, ReconcileError, ReconciliationReport};
use super::types::{Bill, Deposit, Fill, OkxError, Withdrawal};
use crate::audit;
use crate::config::services::Okx;
use crate::jobs::RecalculatePositions;
use crate::models::{
    Account, AccountKind, Asset, AssetClass, Institution, InstitutionKind, Origin, PriceSource, Transaction,
    TransactionKind,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OkxSyncReport {
    pub account_id: i64,
    pub okx_uid: Option<String>,
    pub inserted: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub skipped_deleted: usize,
    pub manual_conflict: usize,
    pub ignored: usize,
    pub touched_assets: Vec<i64>,
    pub reconciliation: ReconciliationReport,
}

#[derive(Debug, thiserror::Error)]
pub enum OkxSyncError {
    #[error(transparent)]
    Okx(#[from] OkxError),
    #[error("conta #{0} não encontrada ou excluída")]
    AccountNotFound(i64),
    #[error("{0}")]
    App(laravel::Error),
}

impl From<laravel::Error> for OkxSyncError {
    fn from(error: laravel::Error) -> Self {
        Self::App(error)
    }
}

impl From<ReconcileError> for OkxSyncError {
    fn from(error: ReconcileError) -> Self {
        match error {
            ReconcileError::Okx(err) => Self::Okx(err),
            ReconcileError::App(err) => Self::App(err),
        }
    }
}

struct OkxCandidate {
    key_hash: String,
    content_hash: String,
    asset_symbol: Option<String>,
    kind: TransactionKind,
    trade_date: Date,
    quantity: Option<Decimal>,
    unit_price: Option<Decimal>,
    gross_amount: Option<Decimal>,
    fees: Decimal,
    currency: String,
    fx_rate: Option<Decimal>,
    notes: Option<String>,
}

#[derive(Default)]
struct ApplyStats {
    inserted: usize,
    updated: usize,
    unchanged: usize,
    skipped_deleted: usize,
    manual_conflict: usize,
    touched_assets: BTreeSet<i64>,
}

/// Executa verificação `read_only`, importa histórico da OKX e devolve o relatório com conciliação.
pub async fn run(config: &Okx, account_id: Option<i64>, actor: &str) -> Result<OkxSyncReport, OkxSyncError> {
    run_with_ptax(config, account_id, actor, &DatabasePtaxProvider).await
}

/// Mesma rotina de `run`, aceitando provedor PTAX explícito (ponto de integração e testes).
pub async fn run_with_ptax(
    config: &Okx,
    account_id: Option<i64>,
    actor: &str,
    ptax: &dyn PtaxProvider,
) -> Result<OkxSyncReport, OkxSyncError> {
    let unverified = OkxReadOnlyClient::from_config(config)?;
    let client = unverified.verify_read_only().await?;
    let okx_uid = client.account_config().uid.clone();

    let account = resolve_account(account_id.or(config.account_id), actor).await?;

    let fills = client.fills_history().await?;
    let deposits = client.deposit_history().await?;
    let withdrawals = client.withdrawal_history().await?;
    let recent_bills = client.bills().await?;
    let archive_bills = client.bills_archive().await?;
    let bills = deduplicate_bills(recent_bills, archive_bills);

    let mut candidates = Vec::new();
    let mut ignored = 0usize;

    for fill in fills {
        match candidate_from_fill(account.id, &fill, ptax).await? {
            Some(candidate) => candidates.push(candidate),
            None => ignored += 1,
        }
    }

    for deposit in deposits {
        match candidate_from_deposit(account.id, &deposit, ptax).await? {
            Some(candidate) => candidates.push(candidate),
            None => ignored += 1,
        }
    }

    for withdrawal in withdrawals {
        match candidate_from_withdrawal(account.id, &withdrawal, ptax).await? {
            Some(candidate) => candidates.push(candidate),
            None => ignored += 1,
        }
    }

    for bill in bills {
        match candidate_from_bill(account.id, &bill, ptax).await? {
            Some(candidate) => candidates.push(candidate),
            None => ignored += 1,
        }
    }

    let stats = apply_candidates(account.id, candidates, actor).await?;

    for asset_id in &stats.touched_assets {
        RecalculatePositions { asset_id: *asset_id }.dispatch().await?;
    }

    let reconciliation = reconcile::check(&client, &account).await?;

    Ok(OkxSyncReport {
        account_id: account.id,
        okx_uid,
        inserted: stats.inserted,
        updated: stats.updated,
        unchanged: stats.unchanged,
        skipped_deleted: stats.skipped_deleted,
        manual_conflict: stats.manual_conflict,
        ignored,
        touched_assets: stats.touched_assets.into_iter().collect(),
        reconciliation,
    })
}

/// Apenas consulta a conciliação ao vivo (verifica `read_only` antes; nunca altera `transactions`).
pub async fn reconcile_only(
    config: &Okx,
    account_id: Option<i64>,
    actor: &str,
) -> Result<ReconciliationReport, OkxSyncError> {
    let unverified = OkxReadOnlyClient::from_config(config)?;
    let client = unverified.verify_read_only().await?;
    let account = resolve_account(account_id.or(config.account_id), actor).await?;

    Ok(reconcile::check(&client, &account).await?)
}

async fn apply_candidates(account_id: i64, candidates: Vec<OkxCandidate>, actor: &str) -> laravel::Result<ApplyStats> {
    db::transaction(async |tx| {
        db::query!(tx, "SELECT pg_advisory_xact_lock(hashtext('patrimonio.import_okx'))")
            .statement()
            .await?;
        audit::set_actor(tx, actor, Origin::ImportOkx).await?;

        let mut stats = ApplyStats::default();
        for candidate in candidates {
            let existing = find_by_key(&candidate.key_hash).await?;
            match existing {
                Some(entry) if entry.deleted_at.is_some() => {
                    stats.skipped_deleted += 1;
                }
                Some(entry) if entry.import_content_hash.as_deref() == Some(candidate.content_hash.as_str()) => {
                    stats.unchanged += 1;
                }
                Some(entry) => {
                    let had_conflict = update_unlocked(entry, &candidate, &mut stats.touched_assets).await?;
                    if had_conflict {
                        stats.manual_conflict += 1;
                    } else {
                        stats.updated += 1;
                    }
                }
                None => {
                    let asset_id = match candidate.asset_symbol.as_deref() {
                        Some(symbol) => Some(find_or_create_asset(symbol).await?.id),
                        None => None,
                    };
                    let entry = create!(Transaction {
                        account_id,
                        asset_id,
                        kind: candidate.kind,
                        trade_date: candidate.trade_date,
                        quantity: candidate.quantity.map(to_framework),
                        unit_price: candidate.unit_price.map(to_framework),
                        gross_amount: candidate.gross_amount.map(to_framework),
                        fees: to_framework(candidate.fees),
                        currency: &candidate.currency,
                        fx_rate: candidate.fx_rate.map(to_framework),
                        import_key_hash: &candidate.key_hash,
                        import_content_hash: &candidate.content_hash,
                        notes: candidate.notes.clone(),
                        origin: Origin::ImportOkx,
                    })
                    .await?;
                    stats.inserted += 1;
                    stats.touched_assets.extend(entry.asset_id);
                }
            }
        }

        Ok(stats)
    })
    .await
}

/// Atualiza somente campos alterados que não estejam travados em `locked_fields`.
async fn update_unlocked(
    mut entry: Transaction,
    candidate: &OkxCandidate,
    touched_assets: &mut BTreeSet<i64>,
) -> laravel::Result<bool> {
    let locked = entry.locked_fields.0.clone();
    let is_locked = |field: &str| locked.iter().any(|name| name == field);
    let mut had_conflict = false;
    let mut changed_any = false;

    if !same_opt_decimal(candidate.quantity, entry.quantity.as_ref()) {
        if is_locked("quantity") {
            had_conflict = true;
        } else {
            update!(entry {
                quantity: candidate.quantity.map(to_framework)
            })
            .await?;
            changed_any = true;
        }
    }

    if !same_opt_decimal(candidate.unit_price, entry.unit_price.as_ref()) {
        if is_locked("unit_price") {
            had_conflict = true;
        } else {
            update!(entry {
                unit_price: candidate.unit_price.map(to_framework)
            })
            .await?;
            changed_any = true;
        }
    }

    if !same_opt_decimal(candidate.gross_amount, entry.gross_amount.as_ref()) {
        if is_locked("gross_amount") {
            had_conflict = true;
        } else {
            update!(entry {
                gross_amount: candidate.gross_amount.map(to_framework)
            })
            .await?;
            changed_any = true;
        }
    }

    if !same_decimal(candidate.fees, &entry.fees) {
        if is_locked("fees") {
            had_conflict = true;
        } else {
            update!(entry {
                fees: to_framework(candidate.fees)
            })
            .await?;
            changed_any = true;
        }
    }

    if candidate.currency != entry.currency {
        if is_locked("currency") {
            had_conflict = true;
        } else {
            update!(entry {
                currency: &candidate.currency
            })
            .await?;
            changed_any = true;
        }
    }

    if !same_opt_decimal(candidate.fx_rate, entry.fx_rate.as_ref()) {
        if is_locked("fx_rate") {
            had_conflict = true;
        } else {
            update!(entry {
                fx_rate: candidate.fx_rate.map(to_framework)
            })
            .await?;
            changed_any = true;
        }
    }

    if candidate.notes != entry.notes {
        if is_locked("notes") {
            had_conflict = true;
        } else {
            update!(entry {
                notes: candidate.notes.clone()
            })
            .await?;
            changed_any = true;
        }
    }

    update!(entry {
        import_content_hash: &candidate.content_hash
    })
    .await?;

    if changed_any {
        touched_assets.extend(entry.asset_id);
    }

    Ok(had_conflict)
}

async fn candidate_from_fill(
    account_id: i64,
    fill: &Fill,
    ptax: &dyn PtaxProvider,
) -> laravel::Result<Option<OkxCandidate>> {
    let Some((base, quote)) = split_spot_pair(&fill.inst_id) else {
        return Ok(None);
    };
    let kind = match fill.side.to_ascii_lowercase().as_str() {
        "buy" => TransactionKind::Buy,
        "sell" => TransactionKind::Sell,
        _ => return Ok(None),
    };
    let Some(trade_date) = parse_okx_date(&fill.ts) else {
        return Ok(None);
    };
    let Some(qty) = parse_positive_decimal(&fill.fill_sz) else {
        return Ok(None);
    };
    let Some(price) = parse_positive_decimal(&fill.fill_px) else {
        return Ok(None);
    };

    // Na OKX v5, taxa cobrada vem negativa (rebate vem positivo); o livro-razão espera `fees >= 0`.
    let raw_fee = parse_decimal(&fill.fee).unwrap_or(Decimal::ZERO);
    let fee_ccy = fill.fee_ccy.trim().to_uppercase();
    let fee_in_quote = if raw_fee < Decimal::ZERO {
        let paid = -raw_fee;
        if fee_ccy == quote {
            paid
        } else if fee_ccy == base {
            (paid * price).round_dp(8)
        } else {
            Decimal::ZERO
        }
    } else {
        Decimal::ZERO
    };

    let (currency, fx_rate, unit_price, gross_amount, fees, ptax_note) =
        convert_quote_amount(&quote, trade_date, qty, price, fee_in_quote, ptax).await?;

    let mut note_parts = vec![format!("OKX {} #{}", fill.inst_id, fill.trade_id)];
    if !fee_ccy.is_empty() && raw_fee != Decimal::ZERO && fee_ccy != quote && fee_ccy != base {
        note_parts.push(format!("taxa original {} {}", raw_fee.normalize(), fee_ccy));
    }
    if let Some(extra) = ptax_note {
        note_parts.push(extra);
    }
    let notes = Some(note_parts.join(" · "));

    let key_hash = okx_key_hash(account_id, "fill", &fill.trade_id);
    let content_hash = content_hash(
        kind,
        trade_date,
        Some(qty),
        Some(unit_price),
        Some(gross_amount),
        fees,
        &currency,
        fx_rate,
        notes.as_deref(),
    );

    Ok(Some(OkxCandidate {
        key_hash,
        content_hash,
        asset_symbol: Some(base),
        kind,
        trade_date,
        quantity: Some(qty),
        unit_price: Some(unit_price),
        gross_amount: Some(gross_amount),
        fees,
        currency,
        fx_rate,
        notes,
    }))
}

async fn candidate_from_deposit(
    account_id: i64,
    deposit: &Deposit,
    ptax: &dyn PtaxProvider,
) -> laravel::Result<Option<OkxCandidate>> {
    // OKX v5: `state == "2"` = depósito concluído com sucesso.
    if deposit.state.trim() != "2" {
        return Ok(None);
    }
    let Some(trade_date) = parse_okx_date(&deposit.ts) else {
        return Ok(None);
    };
    let Some(amount) = parse_positive_decimal(&deposit.amt) else {
        return Ok(None);
    };
    let ccy = deposit.ccy.trim().to_uppercase();
    if ccy.is_empty() {
        return Ok(None);
    }

    let (asset_symbol, kind, quantity, gross_amount, currency, fx_rate) = if ccy == "BRL" {
        (
            None,
            TransactionKind::Contribution,
            None,
            Some(amount),
            "BRL".to_string(),
            None,
        )
    } else if is_usd_like(&ccy) {
        let rate = ptax.usd_brl_on(trade_date).await?;
        let (curr, gross) = match rate {
            Some(ptax_rate) => ("BRL".to_string(), Some((amount * ptax_rate).round_dp(8))),
            None => ("USD".to_string(), Some(amount)),
        };
        (
            Some(ccy.clone()),
            TransactionKind::TransferIn,
            Some(amount),
            gross,
            curr,
            rate,
        )
    } else {
        (
            Some(ccy.clone()),
            TransactionKind::TransferIn,
            Some(amount),
            None,
            normalize_currency(&ccy),
            None,
        )
    };

    let notes = Some(format!("OKX depósito {ccy} #{}", deposit.dep_id));
    let key_hash = okx_key_hash(account_id, "deposit", &deposit.dep_id);
    let content_hash = content_hash(
        kind,
        trade_date,
        quantity,
        None,
        gross_amount,
        Decimal::ZERO,
        &currency,
        fx_rate,
        notes.as_deref(),
    );

    Ok(Some(OkxCandidate {
        key_hash,
        content_hash,
        asset_symbol,
        kind,
        trade_date,
        quantity,
        unit_price: None,
        gross_amount,
        fees: Decimal::ZERO,
        currency,
        fx_rate,
        notes,
    }))
}

async fn candidate_from_withdrawal(
    account_id: i64,
    withdrawal: &Withdrawal,
    ptax: &dyn PtaxProvider,
) -> laravel::Result<Option<OkxCandidate>> {
    // OKX v5: `state == "2"` = saque concluído com sucesso.
    if withdrawal.state.trim() != "2" {
        return Ok(None);
    }
    let Some(trade_date) = parse_okx_date(&withdrawal.ts) else {
        return Ok(None);
    };
    let Some(amount) = parse_positive_decimal(&withdrawal.amt) else {
        return Ok(None);
    };
    let ccy = withdrawal.ccy.trim().to_uppercase();
    if ccy.is_empty() {
        return Ok(None);
    }
    let raw_fee = withdrawal
        .fee
        .as_deref()
        .and_then(parse_decimal)
        .map(|value| value.abs())
        .unwrap_or(Decimal::ZERO);

    let (asset_symbol, kind, quantity, gross_amount, fees, currency, fx_rate) = if ccy == "BRL" {
        (
            None,
            TransactionKind::Withdrawal,
            None,
            Some(amount),
            raw_fee,
            "BRL".to_string(),
            None,
        )
    } else if is_usd_like(&ccy) {
        let rate = ptax.usd_brl_on(trade_date).await?;
        let (curr, gross, converted_fee) = match rate {
            Some(ptax_rate) => (
                "BRL".to_string(),
                Some((amount * ptax_rate).round_dp(8)),
                (raw_fee * ptax_rate).round_dp(8),
            ),
            None => ("USD".to_string(), Some(amount), raw_fee),
        };
        (
            Some(ccy.clone()),
            TransactionKind::TransferOut,
            Some(amount),
            gross,
            converted_fee,
            curr,
            rate,
        )
    } else {
        (
            Some(ccy.clone()),
            TransactionKind::TransferOut,
            Some(amount),
            None,
            raw_fee,
            normalize_currency(&ccy),
            None,
        )
    };

    let notes = Some(format!("OKX saque {ccy} #{}", withdrawal.wd_id));
    let key_hash = okx_key_hash(account_id, "withdrawal", &withdrawal.wd_id);
    let content_hash = content_hash(
        kind,
        trade_date,
        quantity,
        None,
        gross_amount,
        fees,
        &currency,
        fx_rate,
        notes.as_deref(),
    );

    Ok(Some(OkxCandidate {
        key_hash,
        content_hash,
        asset_symbol,
        kind,
        trade_date,
        quantity,
        unit_price: None,
        gross_amount,
        fees,
        currency,
        fx_rate,
        notes,
    }))
}

async fn candidate_from_bill(
    account_id: i64,
    bill: &Bill,
    ptax: &dyn PtaxProvider,
) -> laravel::Result<Option<OkxCandidate>> {
    // Bills de trade (`type == "2"` ou com `tradeId`) já entram via `fills-history`;
    // transferências internas (`type == "1"`) entre trading e funding não alteram o saldo total na OKX.
    if bill.trade_id.as_deref().is_some_and(|id| !id.trim().is_empty()) {
        return Ok(None);
    }
    if matches!(bill.bill_type.trim(), "1" | "2") {
        return Ok(None);
    }

    let Some(trade_date) = parse_okx_date(&bill.ts) else {
        return Ok(None);
    };
    let Some(bal_chg) = parse_decimal(&bill.bal_chg) else {
        return Ok(None);
    };
    if bal_chg.is_zero() {
        return Ok(None);
    }

    let ccy = bill.ccy.trim().to_uppercase();
    if ccy.is_empty() {
        return Ok(None);
    }

    let amount = bal_chg.abs();
    let kind = if bal_chg > Decimal::ZERO {
        TransactionKind::Interest
    } else {
        TransactionKind::Fee
    };

    let (asset_symbol, quantity, gross_amount, currency, fx_rate) = if ccy == "BRL" {
        (None, None, Some(amount), "BRL".to_string(), None)
    } else if is_usd_like(&ccy) {
        let rate = ptax.usd_brl_on(trade_date).await?;
        let (curr, gross) = match rate {
            Some(ptax_rate) => ("BRL".to_string(), Some((amount * ptax_rate).round_dp(8))),
            None => ("USD".to_string(), Some(amount)),
        };
        (Some(ccy.clone()), Some(amount), gross, curr, rate)
    } else {
        (Some(ccy.clone()), Some(amount), None, normalize_currency(&ccy), None)
    };

    let notes = Some(format!(
        "OKX bill tipo {} {ccy} #{}",
        bill.bill_type.trim(),
        bill.bill_id
    ));
    let key_hash = okx_key_hash(account_id, "bill", &bill.bill_id);
    let content_hash = content_hash(
        kind,
        trade_date,
        quantity,
        None,
        gross_amount,
        Decimal::ZERO,
        &currency,
        fx_rate,
        notes.as_deref(),
    );

    Ok(Some(OkxCandidate {
        key_hash,
        content_hash,
        asset_symbol,
        kind,
        trade_date,
        quantity,
        unit_price: None,
        gross_amount,
        fees: Decimal::ZERO,
        currency,
        fx_rate,
        notes,
    }))
}

async fn convert_quote_amount(
    quote: &str,
    trade_date: Date,
    qty: Decimal,
    price: Decimal,
    fee_in_quote: Decimal,
    ptax: &dyn PtaxProvider,
) -> laravel::Result<(String, Option<Decimal>, Decimal, Decimal, Decimal, Option<String>)> {
    if quote == "BRL" {
        return Ok((
            "BRL".to_string(),
            None,
            price.round_dp(8),
            (qty * price).round_dp(8),
            fee_in_quote.round_dp(8),
            None,
        ));
    }

    if is_usd_like(quote) {
        if let Some(rate) = ptax.usd_brl_on(trade_date).await? {
            return Ok((
                "BRL".to_string(),
                Some(rate.round_dp(8)),
                (price * rate).round_dp(8),
                (qty * price * rate).round_dp(8),
                (fee_in_quote * rate).round_dp(8),
                None,
            ));
        }

        return Ok((
            "USD".to_string(),
            None,
            price.round_dp(8),
            (qty * price).round_dp(8),
            fee_in_quote.round_dp(8),
            Some(format!("cotado em {quote}; aguardando PTAX")),
        ));
    }

    Ok((
        normalize_currency(quote),
        None,
        price.round_dp(8),
        (qty * price).round_dp(8),
        fee_in_quote.round_dp(8),
        Some(format!("par cotado em {quote}")),
    ))
}

async fn resolve_account(explicit_id: Option<i64>, actor: &str) -> Result<Account, OkxSyncError> {
    if let Some(id) = explicit_id {
        let Some(account) = Account::query()
            .filter(Account::id.eq(id) & Account::deleted_at.is_null())
            .first()
            .await?
        else {
            return Err(OkxSyncError::AccountNotFound(id));
        };
        return Ok(account);
    }

    if let Some(institution) = Institution::query()
        .filter(Institution::deleted_at.is_null() & db::raw!("lower(name) = 'okx'"))
        .first()
        .await?
        && let Some(account) = Account::query()
            .filter(Account::institution_id.eq(institution.id) & Account::deleted_at.is_null())
            .order_by(Account::id)
            .first()
            .await?
    {
        return Ok(account);
    }

    let account = db::transaction(async |tx| {
        audit::set_actor(tx, actor, Origin::ImportOkx).await?;
        let institution = match Institution::query()
            .filter(Institution::deleted_at.is_null() & db::raw!("lower(name) = 'okx'"))
            .first()
            .await?
        {
            Some(existing) => existing,
            None => {
                create!(Institution {
                    name: "OKX",
                    kind: InstitutionKind::Exchange,
                    country: "SC",
                    origin: Origin::ImportOkx,
                })
                .await?
            }
        };

        create!(Account {
            institution_id: institution.id,
            name: "OKX",
            currency: "USD",
            kind: AccountKind::Crypto,
            origin: Origin::ImportOkx,
        })
        .await
    })
    .await?;

    Ok(account)
}

async fn find_or_create_asset(symbol: &str) -> laravel::Result<Asset> {
    let symbol = symbol.trim().to_uppercase();
    if let Some(mut asset) = Asset::query()
        .filter(db::raw!("upper(symbol) = {symbol}"))
        .first()
        .await?
    {
        if asset.deleted_at.is_some() {
            update!(asset { deleted_at: None }).await?;
        }
        return Ok(asset);
    }

    let (class, price_source, currency) = match symbol.as_str() {
        "USD" | "EUR" | "GBP" => (AssetClass::Currency, PriceSource::None, "USD"),
        _ => (AssetClass::Crypto, PriceSource::Coingecko, "USD"),
    };

    create!(Asset {
        symbol: &symbol,
        name: &symbol,
        class,
        currency,
        price_source,
        origin: Origin::ImportOkx,
    })
    .await
}

/// Inclui lançamentos excluídos para não recriar o que o usuário apagou à mão.
async fn find_by_key(key_hash: &str) -> laravel::Result<Option<Transaction>> {
    Transaction::query()
        .filter(Transaction::import_key_hash.eq(key_hash))
        .order_by(Transaction::deleted_at.desc())
        .first()
        .await
}

fn deduplicate_bills(recent: Vec<Bill>, archive: Vec<Bill>) -> Vec<Bill> {
    let mut seen = HashSet::new();
    let mut combined = Vec::with_capacity(recent.len() + archive.len());

    for bill in recent.into_iter().chain(archive) {
        if !bill.bill_id.is_empty() && seen.insert(bill.bill_id.clone()) {
            combined.push(bill);
        }
    }

    combined
}

pub fn okx_key_hash(account_id: i64, kind: &str, external_id: &str) -> String {
    sha256(format!("okx:{account_id}:{kind}:{external_id}").as_bytes())
}

#[allow(clippy::too_many_arguments)]
fn content_hash(
    kind: TransactionKind,
    trade_date: Date,
    quantity: Option<Decimal>,
    unit_price: Option<Decimal>,
    gross_amount: Option<Decimal>,
    fees: Decimal,
    currency: &str,
    fx_rate: Option<Decimal>,
    notes: Option<&str>,
) -> String {
    let payload = format!(
        "{kind:?}|{trade_date}|{}|{}|{}|{}|{currency}|{}|{}",
        opt_decimal_str(quantity),
        opt_decimal_str(unit_price),
        opt_decimal_str(gross_amount),
        fees.normalize(),
        opt_decimal_str(fx_rate),
        notes.unwrap_or_default(),
    );
    sha256(payload.as_bytes())
}

fn opt_decimal_str(value: Option<Decimal>) -> String {
    value.map(|number| number.normalize().to_string()).unwrap_or_default()
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn split_spot_pair(inst_id: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = inst_id.trim().split('-').collect();
    if parts.len() != 2 || parts[0].is_empty() || parts[1].is_empty() {
        return None;
    }
    Some((parts[0].to_uppercase(), parts[1].to_uppercase()))
}

fn is_usd_like(currency: &str) -> bool {
    matches!(currency, "USD" | "USDT" | "USDC")
}

/// Coluna `transactions.currency` é `char(3)`: normaliza stablecoins para `"USD"`.
fn normalize_currency(currency: &str) -> String {
    let upper = currency.trim().to_uppercase();
    if is_usd_like(&upper) {
        return "USD".to_string();
    }
    if upper.len() == 3 && upper.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return upper;
    }
    "USD".to_string()
}

fn parse_okx_date(ms_str: &str) -> Option<Date> {
    let ms: i64 = ms_str.trim().parse().ok()?;
    let timestamp = Timestamp::from_millisecond(ms).ok()?;
    Some(timestamp.in_tz("America/Sao_Paulo").ok()?.date())
}

fn parse_decimal(value: &str) -> Option<Decimal> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<Decimal>().ok().map(|number| number.normalize())
}

fn parse_positive_decimal(value: &str) -> Option<Decimal> {
    let number = parse_decimal(value)?;
    (number > Decimal::ZERO).then_some(number)
}

fn to_framework(value: Decimal) -> FrameworkDecimal {
    value
        .normalize()
        .to_string()
        .parse()
        .expect("rust_decimal é um decimal válido")
}

fn same_decimal(new: Decimal, old: &FrameworkDecimal) -> bool {
    old.to_string()
        .parse::<Decimal>()
        .ok()
        .is_some_and(|existing| existing.normalize() == new.normalize())
}

fn same_opt_decimal(new: Option<Decimal>, old: Option<&FrameworkDecimal>) -> bool {
    match (new, old) {
        (None, None) => true,
        (Some(new), Some(old)) => same_decimal(new, old),
        _ => false,
    }
}
