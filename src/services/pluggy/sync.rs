//! Sincronização idempotente dos itens Pluggy para `accounts`, `credit_card_statements`,
//! `bank_movements` (com `source = pluggy`) e `statement_balance_checks`, sem duplicar
//! movimentações que já foram importadas de arquivos OFX/CSV/PDF.

use std::collections::{BTreeSet, HashMap, HashSet};

use importers::statements::classify::{classify_bank, classify_card, clean_description, extract_installment};
use laravel::db;
use laravel::model::{create, update};
use laravel::time::civil::Date;
use providers::ProviderError;
use providers::pluggy::{
    Account as PluggyAccount, AccountType, Bill as PluggyBill, Client as PluggyClient, Status as PluggyStatus,
    Transaction as PluggyTransaction, Transport, imported_entry,
};
use serde::Serialize;

use super::matching::{
    PluggyCandidate, canonical_institution_key, find_cross_source_match, match_local_account, pluggy_account_kind,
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
    dedupe_key_for_account, find_movement_by_dedupe_key, get_owner_name, is_definitely_internal,
    lock_statement_imports, map_movement_kind, sha256_hex, to_framework_date, to_framework_decimal,
};

#[derive(Debug, Default, Clone, Serialize)]
pub struct PluggySyncReport {
    pub items_synced: usize,
    pub accounts_synced: usize,
    pub bills_synced: usize,
    pub inserted: usize,
    pub updated: usize,
    pub matched_existing: usize,
    pub skipped_deleted: usize,
    pub pending_count: usize,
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
    status: String,
    last_sync: Option<laravel::time::Timestamp>,
    accounts: Vec<CollectedAccount>,
}

struct CollectedAccount {
    account: PluggyAccount,
    bills: Vec<PluggyBill>,
    transactions: Vec<PluggyTransaction>,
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
        let institution = remote
            .connector
            .map(|c| c.name)
            .unwrap_or_else(|| stored.institution.clone());
        let remote_accounts = client.accounts(&stored.item_id).await?;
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

        collected.push(CollectedItem {
            item_id: stored.item_id,
            institution,
            status: remote.status,
            last_sync: remote.last_updated_at,
            accounts,
        });
    }

    let owner_name = get_owner_name().await?;
    let today = laravel::now()
        .in_tz("America/Sao_Paulo")
        .map_err(laravel::Error::from)?
        .date();

    let mut report = PluggySyncReport::default();

    db::transaction(async |tx| {
        lock_statement_imports(tx).await?;
        audit::set_actor(tx, actor, Origin::ImportPluggy).await?;

        let mut touched_statements: BTreeSet<i64> = BTreeSet::new();

        for item in &collected {
            let inst = &item.institution;
            let status = &item.status;
            let sync = item.last_sync;
            let id = &item.item_id;
            db::query!(
                tx,
                "UPDATE pluggy_items SET institution = {inst}, status = {status}, last_sync = {sync} WHERE item_id = {id}"
            )
            .statement()
            .await?;

            report.items_synced += 1;

            for acc_bundle in &item.accounts {
                let account = resolve_or_create_pluggy_account(&acc_bundle.account, &item.institution).await?;
                report.accounts_synced += 1;

                // Upsert de faturas (cartões)
                let mut bill_to_stmt: HashMap<String, (i64, String)> = HashMap::new();
                if account.kind == AccountKind::CreditCard {
                    for bill in &acc_bundle.bills {
                        let stmt = upsert_pluggy_bill(account.id, bill, &account.currency).await?;
                        bill_to_stmt.insert(bill.id.clone(), (stmt.id, stmt.cycle_month.clone()));
                        touched_statements.insert(stmt.id);
                        report.bills_synced += 1;
                    }
                }

                // Carrega lançamentos existentes de arquivo nesta conta para evitar qualquer duplicação cruzada.
                let file_movements = BankMovement::query()
                    .filter(
                        BankMovement::account_id.eq(account.id)
                            & BankMovement::source.eq(MovementSource::File)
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

                let mut matched_file_ids: HashSet<i64> = HashSet::new();

                for tx_item in &acc_bundle.transactions {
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
                        } else {
                            let cm: String = posted_on.to_string().chars().take(7).collect();
                            let stmt = upsert_simple_pluggy_statement(account.id, &cm, &account.currency).await?;
                            touched_statements.insert(stmt.id);
                            (Some(stmt.id), Some(cm))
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

                    // 1. Mesmo lançamento Pluggy já existe (ativo ou excluído à mão)
                    if let Some(existing) = find_movement_by_dedupe_key(&dedupe_key).await? {
                        if existing.deleted_at.is_some() {
                            report.skipped_deleted += 1;
                            continue;
                        }
                        if existing.content_hash.as_deref() != Some(content_hash.as_str())
                            || existing.status != status
                            || existing.statement_id != statement_id
                        {
                            let mut row = existing;
                            let locked = row.locked_fields.0.clone();
                            let is_locked = |f: &str| locked.iter().any(|l| l == f);
                            let next_desc = if is_locked("description_normalized") {
                                row.description_normalized.clone()
                            } else {
                                desc_norm
                            };
                            let next_cat = if is_locked("category") {
                                row.category.clone()
                            } else {
                                cls.category.clone().or(row.category.clone())
                            };
                            let next_internal = if is_locked("is_internal_transfer") {
                                row.is_internal_transfer
                            } else {
                                row.is_internal_transfer || is_internal
                            };
                            update!(row {
                                statement_id: statement_id.or(row.statement_id),
                                status,
                                amount: to_framework_decimal(entry.amount),
                                description_normalized: next_desc,
                                category: next_cat,
                                installment_number: cls.installment_number.or(row.installment_number),
                                installment_total: cls.installment_total.or(row.installment_total),
                                is_internal_transfer: next_internal,
                                content_hash: Some(content_hash),
                            })
                            .await?;
                            if let Some(sid) = statement_id {
                                touched_statements.insert(sid);
                            }
                            report.updated += 1;
                        }
                        continue;
                    }

                    // 2. Casamento cruzado contra lançamentos já importados de arquivo (sem duplicar!)
                    let candidate = PluggyCandidate {
                        external_id: &entry.external_id,
                        provider_id: tx_item.provider_id.as_deref(),
                        posted_on,
                        amount: entry.amount.normalize(),
                        kind,
                        description_original: raw_desc,
                        description_normalized: &desc_norm,
                        counterparty: cls.counterparty.as_deref(),
                        installment_number: cls.installment_number,
                        installment_total: cls.installment_total,
                        cycle_month: cycle_month.as_deref(),
                        is_internal_transfer: is_internal,
                    };

                    if let Some((matched, _reason)) =
                        find_cross_source_match(&candidate, &file_movements, &statement_cycles, &matched_file_ids)
                    {
                        matched_file_ids.insert(matched.id);
                        enrich_file_movement(matched.clone(), &candidate, statement_id).await?;
                        report.matched_existing += 1;
                        continue;
                    }

                    // 3. Novo lançamento vindo exclusivamente do Pluggy
                    let (original_amount, original_currency) = if tx_item.currency_code != acc_bundle.account.currency_code {
                        (
                            Some(to_framework_decimal(tx_item.amount.abs())),
                            Some(tx_item.currency_code.clone()),
                        )
                    } else {
                        (None, None)
                    };

                    create!(BankMovement {
                        account_id: account.id,
                        statement_id,
                        source: MovementSource::Pluggy,
                        status,
                        kind,
                        posted_on,
                        amount: to_framework_decimal(entry.amount),
                        currency: &entry.currency,
                        original_amount,
                        original_currency,
                        external_id: Some(entry.external_id),
                        description_original: raw_desc,
                        description_normalized: &desc_norm,
                        category: cls.category,
                        installment_number: cls.installment_number,
                        installment_total: cls.installment_total,
                        is_internal_transfer: is_internal,
                        counterparty: cls.counterparty,
                        dedupe_key: &dedupe_key,
                        content_hash: Some(content_hash),
                        origin: Origin::ImportPluggy,
                    })
                    .await?;
                    if let Some(sid) = statement_id {
                        touched_statements.insert(sid);
                    }
                    report.inserted += 1;
                }

                // Registra conferência de saldo contra o saldo reportado pela Pluggy
                let reported = to_framework_decimal(signed_pluggy_balance(&acc_bundle.account));
                let computed = account_balance_until(account.id, today).await?;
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
            }
        }

        for sid in touched_statements {
            recompute_statement_total(sid).await?;
        }

        Ok(())
    })
    .await?;

    report.pairing = transfers::pair_all(actor, owner_name.as_deref()).await?;

    Ok(report)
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

    if let Some(found) = match_local_account(pluggy_account, Some(institution_name), &local_accounts, &institutions) {
        let mut acc = found.clone();
        let credit_limit = pluggy_account
            .credit_data
            .as_ref()
            .and_then(|c| c.credit_limit)
            .map(to_framework_decimal);
        let need_update = acc.pluggy_account_id.is_none()
            || (acc.account_number.is_none() && pluggy_account.number.is_some())
            || (acc.credit_limit.is_none() && credit_limit.is_some());
        if need_update {
            let next_pluggy_id = acc
                .pluggy_account_id
                .clone()
                .or_else(|| Some(pluggy_account.id.clone()));
            let next_number = acc.account_number.clone().or_else(|| pluggy_account.number.clone());
            let next_limit = acc.credit_limit.clone().or(credit_limit);
            update!(acc {
                pluggy_account_id: next_pluggy_id,
                account_number: next_number,
                credit_limit: next_limit,
            })
            .await?;
        }
        return Ok(acc);
    }

    let inst_key = canonical_institution_key(institution_name);
    let institution = match institutions
        .values()
        .find(|i| canonical_institution_key(&i.name) == inst_key)
    {
        Some(existing) => existing.clone(),
        None => {
            create!(Institution {
                name: institution_name,
                kind: InstitutionKind::Bank,
                country: "BR",
                origin: Origin::ImportPluggy,
            })
            .await?
        }
    };

    let kind = pluggy_account_kind(pluggy_account);
    let credit_limit = pluggy_account
        .credit_data
        .as_ref()
        .and_then(|c| c.credit_limit)
        .map(to_framework_decimal);
    let display_name = if pluggy_account.name.trim().is_empty() {
        let suffix = match kind {
            AccountKind::CreditCard => "Cartão de crédito",
            AccountKind::Savings => "Poupança",
            _ => "Conta corrente",
        };
        format!("{institution_name} — {suffix}")
    } else {
        pluggy_account.name.trim().to_string()
    };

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
    // Na Pluggy `total_amount` da fatura é positivo (dívida); na convenção interna, negativo.
    let reported_total = to_framework_decimal(-bill.total_amount.abs());

    let existing = CreditCardStatement::query()
        .filter(
            CreditCardStatement::account_id.eq(account_id)
                & (CreditCardStatement::external_id.eq(&bill.id) | CreditCardStatement::cycle_month.eq(&cycle_month))
                & CreditCardStatement::deleted_at.is_null(),
        )
        .first()
        .await?;

    match existing {
        Some(mut stmt) => {
            let next_ext = stmt.external_id.clone().or_else(|| Some(bill.id.clone()));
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

/// Enriquece um lançamento vindo de arquivo com metadados faltantes do Pluggy (sem sobrescrever `locked_fields`).
async fn enrich_file_movement(
    mut existing: BankMovement,
    candidate: &PluggyCandidate<'_>,
    statement_id: Option<i64>,
) -> laravel::Result<()> {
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

    let changed = next_ext != existing.external_id
        || next_inst_num != existing.installment_number
        || next_inst_tot != existing.installment_total
        || next_counterparty != existing.counterparty
        || next_stmt != existing.statement_id;

    if changed {
        update!(existing {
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

fn extract_payment_counterparty(tx: &PluggyTransaction, signed_amount: rust_decimal::Decimal) -> Option<String> {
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
