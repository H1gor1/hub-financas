//! Sincronização idempotente dos itens Pluggy para `accounts`, `credit_card_statements`,
//! `bank_movements` (com `source = pluggy`) e `statement_balance_checks`, sem duplicar
//! movimentações que já foram importadas de arquivos OFX/CSV/PDF.

use std::collections::{BTreeSet, HashMap, HashSet};

use importers::statements::classify::{classify_bank, classify_card, clean_description, extract_installment};
use laravel::db;
use laravel::model::{create, update};
use laravel::numeric::Decimal as FrameworkDecimal;
use laravel::time::civil::Date;
use providers::ProviderError;
use providers::pluggy::{
    Account as PluggyAccount, AccountType, Bill as PluggyBill, Client as PluggyClient, Investment as PluggyInvestment,
    Snapshot, Status as PluggyStatus, Transaction as PluggyTransaction, Transport, imported_entry,
};
use rust_decimal::Decimal;
use serde::Serialize;

use super::matching::{
    PluggyCandidate, account_display_name, canonical_institution_key, detect_institution, find_cross_source_match,
    find_pending_upgrade_match, find_unique_date_amount_match, institution_display_name, is_aggregator_name,
    is_reserve_mirror_credit, is_yield_tx, match_local_account, multi_yield_timestamps, pluggy_account_kind,
    signed_pluggy_balance,
};
use crate::audit;
use crate::config::services::Pluggy;
use crate::models::{
    Account, AccountKind, BankMovement, BankMovementKind, CreditCardStatement, Institution, InstitutionKind,
    MovementSource, MovementStatus, Origin, PluggyItem, StatementBalanceCheck,
};
use crate::services::statements::confirm::{account_balance_until, recompute_statement_total};
use crate::services::statements::transfers::{self, PairingReport};
use crate::services::statements::{
    dedupe_key_for_account, derive_card_cycle_month, find_movement_by_dedupe_key, find_movement_by_pluggy_tx_id,
    get_owner_name, is_definitely_internal, lock_statement_imports, map_movement_kind, sha256_hex, to_framework_date,
    to_framework_decimal, to_rust_decimal,
};

/// Categoria dos rendimentos de um lote multi-rendimento (conta + cofrinhos no mesmo instante)
/// ainda sem arquivo para dizer qual deles é o da conta.
pub const RESERVE_YIELD_BATCH: &str = "reserve_yield_batch";

#[derive(Debug, Default, Clone, Serialize)]
pub struct PluggySyncReport {
    pub items_synced: usize,
    pub accounts_synced: usize,
    pub reserve_accounts_synced: usize,
    pub bills_synced: usize,
    pub inserted: usize,
    pub updated: usize,
    pub matched_existing: usize,
    pub skipped_deleted: usize,
    pub skipped_reserve_leaks: usize,
    pub pending_count: usize,
    pub stale_pending_removed: usize,
    pub pairing: PairingReport,
    pub warnings: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum PluggySyncError {
    #[error("Pluggy não configurado")]
    NotConfigured,
    #[error("item Pluggy não cadastrado: {0}")]
    ItemNotFound(String),
    #[error("erro na API Pluggy: {0}")]
    Provider(#[from] ProviderError),
    #[error("{0}")]
    App(laravel::Error),
}

impl From<laravel::Error> for PluggySyncError {
    fn from(error: laravel::Error) -> Self {
        Self::App(error)
    }
}

struct CollectedItem {
    item_id: String,
    institution: String,
    status: Option<String>,
    last_sync: Option<laravel::time::Timestamp>,
    accounts: Vec<CollectedAccount>,
    investments: Vec<PluggyInvestment>,
}

struct CollectedAccount {
    account: PluggyAccount,
    bills: Vec<PluggyBill>,
    transactions: Vec<PluggyTransaction>,
}

struct PreparedTx {
    tx_index: usize,
    raw_timestamp: laravel::time::Timestamp,
    is_yield: bool,
    external_id: String,
    provider_id: Option<String>,
    status: MovementStatus,
    kind: BankMovementKind,
    posted_on: Date,
    amount: Decimal,
    currency: String,
    original_amount: Option<FrameworkDecimal>,
    original_currency: Option<String>,
    raw_desc: String,
    desc_norm: String,
    category: Option<String>,
    installment_number: Option<i16>,
    installment_total: Option<i16>,
    is_internal: bool,
    counterparty: Option<String>,
    statement_id: Option<i64>,
    cycle_month: Option<String>,
    dedupe_key: String,
    content_hash: String,
}

impl PreparedTx {
    fn as_candidate(&self) -> PluggyCandidate<'_> {
        PluggyCandidate {
            external_id: &self.external_id,
            provider_id: self.provider_id.as_deref(),
            posted_on: self.posted_on,
            amount: self.amount,
            kind: self.kind,
            description_original: &self.raw_desc,
            description_normalized: &self.desc_norm,
            counterparty: self.counterparty.as_deref(),
            installment_number: self.installment_number,
            installment_total: self.installment_total,
            cycle_month: self.cycle_month.as_deref(),
            is_internal_transfer: self.is_internal,
        }
    }
}

/// Coleta os itens cadastrados (ou um item específico) na API Pluggy e persiste no banco local.
pub async fn run(
    config: &Pluggy,
    only_item_id: Option<&str>,
    actor: &str,
) -> Result<PluggySyncReport, PluggySyncError> {
    let mut client = super::client(config).ok_or(PluggySyncError::NotConfigured)?;
    run_with_client(&mut client, only_item_id, actor).await
}

pub async fn run_with_client<T: Transport>(
    client: &mut PluggyClient<T>,
    only_item_id: Option<&str>,
    actor: &str,
) -> Result<PluggySyncReport, PluggySyncError> {
    let items = match only_item_id {
        Some(id) => {
            let found = PluggyItem::query()
                .filter(PluggyItem::item_id.eq(id))
                .first()
                .await?
                .ok_or_else(|| PluggySyncError::ItemNotFound(id.to_string()))?;
            vec![found]
        }
        None => PluggyItem::query().order_by(PluggyItem::id).get().await?,
    };

    if items.is_empty() {
        return Ok(PluggySyncReport::default());
    }

    // Coleta sequencial da API Pluggy antes de abrir transação no PostgreSQL.
    let mut collected = Vec::with_capacity(items.len());
    for stored in items {
        let remote = client.item(&stored.item_id).await?;
        let remote_accounts = client.accounts(&stored.item_id).await?;
        let institution = item_institution(
            &remote_accounts.iter().collect::<Vec<_>>(),
            remote.connector.as_ref().map(|c| c.name.as_str()),
            &stored.institution,
        );
        let needs_investments = remote_accounts.iter().any(|acc| {
            acc.kind == AccountType::Bank
                && acc
                    .bank_data
                    .as_ref()
                    .is_some_and(|b| b.has_reserved_balance == Some(true) && b.reserved_balances.is_empty())
        });

        let mut accounts = Vec::with_capacity(remote_accounts.len());
        for account in remote_accounts {
            let bills = if account.kind == AccountType::Credit {
                client.bills(&account.id).await?
            } else {
                Vec::new()
            };
            let transactions = client.transactions(&account.id).await?;
            accounts.push(CollectedAccount {
                account,
                bills,
                transactions,
            });
        }

        let investments = if needs_investments {
            client.investments(&stored.item_id).await?
        } else {
            Vec::new()
        };

        collected.push(CollectedItem {
            item_id: stored.item_id,
            institution,
            status: Some(remote.status),
            last_sync: remote.last_updated_at,
            accounts,
            investments,
        });
    }

    persist_collected(&collected, actor).await
}

/// Sincroniza a partir de um dump offline (`pluggy:dump`) usando exatamente o mesmo pipeline
/// de persistência, dedupe, saldo inicial e reservas da sincronização online.
pub async fn run_from_snapshots(snapshots: &[Snapshot], actor: &str) -> Result<PluggySyncReport, PluggySyncError> {
    if snapshots.is_empty() {
        return Ok(PluggySyncReport::default());
    }

    let stored_items: HashMap<String, String> = PluggyItem::query()
        .get()
        .await?
        .into_iter()
        .map(|i| (i.item_id, i.institution))
        .collect();

    let mut collected = Vec::with_capacity(snapshots.len());
    let mut parse_warnings = Vec::new();

    for snap in snapshots {
        let mut accounts = Vec::with_capacity(snap.accounts.len());

        for acc_snap in &snap.accounts {
            let account: PluggyAccount = match serde_json::from_str(acc_snap.account.get()) {
                Ok(a) => a,
                Err(err) => {
                    parse_warnings.push(format!("Item {}: conta inválida no dump ({err})", snap.item_id));
                    continue;
                }
            };
            let bills: Vec<PluggyBill> = acc_snap
                .bills
                .iter()
                .filter_map(|raw| serde_json::from_str::<PluggyBill>(raw.get()).ok())
                .collect();
            let mut transactions = Vec::with_capacity(acc_snap.transactions.len());
            for raw_tx in &acc_snap.transactions {
                match serde_json::from_str::<PluggyTransaction>(raw_tx.get()) {
                    Ok(t) => transactions.push(t),
                    Err(err) => {
                        parse_warnings.push(format!("Conta {}: transação inválida no dump ({err})", account.name))
                    }
                }
            }
            accounts.push(CollectedAccount {
                account,
                bills,
                transactions,
            });
        }

        let investments: Vec<PluggyInvestment> = snap
            .investments
            .iter()
            .filter_map(|raw| serde_json::from_str::<PluggyInvestment>(raw.get()).ok())
            .collect();

        let institution = item_institution(
            &accounts.iter().map(|bundle| &bundle.account).collect::<Vec<_>>(),
            None,
            stored_items.get(&snap.item_id).map_or("", String::as_str),
        );

        collected.push(CollectedItem {
            item_id: snap.item_id.clone(),
            institution,
            status: None,
            last_sync: None,
            accounts,
            investments,
        });
    }

    let mut report = persist_collected(&collected, actor).await?;
    report.warnings.extend(parse_warnings);
    Ok(report)
}

/// Banco real do item. Com o conector "Meu Pluggy" o `connector.name` não diz qual é o banco,
/// então o código COMPE e os nomes das contas vêm antes dele.
fn item_institution(accounts: &[&PluggyAccount], connector: Option<&str>, stored: &str) -> String {
    let named = |name: &str| {
        institution_display_name(name)
            .map(str::to_string)
            .unwrap_or_else(|| name.trim().to_string())
    };
    detect_institution(accounts)
        .or_else(|| connector.filter(|name| !is_aggregator_name(name)).map(named))
        .or_else(|| (!is_aggregator_name(stored)).then(|| named(stored)))
        .or_else(|| {
            accounts
                .iter()
                .find(|account| account.kind == AccountType::Bank && !account.name.trim().is_empty())
                .map(|account| account.name.trim().to_string())
        })
        .unwrap_or_else(|| "Pluggy".to_string())
}

async fn persist_collected(collected: &[CollectedItem], actor: &str) -> Result<PluggySyncReport, PluggySyncError> {
    let owner_name = get_owner_name().await?;
    let today = laravel::now()
        .in_tz("America/Sao_Paulo")
        .map_err(laravel::Error::from)?
        .date();

    let mut report = PluggySyncReport::default();

    let pairing = db::transaction(async |tx| {
        lock_statement_imports(tx).await?;
        audit::set_actor(tx, actor, Origin::ImportPluggy).await?;

        let mut touched_statements: BTreeSet<i64> = BTreeSet::new();

        for item in collected {
            let inst = &item.institution;
            let id = &item.item_id;
            if let Some(status) = item.status.as_deref() {
                let sync = item.last_sync;
                db::query!(
                    tx,
                    "UPDATE pluggy_items SET institution = {inst}, status = {status}, last_sync = {sync} WHERE item_id = {id}"
                )
                .statement()
                .await?;
            } else {
                db::query!(tx, "UPDATE pluggy_items SET institution = {inst} WHERE item_id = {id}")
                    .statement()
                    .await?;
            }

            report.items_synced += 1;

            for acc_bundle in &item.accounts {
                let account = resolve_or_create_pluggy_account(&acc_bundle.account, &item.institution).await?;
                report.accounts_synced += 1;

                // Upsert de faturas (cartões) e preenchimento de closing_day/due_day na conta
                let mut bill_to_stmt: HashMap<String, (i64, String)> = HashMap::new();
                let mut account = account;
                if account.kind == AccountKind::CreditCard {
                    let mut inferred_closing: Option<i16> = None;
                    let mut inferred_due: Option<i16> = None;
                    for bill in &acc_bundle.bills {
                        if inferred_due.is_none()
                            && let Ok(z) = bill.due_date.in_tz("America/Sao_Paulo")
                        {
                            inferred_due = Some(i16::from(z.date().day()));
                        }
                        if inferred_closing.is_none()
                            && let Some(cd) = bill.bill_closing_date
                            && let Ok(z) = cd.in_tz("America/Sao_Paulo")
                        {
                            inferred_closing = Some(i16::from(z.date().day()));
                        }
                        let stmt = upsert_pluggy_bill(account.id, bill, &account.currency).await?;
                        bill_to_stmt.insert(bill.id.clone(), (stmt.id, stmt.cycle_month.clone()));
                        touched_statements.insert(stmt.id);
                        report.bills_synced += 1;
                    }
                    if (account.closing_day.is_none() && inferred_closing.is_some())
                        || (account.due_day.is_none() && inferred_due.is_some())
                    {
                        let next_close = account.closing_day.or(inferred_closing);
                        let next_due = account.due_day.or(inferred_due);
                        update!(account {
                            closing_day: next_close,
                            due_day: next_due,
                        })
                        .await?;
                    }
                }

                // Carrega lançamentos liquidados já existentes na conta (tanto `file` quanto `pluggy`,
                // exceto saldo inicial) para evitar duplicação cruzada E reconexões Pluggy com IDs novos.
                let opening_key = dedupe_key_for_account(account.id, "opening_balance");
                let existing_posted = BankMovement::query()
                    .filter(
                        BankMovement::account_id.eq(account.id)
                            & BankMovement::status.eq(MovementStatus::Posted)
                            & BankMovement::deleted_at.is_null()
                            & BankMovement::dedupe_key.ne(&opening_key),
                    )
                    .order_by(BankMovement::posted_on)
                    .order_by(BankMovement::id)
                    .get()
                    .await?;

                // Carrega pendentes anteriores do Pluggy nesta conta para promover PENDING -> POSTED sem duplicar.
                let existing_pending = BankMovement::query()
                    .filter(
                        BankMovement::account_id.eq(account.id)
                            & BankMovement::source.eq(MovementSource::Pluggy)
                            & BankMovement::status.eq(MovementStatus::Pending)
                            & BankMovement::deleted_at.is_null(),
                    )
                    .order_by(BankMovement::posted_on)
                    .order_by(BankMovement::id)
                    .get()
                    .await?;

                let statement_cycles: HashMap<i64, String> = CreditCardStatement::query()
                    .filter(
                        CreditCardStatement::account_id.eq(account.id)
                            & CreditCardStatement::deleted_at.is_null(),
                    )
                    .get()
                    .await?
                    .into_iter()
                    .map(|s| (s.id, s.cycle_month))
                    .collect();

                let has_reserved_balance = acc_bundle
                    .account
                    .bank_data
                    .as_ref()
                    .and_then(|b| b.has_reserved_balance)
                    .unwrap_or(false);
                let multi_yield_ts = multi_yield_timestamps(&acc_bundle.transactions, has_reserved_balance);

                // Prepara todas as transações válidas, descartando espelhos de cofrinho vazados na conta corrente.
                let mut prepared = Vec::with_capacity(acc_bundle.transactions.len());
                for (tx_index, tx_item) in acc_bundle.transactions.iter().enumerate() {
                    if is_reserve_mirror_credit(tx_item, &acc_bundle.transactions, has_reserved_balance) {
                        report.skipped_reserve_leaks += 1;
                        continue;
                    }

                    let entry = match imported_entry(&acc_bundle.account, tx_item) {
                        Ok(e) => e,
                        Err(err) => {
                            report.warnings.push(format!(
                                "Conta {} tx {}: ignorada ({err})",
                                account.name, tx_item.id
                            ));
                            continue;
                        }
                    };

                    let status = match entry.status {
                        Some(PluggyStatus::Pending) => {
                            report.pending_count += 1;
                            MovementStatus::Pending
                        }
                        _ => MovementStatus::Posted,
                    };

                    let raw_desc = tx_item
                        .description_raw
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(&tx_item.description);

                    let payment_counterparty = extract_payment_counterparty(tx_item, entry.amount);
                    let installment = match (entry.installment_number, entry.total_installments) {
                        (Some(n), Some(t)) if n >= 1 && t >= n && t <= 120 => Some((n as i16, t as i16)),
                        _ => extract_installment(raw_desc).or_else(|| extract_installment(&tx_item.description)),
                    };

                    let cls = if acc_bundle.account.kind == AccountType::Credit {
                        classify_card(raw_desc, entry.amount, None, installment)
                    } else {
                        classify_bank(raw_desc, entry.amount, payment_counterparty.as_deref())
                    };

                    let is_internal = is_definitely_internal(
                        cls.transfer_candidate,
                        cls.counterparty.as_deref(),
                        owner_name.as_deref(),
                    );
                    let mut kind = map_movement_kind(cls.kind);
                    if is_internal && matches!(kind, BankMovementKind::Income | BankMovementKind::Expense) {
                        kind = if entry.amount.is_sign_negative() {
                            BankMovementKind::TransferOut
                        } else {
                            BankMovementKind::TransferIn
                        };
                    }

                    let posted_on = to_framework_date(entry.date)?;
                    let (statement_id, cycle_month) = if account.kind == AccountKind::CreditCard {
                        if let Some(bill_id) = entry.bill_id.as_deref()
                            && let Some((sid, cm)) = bill_to_stmt.get(bill_id)
                        {
                            (Some(*sid), Some(cm.clone()))
                        } else if status == MovementStatus::Posted {
                            let cm = derive_card_cycle_month(posted_on, account.closing_day, account.due_day);
                            let stmt = upsert_simple_pluggy_statement(account.id, &cm, &account.currency).await?;
                            touched_statements.insert(stmt.id);
                            (Some(stmt.id), Some(cm))
                        } else {
                            // Pendentes sem `billId` ainda pertencem à fatura aberta ou ciclos futuros;
                            // não criam faturas fechadas artificiais antes da liquidação.
                            (
                                None,
                                Some(derive_card_cycle_month(posted_on, account.closing_day, account.due_day)),
                            )
                        }
                    } else {
                        (None, None)
                    };

                    let dedupe_seed = format!("pluggy:{}", entry.external_id);
                    let dedupe_key = dedupe_key_for_account(account.id, &dedupe_seed);
                    let desc_norm = clean_description(&tx_item.description);
                    let content_hash = sha256_hex(
                        format!(
                            "{dedupe_key}|{}|{}|{:?}|{:?}",
                            entry.amount.normalize(),
                            desc_norm,
                            status,
                            statement_id
                        )
                        .as_bytes(),
                    );
                    let (original_amount, original_currency) =
                        if tx_item.currency_code != acc_bundle.account.currency_code {
                            (
                                Some(to_framework_decimal(tx_item.amount.abs())),
                                Some(tx_item.currency_code.clone()),
                            )
                        } else {
                            (None, None)
                        };

                    prepared.push(PreparedTx {
                        tx_index,
                        raw_timestamp: tx_item.date,
                        is_yield: is_yield_tx(tx_item),
                        external_id: entry.external_id,
                        provider_id: tx_item.provider_id.clone(),
                        status,
                        kind,
                        posted_on,
                        amount: entry.amount.normalize(),
                        currency: entry.currency,
                        original_amount,
                        original_currency,
                        raw_desc: raw_desc.to_string(),
                        desc_norm,
                        category: cls.category,
                        installment_number: cls.installment_number,
                        installment_total: cls.installment_total,
                        is_internal,
                        counterparty: cls.counterparty,
                        statement_id,
                        cycle_month,
                        dedupe_key,
                        content_hash,
                    });
                }

                // Ordena para que `Posted` tenha prioridade sobre `Pending` no casamento contra arquivos.
                prepared.sort_by_key(|p| (p.status == MovementStatus::Pending, p.tx_index));

                let mut matched_file_ids: HashSet<i64> = HashSet::new();
                let mut handled_indices: HashSet<usize> = HashSet::new();
                let mut matched_yield_ts: HashSet<laravel::time::Timestamp> = HashSet::new();
                let mut kept_pending_ids: HashSet<i64> = HashSet::new();
                let mut upgraded_pending_ids: HashSet<i64> = HashSet::new();
                let mut batch_yield_rows: Vec<(laravel::time::Timestamp, BankMovement)> = Vec::new();

                // Passo A: Já existe por `pluggy_transaction_id` / `dedupe_key` OU casa fortemente contra lançamento existente.
                for (idx, p) in prepared.iter().enumerate() {
                    let existing_by_id = match find_movement_by_pluggy_tx_id(account.id, &p.external_id).await? {
                        Some(found) => Some(found),
                        None => find_movement_by_dedupe_key(&p.dedupe_key).await?,
                    };
                    if let Some(existing) = existing_by_id {
                        handled_indices.insert(idx);
                        matched_file_ids.insert(existing.id);
                        if existing.deleted_at.is_some() {
                            report.skipped_deleted += 1;
                            continue;
                        }
                        if existing.source == MovementSource::File {
                            if p.is_yield && multi_yield_ts.contains(&p.raw_timestamp) {
                                matched_yield_ts.insert(p.raw_timestamp);
                            }
                            let cand = p.as_candidate();
                            enrich_file_movement(existing, &cand, p.statement_id).await?;
                            report.matched_existing += 1;
                            continue;
                        }
                        if p.is_yield && multi_yield_ts.contains(&p.raw_timestamp) {
                            batch_yield_rows.push((p.raw_timestamp, existing.clone()));
                        }
                        if existing.status == MovementStatus::Pending && p.status == MovementStatus::Pending {
                            kept_pending_ids.insert(existing.id);
                        } else if existing.status == MovementStatus::Pending && p.status == MovementStatus::Posted {
                            upgraded_pending_ids.insert(existing.id);
                        }
                        let changed = update_existing_pluggy_movement(existing, p, &mut touched_statements).await?;
                        if changed {
                            report.updated += 1;
                        }
                        continue;
                    }

                    let cand = p.as_candidate();
                    if let Some((matched, _reason)) =
                        find_cross_source_match(&cand, &existing_posted, &statement_cycles, &matched_file_ids)
                    {
                        handled_indices.insert(idx);
                        matched_file_ids.insert(matched.id);
                        if p.is_yield && multi_yield_ts.contains(&p.raw_timestamp) {
                            matched_yield_ts.insert(p.raw_timestamp);
                        }
                        enrich_file_movement(matched.clone(), &cand, p.statement_id).await?;
                        report.matched_existing += 1;
                    }
                }

                // Passo B: Fallback de data+valor exatos e únicos (resolve divergências puras de descrição
                // como "Pagamento Fatura" do Inter e razão social × nome fantasia do Nubank).
                let mut unmatched_posted_counts: HashMap<(Date, Decimal), usize> = HashMap::new();
                for (idx, p) in prepared.iter().enumerate() {
                    if handled_indices.contains(&idx) || p.status != MovementStatus::Posted {
                        continue;
                    }
                    *unmatched_posted_counts
                        .entry((p.posted_on, p.amount.round_dp(2).normalize()))
                        .or_default() += 1;
                }

                for (idx, p) in prepared.iter().enumerate() {
                    if handled_indices.contains(&idx) || p.status != MovementStatus::Posted {
                        continue;
                    }
                    let count = unmatched_posted_counts
                        .get(&(p.posted_on, p.amount.round_dp(2).normalize()))
                        .copied()
                        .unwrap_or(0);
                    let cand = p.as_candidate();
                    if let Some((matched, _reason)) =
                        find_unique_date_amount_match(&cand, count, &existing_posted, &matched_file_ids)
                    {
                        handled_indices.insert(idx);
                        matched_file_ids.insert(matched.id);
                        if p.is_yield && multi_yield_ts.contains(&p.raw_timestamp) {
                            matched_yield_ts.insert(p.raw_timestamp);
                        }
                        enrich_file_movement(matched.clone(), &cand, p.statement_id).await?;
                        report.matched_existing += 1;
                    }
                }

                // Passo C: Restantes são novos do Pluggy — filtra rendimentos de cofrinho vazados,
                // promove pendentes anteriores (`PENDING -> POSTED` com novo ID) ou insere.
                // Rendimentos de um lote que já casou com o arquivo, gravados antes por um sync sem arquivo,
                // eram dos cofrinhos: saem agora (reconsideração).
                for (ts, row) in &batch_yield_rows {
                    if matched_yield_ts.contains(ts) && row.source == MovementSource::Pluggy {
                        let mut row = row.clone();
                        update!(row {
                            deleted_at: laravel::now(),
                        })
                        .await?;
                        report.skipped_reserve_leaks += 1;
                    }
                }

                for (idx, p) in prepared.iter().enumerate() {
                    if handled_indices.contains(&idx) {
                        continue;
                    }

                    // Rendimentos extras no mesmo timestamp exato de um lote multi-rendimento em conta com
                    // cofrinhos (Mercado Pago): pertencem aos cofrinhos em `reservedBalances`, não à conta corrente.
                    // Sem arquivo não há como saber qual rendimento do lote é o da conta: guarda todos,
                    // marcados, e a importação do arquivo descarta os que não casarem.
                    let unconfirmed_yield = p.is_yield && multi_yield_ts.contains(&p.raw_timestamp);
                    if unconfirmed_yield && matched_yield_ts.contains(&p.raw_timestamp) {
                        report.skipped_reserve_leaks += 1;
                        continue;
                    }

                    if p.status == MovementStatus::Posted {
                        let cand = p.as_candidate();
                        if let Some(pending_row) =
                            find_pending_upgrade_match(&cand, &existing_pending, &upgraded_pending_ids)
                        {
                            upgraded_pending_ids.insert(pending_row.id);
                            upgrade_pending_to_posted(pending_row.clone(), p, &mut touched_statements).await?;
                            report.updated += 1;
                            continue;
                        }
                    }

                    let created = create!(BankMovement {
                        account_id: account.id,
                        statement_id: p.statement_id,
                        source: MovementSource::Pluggy,
                        status: p.status,
                        kind: p.kind,
                        posted_on: p.posted_on,
                        amount: to_framework_decimal(p.amount),
                        currency: &p.currency,
                        original_amount: p.original_amount.clone(),
                        original_currency: p.original_currency.clone(),
                        external_id: Some(p.external_id.clone()),
                        pluggy_transaction_id: Some(p.external_id.clone()),
                        description_original: &p.raw_desc,
                        description_normalized: &p.desc_norm,
                        category: if unconfirmed_yield {
                            Some(RESERVE_YIELD_BATCH.to_string())
                        } else {
                            p.category.clone()
                        },
                        installment_number: p.installment_number,
                        installment_total: p.installment_total,
                        is_internal_transfer: p.is_internal,
                        counterparty: p.counterparty.clone(),
                        dedupe_key: &p.dedupe_key,
                        content_hash: Some(p.content_hash.clone()),
                        origin: Origin::ImportPluggy,
                    })
                    .await?;
                    if p.status == MovementStatus::Pending {
                        kept_pending_ids.insert(created.id);
                    }
                    if let Some(sid) = p.statement_id {
                        touched_statements.insert(sid);
                    }
                    report.inserted += 1;
                }

                // Passo D: Remove (soft-delete) pendentes obsoletos do Pluggy que não vieram mais nem foram promovidos.
                for stale in &existing_pending {
                    if !kept_pending_ids.contains(&stale.id) && !upgraded_pending_ids.contains(&stale.id) {
                        let mut row = stale.clone();
                        update!(row {
                            deleted_at: laravel::now(),
                        })
                        .await?;
                        if let Some(sid) = stale.statement_id {
                            touched_statements.insert(sid);
                        }
                        report.stale_pending_removed += 1;
                    }
                }

                // Ajusta saldo inicial (anterior ao histórico disponível) para que o saldo derivado
                // no sistema bata exatamente com o saldo oficial da Pluggy.
                let reported_rust = signed_pluggy_balance(&acc_bundle.account);
                reconcile_opening_balance(&account, reported_rust, today).await?;

                // Registra conferência de saldo contra o saldo reportado pela Pluggy
                let reported = to_framework_decimal(reported_rust);
                let computed = if account.kind == AccountKind::CreditCard {
                    card_committed_balance(account.id).await?
                } else {
                    account_balance_until(account.id, today).await?
                };
                let diff = (computed.clone() - reported.clone()).normalized();
                let notes = if !diff.is_zero() {
                    Some(format!(
                        "Diferença Pluggy de {diff} (calculado {computed} × saldo Pluggy {reported})."
                    ))
                } else {
                    None
                };

                create!(StatementBalanceCheck {
                    account_id: account.id,
                    source: MovementSource::Pluggy,
                    as_of_date: today,
                    reported_balance: reported,
                    computed_balance: computed,
                    difference: diff,
                    notes,
                })
                .await?;

                // Sincroniza cofrinhos / reservas (`bankData.reservedBalances` ou RDB/CDB ativos em `investments`).
                if acc_bundle.account.kind == AccountType::Bank {
                    let reserves_synced =
                        sync_reserve_subaccounts(&account, &acc_bundle.account, &item.institution, &item.investments, today)
                            .await?;
                    report.reserve_accounts_synced += reserves_synced;
                }
            }
        }

        for sid in touched_statements {
            recompute_statement_total(sid).await?;
        }

        let pairing = transfers::pair_all_in_tx(tx, actor, owner_name.as_deref()).await?;

        Ok(pairing)
    })
    .await?;

    report.pairing = pairing;

    Ok(report)
}

async fn update_existing_pluggy_movement(
    mut row: BankMovement,
    p: &PreparedTx,
    touched_statements: &mut BTreeSet<i64>,
) -> laravel::Result<bool> {
    if row.content_hash.as_deref() == Some(p.content_hash.as_str())
        && row.status == p.status
        && row.statement_id == p.statement_id
        && row.posted_on == p.posted_on
        && row.kind == p.kind
        && row.pluggy_transaction_id.as_deref() == Some(p.external_id.as_str())
    {
        return Ok(false);
    }

    let locked = row.locked_fields.0.clone();
    let is_locked = |f: &str| locked.iter().any(|l| l == f);
    let next_desc = if is_locked("description_normalized") {
        row.description_normalized.clone()
    } else {
        p.desc_norm.clone()
    };
    let next_cat = if is_locked("category") {
        row.category.clone()
    } else {
        p.category.clone().or(row.category.clone())
    };
    let next_internal = if is_locked("is_internal_transfer") {
        row.is_internal_transfer
    } else {
        row.is_internal_transfer || p.is_internal
    };
    let next_kind = if is_locked("is_internal_transfer")
        && matches!(row.kind, BankMovementKind::TransferIn | BankMovementKind::TransferOut)
    {
        row.kind
    } else {
        p.kind
    };
    let old_stmt = row.statement_id;
    let next_stmt = p.statement_id.or(row.statement_id);

    update!(row {
        statement_id: next_stmt,
        status: p.status,
        kind: next_kind,
        posted_on: p.posted_on,
        amount: to_framework_decimal(p.amount),
        pluggy_transaction_id: Some(p.external_id.clone()),
        description_normalized: next_desc,
        category: next_cat,
        installment_number: p.installment_number.or(row.installment_number),
        installment_total: p.installment_total.or(row.installment_total),
        is_internal_transfer: next_internal,
        content_hash: Some(p.content_hash.clone()),
    })
    .await?;

    if let Some(sid) = old_stmt {
        touched_statements.insert(sid);
    }
    if let Some(sid) = next_stmt {
        touched_statements.insert(sid);
    }
    Ok(true)
}

async fn upgrade_pending_to_posted(
    mut row: BankMovement,
    p: &PreparedTx,
    touched_statements: &mut BTreeSet<i64>,
) -> laravel::Result<()> {
    let locked = row.locked_fields.0.clone();
    let is_locked = |f: &str| locked.iter().any(|l| l == f);
    let next_desc = if is_locked("description_normalized") {
        row.description_normalized.clone()
    } else {
        p.desc_norm.clone()
    };
    let next_cat = if is_locked("category") {
        row.category.clone()
    } else {
        p.category.clone().or(row.category.clone())
    };
    let next_internal = if is_locked("is_internal_transfer") {
        row.is_internal_transfer
    } else {
        row.is_internal_transfer || p.is_internal
    };
    let old_stmt = row.statement_id;
    let next_stmt = p.statement_id.or(row.statement_id);

    update!(row {
        statement_id: next_stmt,
        status: MovementStatus::Posted,
        kind: p.kind,
        posted_on: p.posted_on,
        amount: to_framework_decimal(p.amount),
        external_id: Some(p.external_id.clone()),
        pluggy_transaction_id: Some(p.external_id.clone()),
        description_original: &p.raw_desc,
        description_normalized: next_desc,
        category: next_cat,
        installment_number: p.installment_number.or(row.installment_number),
        installment_total: p.installment_total.or(row.installment_total),
        is_internal_transfer: next_internal,
        counterparty: p.counterparty.clone().or(row.counterparty.clone()),
        dedupe_key: &p.dedupe_key,
        content_hash: Some(p.content_hash.clone()),
    })
    .await?;

    if let Some(sid) = old_stmt {
        touched_statements.insert(sid);
    }
    if let Some(sid) = next_stmt {
        touched_statements.insert(sid);
    }
    Ok(())
}

/// Garante um lançamento idempotente de `Adjustment` (`Saldo inicial`) quando o histórico importado
/// começa após o início real da conta, fazendo o saldo derivado bater exatamente com a Pluggy.
pub(crate) async fn reconcile_opening_balance(
    account: &Account,
    reported: Decimal,
    today: Date,
) -> laravel::Result<()> {
    let account_id = account.id;
    let opening_key = dedupe_key_for_account(account_id, "opening_balance");

    let rows = if account.kind == AccountKind::CreditCard {
        db::query!(
            "SELECT COALESCE(SUM(amount), 0) AS total, MIN(posted_on) AS first_day \
             FROM bank_movements \
             WHERE account_id = {account_id} AND deleted_at IS NULL AND dedupe_key <> {opening_key}"
        )
        .select()
        .await?
    } else {
        db::query!(
            "SELECT COALESCE(SUM(amount), 0) AS total, MIN(posted_on) AS first_day \
             FROM bank_movements \
             WHERE account_id = {account_id} AND deleted_at IS NULL AND status = 'posted' \
               AND posted_on <= {today} AND dedupe_key <> {opening_key}"
        )
        .select()
        .await?
    };

    let non_opening_sum: Decimal = rows
        .first()
        .map(|r| r.try_get::<FrameworkDecimal>("total"))
        .transpose()?
        .map(|d| to_rust_decimal(&d))
        .unwrap_or_default();
    let first_day: Option<Date> = rows
        .first()
        .and_then(|r| r.try_get::<Option<Date>>("first_day").ok().flatten());

    let needed = (reported - non_opening_sum).normalize();
    let existing = find_movement_by_dedupe_key(&opening_key).await?;

    if needed.is_zero() {
        if let Some(mut row) = existing
            && row.deleted_at.is_none()
            && !row.manually_edited
        {
            update!(row {
                deleted_at: laravel::now(),
            })
            .await?;
        }
        return Ok(());
    }

    let opening_date = first_day.and_then(|d| d.yesterday().ok()).unwrap_or(today);
    let label = "Saldo inicial (anterior ao histórico)";
    let hash = sha256_hex(format!("{opening_key}|{needed}|{opening_date}").as_bytes());

    match existing {
        Some(mut row) => {
            if row.manually_edited {
                return Ok(());
            }
            if row.deleted_at.is_some() || to_rust_decimal(&row.amount) != needed || row.posted_on != opening_date {
                update!(row {
                    posted_on: opening_date,
                    amount: to_framework_decimal(needed),
                    deleted_at: None::<laravel::time::Timestamp>,
                    content_hash: Some(hash),
                })
                .await?;
            }
        }
        None => {
            create!(BankMovement {
                account_id,
                statement_id: None,
                source: MovementSource::Pluggy,
                status: MovementStatus::Posted,
                kind: BankMovementKind::Adjustment,
                posted_on: opening_date,
                amount: to_framework_decimal(needed),
                currency: &account.currency,
                description_original: label,
                description_normalized: label,
                category: Some("opening_balance".to_string()),
                is_internal_transfer: true,
                dedupe_key: &opening_key,
                content_hash: Some(hash),
                origin: Origin::ImportPluggy,
            })
            .await?;
        }
    }

    Ok(())
}

/// Soma total comprometida em cartão de crédito (`posted + pending`, correspondente ao `usedAmount` /
/// `account.balance` retornado pela Pluggy).
pub(crate) async fn card_committed_balance(account_id: i64) -> laravel::Result<FrameworkDecimal> {
    let rows = db::query!(
        "SELECT COALESCE(SUM(amount), 0) AS balance \
         FROM bank_movements \
         WHERE account_id = {account_id} AND deleted_at IS NULL"
    )
    .select()
    .await?;

    let balance: FrameworkDecimal = rows
        .first()
        .map(|r| r.try_get("balance"))
        .transpose()?
        .unwrap_or_default();
    Ok(to_framework_decimal(to_rust_decimal(&balance)))
}

/// Sincroniza cofrinhos/caixinhas como subcontas `AccountKind::Savings` com o saldo oficial da Pluggy.
async fn sync_reserve_subaccounts(
    parent_account: &Account,
    pluggy_account: &PluggyAccount,
    institution_name: &str,
    investments: &[PluggyInvestment],
    today: Date,
) -> laravel::Result<usize> {
    let Some(bank_data) = pluggy_account.bank_data.as_ref() else {
        return Ok(0);
    };

    let inst_label = Institution::find_or_fail(parent_account.institution_id)
        .await
        .map(|i| i.name)
        .ok()
        .filter(|name| !is_aggregator_name(name))
        .unwrap_or_else(|| institution_name.to_string());

    let mut synced = 0usize;

    // 1. Cofrinhos explícitos em `bankData.reservedBalances` (ex.: Mercado Pago)
    if !bank_data.reserved_balances.is_empty() {
        for rb in &bank_data.reserved_balances {
            let box_name = rb.name.trim();
            if box_name.is_empty() {
                continue;
            }
            let amount: Decimal = rb
                .available_amounts
                .iter()
                .map(|a| a.amount)
                .sum::<Decimal>()
                .normalize();
            let ident = rb
                .identification
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(box_name);
            let reserve_key = reserve_pluggy_id(&pluggy_account.id, ident);
            let display_name = format!("Cofrinho {box_name}");

            upsert_reserve_account_and_balance(
                parent_account.institution_id,
                &reserve_key,
                &display_name,
                &parent_account.currency,
                amount,
                today,
            )
            .await?;
            synced += 1;
        }
        return Ok(synced);
    }

    // 2. Caixinhas RDB/CDB reportadas via `investments` quando `hasReservedBalance == true` (ex.: Nubank)
    if bank_data.has_reserved_balance == Some(true) && !investments.is_empty() {
        let rdb_total: Decimal = investments
            .iter()
            .filter(|inv| {
                inv.kind.eq_ignore_ascii_case("FIXED_INCOME")
                    && inv.status.as_deref() != Some("TOTAL_WITHDRAWAL")
                    && inv.balance.is_sign_positive()
                    && inv
                        .subtype
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case("CDB") || s.eq_ignore_ascii_case("RDB"))
            })
            .map(|inv| inv.balance)
            .sum::<Decimal>()
            .normalize();

        if rdb_total.is_sign_positive() {
            let reserve_key = reserve_pluggy_id(&pluggy_account.id, "rdb");
            let display_name = format!("Caixinhas {inst_label}");
            upsert_reserve_account_and_balance(
                parent_account.institution_id,
                &reserve_key,
                &display_name,
                &parent_account.currency,
                rdb_total,
                today,
            )
            .await?;
            synced += 1;
        }
    }

    Ok(synced)
}

fn reserve_pluggy_id(parent_pluggy_id: &str, ident: &str) -> String {
    let direct = format!("rsv:{ident}");
    if ident.len() >= 16 && direct.len() <= 64 {
        direct
    } else {
        let digest = sha256_hex(format!("reserve:{parent_pluggy_id}:{ident}").as_bytes());
        format!("rsv:{}", &digest[..40])
    }
}

async fn upsert_reserve_account_and_balance(
    institution_id: i64,
    pluggy_reserve_id: &str,
    display_name: &str,
    currency: &str,
    balance: Decimal,
    today: Date,
) -> laravel::Result<()> {
    let existing = Account::query()
        .filter(Account::pluggy_account_id.eq(pluggy_reserve_id) & Account::deleted_at.is_null())
        .first()
        .await?;

    let reserve_acc = match existing {
        Some(mut acc) => {
            if !acc.manually_edited && (acc.name != display_name || acc.institution_id != institution_id) {
                update!(acc {
                    name: display_name,
                    institution_id: institution_id,
                })
                .await?;
            }
            acc
        }
        None => {
            create!(Account {
                institution_id,
                name: display_name,
                currency,
                kind: AccountKind::Savings,
                pluggy_account_id: Some(pluggy_reserve_id.to_string()),
                origin: Origin::ImportPluggy,
            })
            .await?
        }
    };

    reconcile_opening_balance(&reserve_acc, balance, today).await?;

    let reported = to_framework_decimal(balance);
    let computed = account_balance_until(reserve_acc.id, today).await?;
    let diff = (computed.clone() - reported.clone()).normalized();

    create!(StatementBalanceCheck {
        account_id: reserve_acc.id,
        source: MovementSource::Pluggy,
        as_of_date: today,
        reported_balance: reported,
        computed_balance: computed,
        difference: diff,
        notes: None,
    })
    .await?;

    Ok(())
}

async fn resolve_or_create_pluggy_account(
    pluggy_account: &PluggyAccount,
    institution_name: &str,
) -> laravel::Result<Account> {
    let local_accounts = Account::query().filter(Account::deleted_at.is_null()).get().await?;
    let institutions: HashMap<i64, Institution> = Institution::query()
        .filter(Institution::deleted_at.is_null())
        .get()
        .await?
        .into_iter()
        .map(|i| (i.id, i))
        .collect();
    let credit_limit = pluggy_account
        .credit_data
        .as_ref()
        .and_then(|c| c.credit_limit)
        .map(to_framework_decimal);

    if let Some(found) = match_local_account(pluggy_account, Some(institution_name), &local_accounts, &institutions) {
        let mut acc = found.clone();
        let pluggy_id_changed = acc.pluggy_account_id.as_deref() != Some(pluggy_account.id.as_str());
        let need_update = pluggy_id_changed
            || (acc.account_number.is_none() && pluggy_account.number.is_some())
            || (acc.credit_limit.is_none() && credit_limit.is_some());
        if need_update {
            let next_pluggy_id = Some(pluggy_account.id.clone());
            let next_number = acc.account_number.clone().or_else(|| pluggy_account.number.clone());
            let next_limit = acc.credit_limit.clone().or(credit_limit);
            update!(acc {
                pluggy_account_id: next_pluggy_id,
                account_number: next_number,
                credit_limit: next_limit,
            })
            .await?;
        }
        fix_aggregator_account(&mut acc, &institutions, institution_name).await?;
        return Ok(acc);
    }

    let institution = find_or_create_institution(&institutions, institution_name).await?;
    let kind = pluggy_account_kind(pluggy_account);
    let display_name = account_display_name(kind, &institution.name);

    create!(Account {
        institution_id: institution.id,
        name: &display_name,
        currency: &pluggy_account.currency_code,
        kind,
        account_number: pluggy_account.number.clone(),
        pluggy_account_id: Some(pluggy_account.id.clone()),
        credit_limit,
        origin: Origin::ImportPluggy,
    })
    .await
}

async fn find_or_create_institution(
    institutions: &HashMap<i64, Institution>,
    institution_name: &str,
) -> laravel::Result<Institution> {
    let inst_key = canonical_institution_key(institution_name);
    if let Some(existing) = institutions
        .values()
        .filter(|i| canonical_institution_key(&i.name) == inst_key)
        .min_by_key(|i| i.id)
    {
        return Ok(existing.clone());
    }
    create!(Institution {
        name: institution_name,
        kind: InstitutionKind::Bank,
        country: "BR",
        origin: Origin::ImportPluggy,
    })
    .await
}

/// Contas criadas quando o item ainda gravava "MeuPluggy" como banco: passam para a instituição
/// real e, se o nome também foi gerado pela sincronização, ganham o nome legível.
/// Contas editadas à mão não mudam.
async fn fix_aggregator_account(
    account: &mut Account,
    institutions: &HashMap<i64, Institution>,
    institution_name: &str,
) -> laravel::Result<()> {
    if account.manually_edited || account.origin != Origin::ImportPluggy || is_aggregator_name(institution_name) {
        return Ok(());
    }
    let Some(current) = institutions.get(&account.institution_id) else {
        return Ok(());
    };
    if !is_aggregator_name(&current.name) {
        return Ok(());
    }
    let institution = find_or_create_institution(institutions, institution_name).await?;
    let name = account_display_name(account.kind, &institution.name);
    update!(account {
        institution_id: institution.id,
        name: name,
    })
    .await
}

async fn upsert_pluggy_bill(
    account_id: i64,
    bill: &PluggyBill,
    currency: &str,
) -> laravel::Result<CreditCardStatement> {
    let due_date: Date = bill
        .due_date
        .in_tz("America/Sao_Paulo")
        .map_err(laravel::Error::from)?
        .date();
    let cycle_month: String = due_date.to_string().chars().take(7).collect();
    // Na Pluggy `total_amount` da fatura é positivo (dívida); arredondamos para 2 casas e invertemos o sinal.
    let reported_total = to_framework_decimal((-bill.total_amount.abs()).round_dp(2));

    // Busca primeiro por `external_id` exato; se não houver, casa pelo `cycle_month` (ex.: arquivo prévio
    // ou reconexão Pluggy com novo `bill.id`) e atualiza o vínculo `external_id`.
    let existing = match CreditCardStatement::query()
        .filter(
            CreditCardStatement::account_id.eq(account_id)
                & CreditCardStatement::external_id.eq(&bill.id)
                & CreditCardStatement::deleted_at.is_null(),
        )
        .first()
        .await?
    {
        Some(found) => Some(found),
        None => {
            CreditCardStatement::query()
                .filter(
                    CreditCardStatement::account_id.eq(account_id)
                        & CreditCardStatement::cycle_month.eq(&cycle_month)
                        & CreditCardStatement::deleted_at.is_null(),
                )
                .first()
                .await?
        }
    };

    match existing {
        Some(mut stmt) => {
            let next_ext = Some(bill.id.clone());
            let next_due = stmt.due_date.or(Some(due_date));
            let next_reported = stmt.reported_total.clone().or(Some(reported_total));
            update!(stmt {
                external_id: next_ext,
                due_date: next_due,
                reported_total: next_reported,
            })
            .await?;
            Ok(stmt)
        }
        None => {
            create!(CreditCardStatement {
                account_id,
                cycle_month: &cycle_month,
                external_id: Some(bill.id.clone()),
                due_date: Some(due_date),
                reported_total: Some(reported_total),
                currency,
                origin: Origin::ImportPluggy,
            })
            .await
        }
    }
}

async fn upsert_simple_pluggy_statement(
    account_id: i64,
    cycle_month: &str,
    currency: &str,
) -> laravel::Result<CreditCardStatement> {
    let existing = CreditCardStatement::query()
        .filter(
            CreditCardStatement::account_id.eq(account_id)
                & CreditCardStatement::cycle_month.eq(cycle_month)
                & CreditCardStatement::deleted_at.is_null(),
        )
        .first()
        .await?;

    match existing {
        Some(stmt) => Ok(stmt),
        None => {
            create!(CreditCardStatement {
                account_id,
                cycle_month,
                currency,
                origin: Origin::ImportPluggy,
            })
            .await
        }
    }
}

/// Enriquece um lançamento existente (de arquivo ou de conexão Pluggy anterior) com o
/// `pluggy_transaction_id` atual e metadados faltantes, sem sobrescrever `locked_fields`.
async fn enrich_file_movement(
    mut existing: BankMovement,
    candidate: &PluggyCandidate<'_>,
    statement_id: Option<i64>,
) -> laravel::Result<()> {
    let next_pluggy_tx = Some(candidate.external_id.to_string());
    let next_ext = existing
        .external_id
        .clone()
        .or_else(|| Some(candidate.external_id.to_string()));
    let next_inst_num = existing.installment_number.or(candidate.installment_number);
    let next_inst_tot = existing.installment_total.or(candidate.installment_total);
    let next_counterparty = existing
        .counterparty
        .clone()
        .or_else(|| candidate.counterparty.map(str::to_string));
    let next_stmt = existing.statement_id.or(statement_id);

    let changed = next_pluggy_tx != existing.pluggy_transaction_id
        || next_ext != existing.external_id
        || next_inst_num != existing.installment_number
        || next_inst_tot != existing.installment_total
        || next_counterparty != existing.counterparty
        || next_stmt != existing.statement_id;

    if changed {
        update!(existing {
            pluggy_transaction_id: next_pluggy_tx,
            external_id: next_ext,
            installment_number: next_inst_num,
            installment_total: next_inst_tot,
            counterparty: next_counterparty,
            statement_id: next_stmt,
        })
        .await?;
    }
    Ok(())
}

fn extract_payment_counterparty(tx: &PluggyTransaction, signed_amount: Decimal) -> Option<String> {
    let pd = tx.payment_data.as_ref()?;
    let preferred = if signed_amount.is_sign_negative() {
        pd.receiver.as_ref().or(pd.payer.as_ref())
    } else {
        pd.payer.as_ref().or(pd.receiver.as_ref())
    };
    preferred
        .and_then(|p| p.name.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}
