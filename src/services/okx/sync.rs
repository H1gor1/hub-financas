//! Importação idempotente da OKX API v5 (somente leitura) para `transactions`.
//!
//! Garantias:
//! - Toda transação gravada recebe `origin = Origin::ImportOkx` e valores monetários em `BRL`;
//! - Operações sem PTAX (ou em pares sem conversão direta para BRL) ficam isoladas em `pending_conversion`
//!   e não entram no livro-razão em USD/cripto;
//! - Chave idempotente de fill inclui `instId:tradeId` (evita colisão entre instrumentos);
//! - Candidatos são ordenados cronologicamente (`fillTime`/`ts`) antes da gravação;
//! - Campos em `locked_fields` nunca são sobrescritos e lançamentos excluídos à mão nunca são recriados;
//! - Recálculo roda de forma síncrona após o commit antes da conciliação somente leitura.

use std::collections::{BTreeSet, HashSet};

use laravel::db;
use laravel::model::{create, update};
use laravel::numeric::Decimal as FrameworkDecimal;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::client::{MAX_PAGES, OkxReadOnlyClient};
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

/// Evento da OKX que não foi gravado no livro-razão por aguardar conversão confiável para BRL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingConversion {
    pub kind: String,
    pub external_id: String,
    pub inst_id: Option<String>,
    pub trade_date: String,
    pub currency: String,
    pub reason: String,
}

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
    pub pending_conversion: Vec<PendingConversion>,
    pub warnings: Vec<String>,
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
    timestamp_ms: i64,
    sort_tiebreaker: String,
    leg_order: u8,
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

enum ConversionOutcome {
    Ready(Vec<OkxCandidate>),
    Pending(PendingConversion),
    Ignored,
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

    let account = resolve_or_create_account(account_id.or(config.account_id), actor).await?;

    let fills_page = client.fills_history().await?;
    let deposits_page = client.deposit_history().await?;
    let withdrawals_page = client.withdrawal_history().await?;
    let recent_bills_page = client.bills().await?;
    let archive_bills_page = client.bills_archive().await?;

    let mut warnings = Vec::new();
    for (label, truncated) in [
        ("fills-history", fills_page.truncated),
        ("deposit-history", deposits_page.truncated),
        ("withdrawal-history", withdrawals_page.truncated),
        ("account/bills", recent_bills_page.truncated),
        ("account/bills-archive", archive_bills_page.truncated),
    ] {
        if truncated {
            let warning = format!(
                "Paginação de {label} foi interrompida antes do fim (teto de {MAX_PAGES} páginas ou cursor sem avanço); registros mais antigos podem ter ficado de fora."
            );
            tracing::warn!(endpoint = label, max_pages = MAX_PAGES, "{warning}");
            warnings.push(warning);
        }
    }

    let mut fills = fills_page.items;
    // Ordena execuções por `fillTime` (fallback `ts`) em ordem crescente antes de processar.
    fills.sort_by(|left, right| {
        fill_timestamp_ms(left)
            .cmp(&fill_timestamp_ms(right))
            .then_with(|| left.inst_id.cmp(&right.inst_id))
            .then_with(|| left.trade_id.cmp(&right.trade_id))
    });

    let bills = deduplicate_bills(recent_bills_page.items, archive_bills_page.items);

    let mut candidates = Vec::new();
    let mut pending_conversion = Vec::new();
    let mut ignored = 0usize;

    for fill in fills {
        collect_outcome(
            candidates_from_fill(account.id, &fill, ptax).await?,
            &mut candidates,
            &mut pending_conversion,
            &mut ignored,
        );
    }

    for deposit in deposits_page.items {
        collect_outcome(
            candidate_from_deposit(account.id, &deposit, ptax).await?,
            &mut candidates,
            &mut pending_conversion,
            &mut ignored,
        );
    }

    for withdrawal in withdrawals_page.items {
        collect_outcome(
            candidate_from_withdrawal(account.id, &withdrawal, ptax).await?,
            &mut candidates,
            &mut pending_conversion,
            &mut ignored,
        );
    }

    for bill in bills {
        collect_outcome(
            candidate_from_bill(account.id, &bill, ptax).await?,
            &mut candidates,
            &mut pending_conversion,
            &mut ignored,
        );
    }

    // Garante ordem cronológica consistente nos `id`s gravados para recálculo no mesmo dia.
    candidates.sort_by(|left, right| {
        left.timestamp_ms
            .cmp(&right.timestamp_ms)
            .then_with(|| left.sort_tiebreaker.cmp(&right.sort_tiebreaker))
            .then_with(|| left.leg_order.cmp(&right.leg_order))
    });

    let stats = apply_candidates(account.id, candidates, actor).await?;

    // Recalcula de forma síncrona antes da conciliação (mesmo com QUEUE_CONNECTION=redis).
    for asset_id in &stats.touched_assets {
        RecalculatePositions { asset_id: *asset_id }.dispatch_sync().await?;
    }

    let reconciliation = reconcile::check(&client, Some(&account)).await?;

    Ok(OkxSyncReport {
        account_id: account.id,
        okx_uid,
        inserted: stats.inserted,
        updated: stats.updated,
        unchanged: stats.unchanged,
        skipped_deleted: stats.skipped_deleted,
        manual_conflict: stats.manual_conflict,
        ignored,
        pending_conversion,
        warnings,
        touched_assets: stats.touched_assets.into_iter().collect(),
        reconciliation,
    })
}

/// Consulta a conciliação ao vivo em modo estritamente somente leitura (não escreve no banco).
pub async fn reconcile_only(config: &Okx, account_id: Option<i64>) -> Result<ReconciliationReport, OkxSyncError> {
    let unverified = OkxReadOnlyClient::from_config(config)?;
    let client = unverified.verify_read_only().await?;
    let account = find_existing_account(account_id.or(config.account_id)).await?;

    Ok(reconcile::check(&client, account.as_ref()).await?)
}

fn collect_outcome(
    outcome: ConversionOutcome,
    candidates: &mut Vec<OkxCandidate>,
    pending: &mut Vec<PendingConversion>,
    ignored: &mut usize,
) {
    match outcome {
        ConversionOutcome::Ready(items) => candidates.extend(items),
        ConversionOutcome::Pending(item) => pending.push(item),
        ConversionOutcome::Ignored => *ignored += 1,
    }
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

async fn candidates_from_fill(
    account_id: i64,
    fill: &Fill,
    ptax: &dyn PtaxProvider,
) -> laravel::Result<ConversionOutcome> {
    let Some((base, quote)) = split_spot_pair(&fill.inst_id) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let kind = match fill.side.to_ascii_lowercase().as_str() {
        "buy" => TransactionKind::Buy,
        "sell" => TransactionKind::Sell,
        _ => return Ok(ConversionOutcome::Ignored),
    };
    let Some(timestamp_ms) = fill_timestamp_ms(fill) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let Some(trade_date) = date_from_ms(timestamp_ms) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let Some(qty) = parse_positive_decimal(&fill.fill_sz) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let Some(price) = parse_positive_decimal(&fill.fill_px) else {
        return Ok(ConversionOutcome::Ignored);
    };

    let inst_id = fill.inst_id.trim().to_uppercase();
    let external_id = fill_external_id(&inst_id, fill);
    if external_id.is_empty() {
        return Ok(ConversionOutcome::Ignored);
    }

    // Só grava no livro-razão valores convertidos para BRL na mesma operação.
    let (fx_rate, quote_to_brl) = if quote == "BRL" {
        (None, Decimal::ONE)
    } else if is_usd_like(&quote) {
        match ptax.usd_brl_on(trade_date).await? {
            Some(rate) => (Some(rate.round_dp(8)), rate),
            None => {
                return Ok(ConversionOutcome::Pending(PendingConversion {
                    kind: "fill".to_string(),
                    external_id,
                    inst_id: Some(inst_id),
                    trade_date: trade_date.to_string(),
                    currency: quote,
                    reason: "PTAX indisponível para converter a operação em BRL".to_string(),
                }));
            }
        }
    } else {
        return Ok(ConversionOutcome::Pending(PendingConversion {
            kind: "fill".to_string(),
            external_id,
            inst_id: Some(inst_id),
            trade_date: trade_date.to_string(),
            currency: quote,
            reason: "par sem conversão direta para BRL".to_string(),
        }));
    };

    // Na OKX v5, taxa cobrada vem negativa (rebate vem positivo); o livro-razão espera `fees >= 0` em BRL.
    let raw_fee = parse_decimal(&fill.fee).unwrap_or(Decimal::ZERO);
    let fee_ccy = fill.fee_ccy.trim().to_uppercase();
    let paid_fee = if raw_fee < Decimal::ZERO {
        -raw_fee
    } else {
        Decimal::ZERO
    };

    if paid_fee > Decimal::ZERO && !fee_ccy.is_empty() && fee_ccy != quote && fee_ccy != base {
        return Ok(ConversionOutcome::Pending(PendingConversion {
            kind: "fill".to_string(),
            external_id,
            inst_id: Some(inst_id),
            trade_date: trade_date.to_string(),
            currency: fee_ccy,
            reason: "taxa em moeda terceira sem conversão para BRL".to_string(),
        }));
    }

    let gross_quote = qty * price;
    let gross_brl = (gross_quote * quote_to_brl).round_dp(8);

    let (base_qty, unit_price_brl, fees_brl, quote_fee, fee_note) = if paid_fee > Decimal::ZERO && fee_ccy == base {
        match kind {
            // Na compra spot com taxa descontada na base (ex.: BTC), o saldo efetivo recebido é `fillSz - fee`.
            TransactionKind::Buy => {
                let net_qty = (qty - paid_fee).normalize();
                if net_qty <= Decimal::ZERO {
                    return Ok(ConversionOutcome::Ignored);
                }
                let effective_unit_price = (gross_brl / net_qty).round_dp(8);
                (
                    net_qty,
                    effective_unit_price,
                    Decimal::ZERO,
                    Decimal::ZERO,
                    Some(format!("taxa retida na base: {} {base}", paid_fee.normalize())),
                )
            }
            TransactionKind::Sell => {
                // Na venda spot com taxa cobrada na base (ex.: BTC), saem `fillSz + fee` da posição
                // pelo mesmo valor líquido `gross_brl`, sem precisar de `Fee` com quantidade.
                let total_spent_qty = (qty + paid_fee).normalize();
                let effective_unit_price = (gross_brl / total_spent_qty).round_dp(8);
                (
                    total_spent_qty,
                    effective_unit_price,
                    Decimal::ZERO,
                    Decimal::ZERO,
                    Some(format!("taxa na base: {} {base}", paid_fee.normalize())),
                )
            }
            _ => unreachable!(),
        }
    } else {
        let fee_brl = (paid_fee * quote_to_brl).round_dp(8);
        (qty, (price * quote_to_brl).round_dp(8), fee_brl, paid_fee, None)
    };

    let mut note_parts = vec![format!("OKX {inst_id} #{}", fill.trade_id.trim())];
    if let Some(extra) = fee_note {
        note_parts.push(extra);
    }
    let notes = Some(note_parts.join(" · "));

    let base_key_hash = okx_key_hash(account_id, "fill", &external_id);
    let base_content_hash = content_hash(
        kind,
        trade_date,
        Some(base_qty),
        Some(unit_price_brl),
        Some(gross_brl),
        fees_brl,
        "BRL",
        fx_rate,
        notes.as_deref(),
    );

    let mut legs = vec![OkxCandidate {
        timestamp_ms,
        sort_tiebreaker: format!("fill:{external_id}"),
        leg_order: 0,
        key_hash: base_key_hash,
        content_hash: base_content_hash,
        asset_symbol: Some(base),
        kind,
        trade_date,
        quantity: Some(base_qty),
        unit_price: Some(unit_price_brl),
        gross_amount: Some(gross_brl),
        fees: fees_brl,
        currency: "BRL".to_string(),
        fx_rate,
        notes,
    }];

    // Contrapartida da moeda de cotação (caixa BRL ou posição de stablecoin/USD).
    legs.extend(fill_quote_counterparties(
        account_id,
        &inst_id,
        &external_id,
        &quote,
        kind,
        timestamp_ms,
        trade_date,
        gross_quote,
        quote_fee,
        quote_to_brl,
        fx_rate,
    ));

    Ok(ConversionOutcome::Ready(legs))
}

#[allow(clippy::too_many_arguments)]
fn fill_quote_counterparties(
    account_id: i64,
    inst_id: &str,
    external_id: &str,
    quote: &str,
    base_kind: TransactionKind,
    timestamp_ms: i64,
    trade_date: Date,
    gross_quote: Decimal,
    quote_fee: Decimal,
    quote_to_brl: Decimal,
    fx_rate: Option<Decimal>,
) -> Vec<OkxCandidate> {
    let key_hash = okx_key_hash(account_id, "fill_quote", external_id);
    let notes = Some(format!("OKX contrapartida {inst_id} ({quote}) #{external_id}"));

    if quote == "BRL" {
        let delta = match base_kind {
            TransactionKind::Buy => -(gross_quote + quote_fee),
            TransactionKind::Sell => gross_quote - quote_fee,
            _ => return Vec::new(),
        }
        .round_dp(8);
        if delta.is_zero() {
            return Vec::new();
        }
        let kind = TransactionKind::BalanceAdjustment;
        let content_hash = content_hash(
            kind,
            trade_date,
            None,
            None,
            Some(delta),
            Decimal::ZERO,
            "BRL",
            None,
            notes.as_deref(),
        );
        return vec![OkxCandidate {
            timestamp_ms,
            sort_tiebreaker: format!("fill:{external_id}"),
            leg_order: 1,
            key_hash,
            content_hash,
            asset_symbol: None,
            kind,
            trade_date,
            quantity: None,
            unit_price: None,
            gross_amount: Some(delta),
            fees: Decimal::ZERO,
            currency: "BRL".to_string(),
            fx_rate: None,
            notes,
        }];
    }

    // Moeda de cotação USD/USDT/USDC rastreada como ativo no livro-razão:
    // na compra da base, a venda da stablecoin corresponde estritamente a `gross_quote` convertido,
    // e eventual taxa (`quote_fee`) sai por `TransferOut` ao PM sem gerar lucro/prejuízo artificial
    // (o custo em BRL da taxa já está contabilizado uma única vez em `fees` da perna base).
    let (kind, trade_qty) = match base_kind {
        TransactionKind::Buy => (TransactionKind::Sell, gross_quote.normalize()),
        TransactionKind::Sell => (TransactionKind::Buy, (gross_quote - quote_fee).normalize()),
        _ => return Vec::new(),
    };

    let mut legs = Vec::new();
    if trade_qty > Decimal::ZERO {
        let unit_price_brl = quote_to_brl.round_dp(8);
        let gross_brl = (trade_qty * quote_to_brl).round_dp(8);
        let content_hash = content_hash(
            kind,
            trade_date,
            Some(trade_qty),
            Some(unit_price_brl),
            Some(gross_brl),
            Decimal::ZERO,
            "BRL",
            fx_rate,
            notes.as_deref(),
        );

        legs.push(OkxCandidate {
            timestamp_ms,
            sort_tiebreaker: format!("fill:{external_id}"),
            leg_order: 1,
            key_hash,
            content_hash,
            asset_symbol: Some(quote.to_string()),
            kind,
            trade_date,
            quantity: Some(trade_qty),
            unit_price: Some(unit_price_brl),
            gross_amount: Some(gross_brl),
            fees: Decimal::ZERO,
            currency: "BRL".to_string(),
            fx_rate,
            notes,
        });
    }

    if base_kind == TransactionKind::Buy && quote_fee > Decimal::ZERO {
        let fee_qty = quote_fee.normalize();
        let fee_key_hash = okx_key_hash(account_id, "fill_quote_fee", external_id);
        let fee_notes = Some(format!("OKX taxa em {quote} de {inst_id} #{external_id}"));
        let fee_content_hash = content_hash(
            TransactionKind::TransferOut,
            trade_date,
            Some(fee_qty),
            None,
            None,
            Decimal::ZERO,
            "BRL",
            None,
            fee_notes.as_deref(),
        );

        legs.push(OkxCandidate {
            timestamp_ms,
            sort_tiebreaker: format!("fill:{external_id}"),
            leg_order: 2,
            key_hash: fee_key_hash,
            content_hash: fee_content_hash,
            asset_symbol: Some(quote.to_string()),
            kind: TransactionKind::TransferOut,
            trade_date,
            quantity: Some(fee_qty),
            unit_price: None,
            gross_amount: None,
            fees: Decimal::ZERO,
            currency: "BRL".to_string(),
            fx_rate: None,
            notes: fee_notes,
        });
    }

    legs
}

async fn candidate_from_deposit(
    account_id: i64,
    deposit: &Deposit,
    ptax: &dyn PtaxProvider,
) -> laravel::Result<ConversionOutcome> {
    // OKX v5: `state == "2"` = depósito concluído com sucesso.
    if deposit.state.trim() != "2" {
        return Ok(ConversionOutcome::Ignored);
    }
    let Some(timestamp_ms) = parse_ms(&deposit.ts) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let Some(trade_date) = date_from_ms(timestamp_ms) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let Some(amount) = parse_positive_decimal(&deposit.amt) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let ccy = deposit.ccy.trim().to_uppercase();
    if ccy.is_empty() {
        return Ok(ConversionOutcome::Ignored);
    }

    let (asset_symbol, kind, quantity, unit_price, gross_amount, fx_rate) = if ccy == "BRL" {
        (
            None,
            TransactionKind::Contribution,
            None,
            None,
            Some(amount.round_dp(8)),
            None,
        )
    } else if is_usd_like(&ccy) {
        let Some(rate) = ptax.usd_brl_on(trade_date).await? else {
            return Ok(ConversionOutcome::Pending(PendingConversion {
                kind: "deposit".to_string(),
                external_id: deposit.dep_id.clone(),
                inst_id: None,
                trade_date: trade_date.to_string(),
                currency: ccy,
                reason: "PTAX indisponível para converter depósito em BRL".to_string(),
            }));
        };
        (
            Some(ccy.clone()),
            TransactionKind::TransferIn,
            Some(amount),
            Some(rate.round_dp(8)),
            Some((amount * rate).round_dp(8)),
            Some(rate.round_dp(8)),
        )
    } else {
        // Depósito externo de cripto sem custo de aquisição conhecido: fica pendente para não diluir o PM.
        return Ok(ConversionOutcome::Pending(PendingConversion {
            kind: "deposit".to_string(),
            external_id: deposit.dep_id.clone(),
            inst_id: None,
            trade_date: trade_date.to_string(),
            currency: ccy,
            reason: "depósito cripto sem custo de aquisição conhecido: informe o custo de aquisição para lançar a transferência"
                .to_string(),
        }));
    };

    let notes = Some(format!("OKX depósito {ccy} #{}", deposit.dep_id));
    let key_hash = okx_key_hash(account_id, "deposit", &deposit.dep_id);
    let content_hash = content_hash(
        kind,
        trade_date,
        quantity,
        unit_price,
        gross_amount,
        Decimal::ZERO,
        "BRL",
        fx_rate,
        notes.as_deref(),
    );

    Ok(ConversionOutcome::Ready(vec![OkxCandidate {
        timestamp_ms,
        sort_tiebreaker: format!("deposit:{}", deposit.dep_id),
        leg_order: 0,
        key_hash,
        content_hash,
        asset_symbol,
        kind,
        trade_date,
        quantity,
        unit_price,
        gross_amount,
        fees: Decimal::ZERO,
        currency: "BRL".to_string(),
        fx_rate,
        notes,
    }]))
}

async fn candidate_from_withdrawal(
    account_id: i64,
    withdrawal: &Withdrawal,
    ptax: &dyn PtaxProvider,
) -> laravel::Result<ConversionOutcome> {
    // OKX v5: `state == "2"` = saque concluído com sucesso.
    if withdrawal.state.trim() != "2" {
        return Ok(ConversionOutcome::Ignored);
    }
    let Some(timestamp_ms) = parse_ms(&withdrawal.ts) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let Some(trade_date) = date_from_ms(timestamp_ms) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let Some(amount) = parse_positive_decimal(&withdrawal.amt) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let ccy = withdrawal.ccy.trim().to_uppercase();
    if ccy.is_empty() {
        return Ok(ConversionOutcome::Ignored);
    }
    let raw_fee = withdrawal
        .fee
        .as_deref()
        .and_then(parse_decimal)
        .map(|value| value.abs())
        .unwrap_or(Decimal::ZERO);
    let fee_ccy = withdrawal
        .fee_ccy
        .as_deref()
        .map(|value| value.trim().to_uppercase())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| ccy.clone());

    if raw_fee > Decimal::ZERO && fee_ccy != ccy {
        return Ok(ConversionOutcome::Pending(PendingConversion {
            kind: "withdrawal".to_string(),
            external_id: withdrawal.wd_id.clone(),
            inst_id: None,
            trade_date: trade_date.to_string(),
            currency: fee_ccy,
            reason: "taxa de saque em moeda diferente sem conversão para BRL".to_string(),
        }));
    }

    let total_out = (amount + raw_fee).normalize();
    let (asset_symbol, kind, quantity, unit_price, gross_amount, fees_brl, fx_rate, extra_note) = if ccy == "BRL" {
        (
            None,
            TransactionKind::Withdrawal,
            None,
            None,
            Some(total_out.round_dp(8)),
            raw_fee.round_dp(8),
            None,
            None,
        )
    } else if is_usd_like(&ccy) {
        let Some(rate) = ptax.usd_brl_on(trade_date).await? else {
            return Ok(ConversionOutcome::Pending(PendingConversion {
                kind: "withdrawal".to_string(),
                external_id: withdrawal.wd_id.clone(),
                inst_id: None,
                trade_date: trade_date.to_string(),
                currency: ccy,
                reason: "PTAX indisponível para converter saque em BRL".to_string(),
            }));
        };
        (
            Some(ccy.clone()),
            TransactionKind::TransferOut,
            Some(total_out),
            Some(rate.round_dp(8)),
            Some((total_out * rate).round_dp(8)),
            (raw_fee * rate).round_dp(8),
            Some(rate.round_dp(8)),
            None,
        )
    } else {
        // Taxa de rede em cripto soma à quantidade retirada; coluna `fees` permanece estritamente em BRL.
        let note = (raw_fee > Decimal::ZERO).then(|| format!("taxa de rede: {} {ccy}", raw_fee.normalize()));
        (
            Some(ccy.clone()),
            TransactionKind::TransferOut,
            Some(total_out),
            None,
            None,
            Decimal::ZERO,
            None,
            note,
        )
    };

    let mut note_parts = vec![format!("OKX saque {ccy} #{}", withdrawal.wd_id)];
    if let Some(extra) = extra_note {
        note_parts.push(extra);
    }
    let notes = Some(note_parts.join(" · "));

    let key_hash = okx_key_hash(account_id, "withdrawal", &withdrawal.wd_id);
    let content_hash = content_hash(
        kind,
        trade_date,
        quantity,
        unit_price,
        gross_amount,
        fees_brl,
        "BRL",
        fx_rate,
        notes.as_deref(),
    );

    Ok(ConversionOutcome::Ready(vec![OkxCandidate {
        timestamp_ms,
        sort_tiebreaker: format!("withdrawal:{}", withdrawal.wd_id),
        leg_order: 0,
        key_hash,
        content_hash,
        asset_symbol,
        kind,
        trade_date,
        quantity,
        unit_price,
        gross_amount,
        fees: fees_brl,
        currency: "BRL".to_string(),
        fx_rate,
        notes,
    }]))
}

async fn candidate_from_bill(
    account_id: i64,
    bill: &Bill,
    ptax: &dyn PtaxProvider,
) -> laravel::Result<ConversionOutcome> {
    // Bills de trade (`type == "2"` ou com `tradeId`) já entram via `fills-history`;
    // transferências internas (`type == "1"`) entre trading e funding não alteram o saldo total na OKX.
    if bill.trade_id.as_deref().is_some_and(|id| !id.trim().is_empty()) {
        return Ok(ConversionOutcome::Ignored);
    }
    if matches!(bill.bill_type.trim(), "1" | "2") {
        return Ok(ConversionOutcome::Ignored);
    }

    let Some(timestamp_ms) = parse_ms(&bill.ts) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let Some(trade_date) = date_from_ms(timestamp_ms) else {
        return Ok(ConversionOutcome::Ignored);
    };
    let Some(bal_chg) = parse_decimal(&bill.bal_chg) else {
        return Ok(ConversionOutcome::Ignored);
    };
    if bal_chg.is_zero() {
        return Ok(ConversionOutcome::Ignored);
    }

    let ccy = bill.ccy.trim().to_uppercase();
    if ccy.is_empty() {
        return Ok(ConversionOutcome::Ignored);
    }

    let amount = bal_chg.abs();
    let (asset_symbol, kind, quantity, unit_price, gross_amount, fx_rate) = if ccy == "BRL" {
        (
            None,
            TransactionKind::BalanceAdjustment,
            None,
            None,
            Some(bal_chg.round_dp(8)),
            None,
        )
    } else if is_usd_like(&ccy) {
        let Some(rate) = ptax.usd_brl_on(trade_date).await? else {
            return Ok(ConversionOutcome::Pending(PendingConversion {
                kind: "bill".to_string(),
                external_id: bill.bill_id.clone(),
                inst_id: bill.inst_id.clone(),
                trade_date: trade_date.to_string(),
                currency: ccy,
                reason: "PTAX indisponível para converter bill em BRL".to_string(),
            }));
        };
        if bal_chg > Decimal::ZERO {
            // Rendimentos em unidades do ativo (ex.: Simple Earn) entram como `bonus` ao custo PTAX.
            (
                Some(ccy.clone()),
                TransactionKind::Bonus,
                Some(amount),
                Some(rate.round_dp(8)),
                Some((amount * rate).round_dp(8)),
                Some(rate.round_dp(8)),
            )
        } else {
            (
                Some(ccy.clone()),
                TransactionKind::Fee,
                None,
                None,
                Some((amount * rate).round_dp(8)),
                Some(rate.round_dp(8)),
            )
        }
    } else if bal_chg > Decimal::ZERO {
        // Rendimento em unidades de cripto entra como `bonus` a custo zero até eventual ajuste manual.
        (
            Some(ccy.clone()),
            TransactionKind::Bonus,
            Some(amount),
            None,
            None,
            None,
        )
    } else {
        (Some(ccy.clone()), TransactionKind::Fee, None, None, None, None)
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
        unit_price,
        gross_amount,
        Decimal::ZERO,
        "BRL",
        fx_rate,
        notes.as_deref(),
    );

    Ok(ConversionOutcome::Ready(vec![OkxCandidate {
        timestamp_ms,
        sort_tiebreaker: format!("bill:{}", bill.bill_id),
        leg_order: 0,
        key_hash,
        content_hash,
        asset_symbol,
        kind,
        trade_date,
        quantity,
        unit_price,
        gross_amount,
        fees: Decimal::ZERO,
        currency: "BRL".to_string(),
        fx_rate,
        notes,
    }]))
}

/// Busca somente leitura da conta OKX local (nunca escreve no banco; usada em `GET ?live=true`).
async fn find_existing_account(explicit_id: Option<i64>) -> Result<Option<Account>, OkxSyncError> {
    if let Some(id) = explicit_id {
        let Some(account) = Account::query()
            .filter(Account::id.eq(id) & Account::deleted_at.is_null())
            .first()
            .await?
        else {
            return Err(OkxSyncError::AccountNotFound(id));
        };
        return Ok(Some(account));
    }

    if let Some(institution) = Institution::query()
        .filter(Institution::deleted_at.is_null() & db::raw!("lower(name) = 'okx'"))
        .first()
        .await?
    {
        let account = Account::query()
            .filter(Account::institution_id.eq(institution.id) & Account::deleted_at.is_null())
            .order_by(Account::id)
            .first()
            .await?;
        return Ok(account);
    }

    Ok(None)
}

/// Resolve ou cria a instituição/conta OKX de forma serializada por lock transacional (evita corrida).
async fn resolve_or_create_account(explicit_id: Option<i64>, actor: &str) -> Result<Account, OkxSyncError> {
    if let Some(account) = find_existing_account(explicit_id).await? {
        return Ok(account);
    }

    let account = db::transaction(async |tx| {
        db::query!(tx, "SELECT pg_advisory_xact_lock(hashtext('patrimonio.okx_account'))")
            .statement()
            .await?;
        audit::set_actor(tx, actor, Origin::ImportOkx).await?;

        let institution = match Institution::query()
            .filter(Institution::deleted_at.is_null() & db::raw!("lower(name) = 'okx'"))
            .order_by(Institution::id)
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

        if let Some(existing) = Account::query()
            .filter(Account::institution_id.eq(institution.id) & Account::deleted_at.is_null())
            .order_by(Account::id)
            .first()
            .await?
        {
            return Ok(existing);
        }

        create!(Account {
            institution_id: institution.id,
            name: "OKX",
            currency: "BRL",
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

/// Identidade única de fill na OKX: `instId:tradeId` (pois `tradeId` colide entre instrumentos).
fn fill_external_id(inst_id: &str, fill: &Fill) -> String {
    let trade_id = fill.trade_id.trim();
    if !trade_id.is_empty() {
        return format!("{inst_id}:{trade_id}");
    }
    fill.bill_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(|id| format!("{inst_id}:bill:{id}"))
        .unwrap_or_default()
}

fn fill_timestamp_ms(fill: &Fill) -> Option<i64> {
    fill.fill_time
        .as_deref()
        .and_then(parse_ms)
        .or_else(|| parse_ms(&fill.ts))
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

fn parse_ms(ms_str: &str) -> Option<i64> {
    let trimmed = ms_str.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<i64>().ok()
}

fn date_from_ms(ms: i64) -> Option<Date> {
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
