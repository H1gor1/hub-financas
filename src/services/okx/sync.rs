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
use super::reconcile::{self, ReconcileError, ReconciliationReport, SuggestedAdjustment};
use super::types::{Bill, ConvertTrade, Deposit, FiatOrder, Fill, FundingBill, OkxError, Paginated, Withdrawal};
use crate::audit;
use crate::config::services::Okx;
use crate::jobs::RecalculatePositions;
use crate::models::{
    Account, AccountKind, Asset, AssetClass, Institution, InstitutionKind, Origin, PositionDaily, PriceSource,
    Transaction, TransactionKind,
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
    /// Ajustes automáticos gravados para o razão bater com o saldo real da OKX.
    #[serde(default)]
    pub aligned: Vec<AlignedBalance>,
    pub reconciliation: ReconciliationReport,
}

/// Um ajuste automático (`position_adjustment` ou `balance_adjustment`) criado pela conciliação.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlignedBalance {
    pub currency: String,
    pub okx_total: String,
    pub computed_before: String,
    pub outcome: String,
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
    // Compras pelo OKX Pay / "Comprar cripto", conversões e PIX ficam fora do trading; esses
    // endpoints podem não valer para a conta ou região, então a falha vira aviso.
    let funding_bills_page = optional_source("asset/bills-history", client.funding_bills().await, &mut warnings);
    let converts_page = optional_source("asset/convert/history", client.convert_history().await, &mut warnings);
    let fiat_deposits_page = optional_source(
        "fiat/deposit-order-history",
        client.fiat_deposits().await,
        &mut warnings,
    );
    let fiat_withdrawals_page = optional_source(
        "fiat/withdrawal-order-history",
        client.fiat_withdrawals().await,
        &mut warnings,
    );
    let converts_available = converts_page.is_some();
    let funding_bills_page = funding_bills_page.unwrap_or_else(empty_page);
    let converts_page = converts_page.unwrap_or_else(empty_page);
    let fiat_deposits_page = fiat_deposits_page.unwrap_or_else(empty_page);
    let fiat_withdrawals_page = fiat_withdrawals_page.unwrap_or_else(empty_page);

    for (label, truncated) in [
        ("fills-history", fills_page.truncated),
        ("deposit-history", deposits_page.truncated),
        ("withdrawal-history", withdrawals_page.truncated),
        ("account/bills", recent_bills_page.truncated),
        ("account/bills-archive", archive_bills_page.truncated),
        ("asset/bills-history", funding_bills_page.truncated),
        ("asset/convert/history", converts_page.truncated),
        ("fiat/deposit-order-history", fiat_deposits_page.truncated),
        ("fiat/withdrawal-order-history", fiat_withdrawals_page.truncated),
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

    for fill in &fills {
        collect_outcome(
            candidates_from_fill(account.id, fill, ptax).await?,
            &mut candidates,
            &mut pending_conversion,
            &mut ignored,
        );
    }

    let mut synthetic = Vec::new();
    for trade in &converts_page.items {
        let Some(fill) = fill_from_convert(trade) else {
            ignored += 1;
            continue;
        };
        if already_executed(&fill, &fills) {
            ignored += 1;
            continue;
        }
        synthetic.push(fill.clone());
        collect_outcome(
            candidates_from_fill(account.id, &fill, ptax).await?,
            &mut candidates,
            &mut pending_conversion,
            &mut ignored,
        );
    }

    let (funding_fills, unpaired) = fills_from_funding_bills(&funding_bills_page.items, converts_available);
    for fill in funding_fills {
        // A mesma compra pode vir também como execução no trading ou como conversão.
        if already_executed(&fill, &fills) || already_executed(&fill, &synthetic) {
            ignored += 1;
            continue;
        }
        collect_outcome(
            candidates_from_fill(account.id, &fill, ptax).await?,
            &mut candidates,
            &mut pending_conversion,
            &mut ignored,
        );
    }
    if unpaired > 0 {
        warnings.push(format!(
            "{unpaired} movimento(s) de compra/venda na conta funding (OKX Pay) sem a contrapartida na API; a quantidade é alinhada pelo ajuste automático."
        ));
    }

    for order in &fiat_deposits_page.items {
        let deposits = deposits_page
            .items
            .iter()
            .map(|d| (d.ccy.as_str(), d.amt.as_str(), d.ts.as_str()));
        if fiat_order_already_listed(order, deposits) {
            ignored += 1;
            continue;
        }
        collect_outcome(
            candidate_from_fiat(account.id, order, true),
            &mut candidates,
            &mut pending_conversion,
            &mut ignored,
        );
    }
    for order in &fiat_withdrawals_page.items {
        let withdrawals = withdrawals_page
            .items
            .iter()
            .map(|w| (w.ccy.as_str(), w.amt.as_str(), w.ts.as_str()));
        if fiat_order_already_listed(order, withdrawals) {
            ignored += 1;
            continue;
        }
        collect_outcome(
            candidate_from_fiat(account.id, order, false),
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

    let mut stats = apply_candidates(account.id, candidates, actor).await?;

    // Recalcula de forma síncrona antes da conciliação (mesmo com QUEUE_CONNECTION=redis).
    for asset_id in &stats.touched_assets {
        RecalculatePositions { asset_id: *asset_id }.dispatch_sync().await?;
    }

    let before = reconcile::check(&client, Some(&account)).await?;

    // O que a API não conta (ex.: compra pelo OKX Pay sem histórico) vira um ajuste explícito,
    // para que posição e caixa batam com a OKX. Pendências que se resolvem sozinhas ficam de fora.
    let waiting: BTreeSet<String> = pending_conversion
        .iter()
        .filter(|item| item.kind == "deposit" || item.reason.contains("PTAX"))
        .flat_map(|item| {
            let mut currencies = vec![item.currency.clone()];
            if let Some((base, quote)) = item.inst_id.as_deref().and_then(split_spot_pair) {
                currencies.extend([base, quote]);
            }
            currencies
        })
        .collect();
    let (alignment, aligned) = alignment_candidates(account.id, &before, &waiting, ptax).await?;
    let reconciliation = if alignment.is_empty() {
        before
    } else {
        let extra = apply_candidates(account.id, alignment, actor).await?;
        for asset_id in &extra.touched_assets {
            RecalculatePositions { asset_id: *asset_id }.dispatch_sync().await?;
        }
        stats.touched_assets.extend(extra.touched_assets);
        reconcile::check(&client, Some(&account)).await?
    };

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
        aligned,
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

fn optional_source<T>(
    label: &str,
    result: Result<Paginated<T>, OkxError>,
    warnings: &mut Vec<String>,
) -> Option<Paginated<T>> {
    match result {
        Ok(page) => Some(page),
        Err(error) => {
            let warning = format!("{label} indisponível nesta conta OKX ({error}); seguimos sem esses lançamentos.");
            tracing::warn!(endpoint = label, "{warning}");
            warnings.push(warning);
            None
        }
    }
}

fn empty_page<T>() -> Paginated<T> {
    Paginated {
        items: Vec::new(),
        truncated: false,
    }
}

/// Conversão vira uma execução spot sintética: o mesmo cálculo de BRL, taxas e contrapartidas dos fills.
fn fill_from_convert(trade: &ConvertTrade) -> Option<Fill> {
    if trade.state.trim() != "fullyFilled" || trade.trade_id.trim().is_empty() {
        return None;
    }
    Some(Fill {
        inst_type: None,
        inst_id: trade.inst_id.trim().to_uppercase(),
        trade_id: format!("convert:{}", trade.trade_id.trim()),
        ord_id: None,
        bill_id: None,
        side: trade.side.clone(),
        fill_px: trade.fill_px.clone(),
        fill_sz: trade.fill_base_sz.clone(),
        fee: String::new(),
        fee_ccy: String::new(),
        fill_time: Some(trade.ts.clone()),
        ts: trade.ts.clone(),
    })
}

/// Tipos da conta funding que são uma compra ou venda: `[Fiat] Fulfill an order` (117), `Buy` (200)
/// e `[Convert] Buy/Sell Crypto/Fiat` (272/273, só quando o histórico de conversões não veio).
fn is_funding_trade(bill_type: &str, converts_available: bool) -> bool {
    matches!(bill_type, "117" | "200") || (!converts_available && matches!(bill_type, "272" | "273"))
}

/// Junta os dois lados de uma compra feita na conta funding (mesmo tipo e instante): o que saiu
/// em BRL/dólar e o cripto que entrou. Devolve as execuções sintéticas e quantos movimentos ficaram sem par.
fn fills_from_funding_bills(bills: &[FundingBill], converts_available: bool) -> (Vec<Fill>, usize) {
    let mut groups: std::collections::BTreeMap<(String, String), Vec<&FundingBill>> = Default::default();
    for bill in bills {
        let bill_type = bill.bill_type.trim();
        if is_funding_trade(bill_type, converts_available) && parse_decimal(&bill.bal_chg).is_some_and(|v| !v.is_zero())
        {
            groups
                .entry((bill_type.to_string(), bill.ts.trim().to_string()))
                .or_default()
                .push(bill);
        }
    }

    let mut fills = Vec::new();
    let mut unpaired = 0;
    for ((_, ts), legs) in groups {
        let is_quote = |bill: &&&FundingBill| {
            let ccy = bill.ccy.trim().to_uppercase();
            ccy == "BRL" || is_usd_like(&ccy)
        };
        let quotes: Vec<_> = legs.iter().filter(is_quote).collect();
        let bases: Vec<_> = legs.iter().filter(|bill| !is_quote(bill)).collect();
        let pair = match (quotes.as_slice(), bases.as_slice()) {
            ([quote], [base]) => {
                let quote_chg = parse_decimal(&quote.bal_chg).unwrap_or_default();
                let base_chg = parse_decimal(&base.bal_chg).unwrap_or_default();
                (quote_chg.is_sign_negative() != base_chg.is_sign_negative())
                    .then_some((quote, base, quote_chg, base_chg))
            }
            _ => None,
        };
        let Some((quote, base, quote_chg, base_chg)) = pair else {
            unpaired += legs.len();
            continue;
        };
        let size = base_chg.abs();
        fills.push(Fill {
            inst_type: None,
            inst_id: format!("{}-{}", base.ccy.trim().to_uppercase(), quote.ccy.trim().to_uppercase()),
            trade_id: format!("funding:{}", base.bill_id.trim()),
            ord_id: None,
            bill_id: None,
            side: if base_chg > Decimal::ZERO { "buy" } else { "sell" }.to_string(),
            fill_px: (quote_chg.abs() / size).round_dp(12).normalize().to_string(),
            fill_sz: size.normalize().to_string(),
            fee: String::new(),
            fee_ccy: String::new(),
            fill_time: Some(ts.clone()),
            ts,
        });
    }
    (fills, unpaired)
}

/// Uma execução sintética (conversão ou compra na funding) que já veio por outra fonte: mesmo
/// ativo, lado e quantidade (numa execução ou na soma das parciais) em até 2 minutos.
fn already_executed(candidate: &Fill, known: &[Fill]) -> bool {
    const WINDOW_MS: i64 = 120_000;
    let base = |fill: &Fill| split_spot_pair(&fill.inst_id).map(|(base, _)| base);
    let (Some(ccy), Some(size), Some(ts)) = (
        base(candidate),
        parse_decimal(&candidate.fill_sz),
        fill_timestamp_ms(candidate),
    ) else {
        return false;
    };
    let nearby: Vec<Decimal> = known
        .iter()
        .filter(|fill| {
            base(fill).as_deref() == Some(ccy.as_str())
                && fill.side.trim().eq_ignore_ascii_case(candidate.side.trim())
                && fill_timestamp_ms(fill).is_some_and(|other| (other - ts).abs() <= WINDOW_MS)
        })
        .filter_map(|fill| parse_decimal(&fill.fill_sz))
        .collect();
    nearby.contains(&size) || (!nearby.is_empty() && nearby.iter().copied().sum::<Decimal>() == size)
}

/// O mesmo PIX pode aparecer também no histórico de depósitos ou saques da conta funding.
/// `listed` traz moeda, valor e instante (ms) de cada item desse histórico.
fn fiat_order_already_listed<'a>(
    order: &FiatOrder,
    mut listed: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> bool {
    let (Some(amount), Some(created)) = (parse_decimal(&order.amt), parse_ms(&order.c_time)) else {
        return false;
    };
    listed.any(|(ccy, amt, ts)| {
        ccy.trim().eq_ignore_ascii_case(order.ccy.trim())
            && parse_decimal(amt) == Some(amount)
            && parse_ms(ts).is_some_and(|ts| (ts - created).abs() <= 86_400_000)
    })
}

fn candidate_from_fiat(account_id: i64, order: &FiatOrder, deposit: bool) -> ConversionOutcome {
    if order.state.trim() != "completed" {
        return ConversionOutcome::Ignored;
    }
    let (Some(timestamp_ms), Some(amount)) = (parse_ms(&order.c_time), parse_positive_decimal(&order.amt)) else {
        return ConversionOutcome::Ignored;
    };
    let Some(trade_date) = date_from_ms(timestamp_ms) else {
        return ConversionOutcome::Ignored;
    };
    let ccy = order.ccy.trim().to_uppercase();
    let label = if deposit { "fiat_deposit" } else { "fiat_withdrawal" };
    if ccy != "BRL" {
        return ConversionOutcome::Pending(PendingConversion {
            kind: label.to_string(),
            external_id: order.ord_id.clone(),
            inst_id: None,
            trade_date: trade_date.to_string(),
            currency: ccy,
            reason: "ordem fiduciária fora de BRL".to_string(),
        });
    }
    let fee = order
        .fee
        .as_deref()
        .and_then(parse_decimal)
        .map(|fee| fee.abs())
        .unwrap_or_default();
    let (kind, gross, fees, notes) = if deposit {
        (
            TransactionKind::Contribution,
            amount,
            Decimal::ZERO,
            format!("OKX depósito PIX/fiat BRL #{}", order.ord_id),
        )
    } else {
        (
            TransactionKind::Withdrawal,
            amount + fee,
            fee,
            format!("OKX saque PIX/fiat BRL #{}", order.ord_id),
        )
    };
    let notes = Some(notes);
    let content_hash = content_hash(
        kind,
        trade_date,
        None,
        None,
        Some(gross),
        fees,
        "BRL",
        None,
        notes.as_deref(),
    );
    ConversionOutcome::Ready(vec![OkxCandidate {
        timestamp_ms,
        sort_tiebreaker: format!("{label}:{}", order.ord_id),
        leg_order: 0,
        key_hash: okx_key_hash(account_id, label, &order.ord_id),
        content_hash,
        asset_symbol: None,
        kind,
        trade_date,
        quantity: None,
        unit_price: None,
        gross_amount: Some(gross.round_dp(8)),
        fees,
        currency: "BRL".to_string(),
        fx_rate: None,
        notes,
    }])
}

/// Ajustes que levam o razão ao saldo da OKX. A chave inclui o alvo e o calculado: sync repetido
/// com o mesmo saldo não duplica, um ajuste apagado à mão não volta enquanto nada mudar, e um
/// histórico que chega depois do ajuste (gravado após ele no mesmo dia) ganha um ajuste novo.
async fn alignment_candidates(
    account_id: i64,
    report: &ReconciliationReport,
    waiting: &BTreeSet<String>,
    ptax: &dyn PtaxProvider,
) -> laravel::Result<(Vec<OkxCandidate>, Vec<AlignedBalance>)> {
    let now_ms = laravel::now().timestamp().as_millisecond();
    let today = crate::services::quotes::local_date(laravel::now().timestamp())?;
    let prices = crate::services::portfolio::latest_prices().await?;

    let mut candidates = Vec::new();
    let mut aligned = Vec::new();
    for item in report.currencies.iter().filter(|item| !item.matches) {
        if waiting.contains(&item.currency) {
            continue;
        }
        let computed = parse_decimal(&item.computed_quantity).unwrap_or_default();
        let target = parse_decimal(&item.okx.total).unwrap_or_default();
        let breakdown = format!(
            "trading {} + funding {} + earn {}",
            item.okx.trading, item.okx.funding, item.okx.savings
        );
        let (kind, asset_symbol, quantity, unit_price, gross, external, notes, outcome) = match &item.suggestion {
            Some(SuggestedAdjustment::BalanceAdjustment { delta }) => {
                let Some(delta) = parse_decimal(delta) else { continue };
                (
                    TransactionKind::BalanceAdjustment,
                    None,
                    None,
                    None,
                    Some(delta.round_dp(8)),
                    format!("{}:{target}:{delta}", item.currency),
                    format!(
                        "Ajuste automático: saldo {} alinhado à OKX ({breakdown}); calculado era {computed}",
                        item.currency
                    ),
                    format!("balance_adjustment {delta}"),
                )
            }
            Some(SuggestedAdjustment::PositionAdjustment { .. }) => {
                let asset = find_existing_asset(&item.currency).await?;
                let avg = match &asset {
                    Some(asset) => current_avg_price(asset.id).await?,
                    None => None,
                };
                let market = asset
                    .as_ref()
                    .and_then(|asset| prices.get(&asset.id))
                    .and_then(|(price, _)| price.to_string().parse::<Decimal>().ok());
                let usd = if is_usd_like(&item.currency) {
                    ptax.usd_brl_on(today).await?
                } else {
                    None
                };
                let price = estimated_cost(computed, target, avg, market.or(usd));
                (
                    TransactionKind::PositionAdjustment,
                    Some(item.currency.clone()),
                    Some(target),
                    Some(price.round_dp(8)),
                    Some((target * price).round_dp(8)),
                    format!("{}:{target}:{computed}", item.currency),
                    format!(
                        "Ajuste automático: posição alinhada à OKX ({breakdown}); calculado era {computed}. Custo estimado, sem histórico na API"
                    ),
                    format!("position_adjustment {target}"),
                )
            }
            None => continue,
        };
        let notes = Some(notes);
        let content_hash = content_hash(
            kind,
            today,
            quantity,
            unit_price,
            gross,
            Decimal::ZERO,
            "BRL",
            None,
            notes.as_deref(),
        );
        candidates.push(OkxCandidate {
            timestamp_ms: now_ms,
            sort_tiebreaker: format!("align:{external}"),
            leg_order: 0,
            key_hash: okx_key_hash(account_id, "align", &external),
            content_hash,
            asset_symbol,
            kind,
            trade_date: today,
            quantity,
            unit_price,
            gross_amount: gross,
            fees: Decimal::ZERO,
            currency: "BRL".to_string(),
            fx_rate: None,
            notes,
        });
        aligned.push(AlignedBalance {
            currency: item.currency.clone(),
            okx_total: item.okx.total.clone(),
            computed_before: item.computed_quantity.clone(),
            outcome,
        });
    }
    Ok((candidates, aligned))
}

/// Preço médio do que entra pelo ajuste: o que já havia fica ao PM atual e a diferença ao
/// preço de mercado (o custo real da compra fora da API é desconhecido).
fn estimated_cost(computed: Decimal, target: Decimal, avg: Option<Decimal>, market: Option<Decimal>) -> Decimal {
    let avg = avg.filter(|price| *price > Decimal::ZERO);
    let market = market.filter(|price| *price > Decimal::ZERO);
    let delta = target - computed;
    match (avg, market) {
        _ if target <= Decimal::ZERO => avg.or(market).unwrap_or_default(),
        (Some(avg), Some(market)) if delta > Decimal::ZERO && computed > Decimal::ZERO => {
            (computed * avg + delta * market) / target
        }
        (Some(avg), _) => avg,
        (None, Some(market)) => market,
        (None, None) => Decimal::ZERO,
    }
}

async fn find_existing_asset(symbol: &str) -> laravel::Result<Option<Asset>> {
    let symbol = symbol.trim().to_uppercase();
    Asset::query()
        .filter(db::raw!("upper(symbol) = {symbol}") & Asset::deleted_at.is_null())
        .first()
        .await
}

async fn current_avg_price(asset_id: i64) -> laravel::Result<Option<Decimal>> {
    let position = PositionDaily::query()
        .filter(PositionDaily::asset_id.eq(asset_id) & PositionDaily::account_id.is_null())
        .order_by(PositionDaily::on_date.desc())
        .first()
        .await?;
    Ok(position.and_then(|position| position.avg_price.to_string().parse::<Decimal>().ok()))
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
