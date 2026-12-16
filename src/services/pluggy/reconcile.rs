//! Conferência offline entre o dump local do `pluggy:dump` e as movimentações importadas de arquivo.
//!
//! Compara por conta/cartão e por mês dentro da janela coberta pelos arquivos:
//! - lançamentos conciliados (incluindo deslocamentos esperados de data em cartão e arredondamento de R$ 0,01);
//! - só no arquivo vs. só no Pluggy (`POSTED`) dentro do período dos arquivos;
//! - lançamentos fora do período dos arquivos (anteriores / posteriores) e vazamentos de cofrinho separados;
//! - pendentes da fatura aberta e parcelas futuras (`PENDING`) em seções próprias;
//! - divergências reais de data, valor e sinal;
//! - conferência de saldo do sistema × saldo Pluggy + reservas/cofrinhos e faturas.

use std::collections::{BTreeMap, HashMap, HashSet};

use importers::statements::classify::{classify_bank, classify_card, clean_description, extract_installment};
use laravel::time::civil::Date;
use providers::pluggy::{
    Account as PluggyAccount, AccountType, Bill as PluggyBill, Snapshot, Status as PluggyStatus,
    Transaction as PluggyTransaction, imported_entry,
};
use rust_decimal::Decimal;

use super::matching::{
    MatchReason, PluggyCandidate, RECONCILE_DATE_DRIFT_DAYS, best_description_similarity, days_diff,
    find_cross_source_match, find_unique_date_amount_match, is_reserve_mirror_credit, is_yield_tx, match_local_account,
    multi_yield_timestamps, signed_pluggy_balance,
};
use crate::models::{
    Account, AccountKind, BankMovement, BankMovementKind, CreditCardStatement, Institution, MovementSource,
    MovementStatus, PluggyItem,
};
use crate::services::statements::{map_movement_kind, to_framework_date, to_rust_decimal};

#[derive(Debug, Default)]
pub struct ReconcileTotals {
    pub accounts_checked: usize,
    pub accounts_unmatched: usize,
    pub matched_exact: usize,
    pub expected_card_date_shifts: usize,
    pub cent_rounding_diffs: usize,
    pub date_divergences: usize,
    pub sign_divergences: usize,
    pub amount_divergences: usize,
    pub only_in_file: usize,
    pub only_in_pluggy: usize,
    pub out_of_period_before: usize,
    pub out_of_period_after: usize,
    pub reserve_leaks: usize,
    pub pending_in_pluggy: usize,
    pub future_installments: usize,
}

#[derive(Debug)]
struct NormalizedPluggyTx {
    raw_timestamp: laravel::time::Timestamp,
    is_yield: bool,
    external_id: String,
    provider_id: Option<String>,
    posted_on: Date,
    amount: Decimal,
    kind: BankMovementKind,
    description_original: String,
    description_normalized: String,
    counterparty: Option<String>,
    installment_number: Option<i16>,
    installment_total: Option<i16>,
    cycle_month: Option<String>,
    is_pending: bool,
    is_internal_transfer: bool,
}

#[derive(Debug)]
struct DivergenceRow {
    kind: &'static str,
    month: String,
    file_date: Date,
    pluggy_date: Date,
    file_amount: Decimal,
    pluggy_amount: Decimal,
    file_desc: String,
    pluggy_desc: String,
    detail: String,
}

#[derive(Debug, Default)]
struct MonthBucket {
    matched: usize,
    only_file: usize,
    only_pluggy: usize,
    out_of_period: usize,
    pending: usize,
    future_inst: usize,
    divergences: usize,
    file_sum: Decimal,
    pluggy_sum: Decimal,
}

/// Executa a conferência de um conjunto de `Snapshot`s contra os lançamentos de arquivo no banco
/// e devolve `(totais, relatório Markdown)`.
pub async fn reconcile_snapshots(snapshots: &[Snapshot]) -> laravel::Result<(ReconcileTotals, String)> {
    let local_accounts = Account::query()
        .filter(Account::deleted_at.is_null())
        .order_by(Account::name)
        .get()
        .await?;
    let institutions: HashMap<i64, Institution> = Institution::query()
        .filter(Institution::deleted_at.is_null())
        .get()
        .await?
        .into_iter()
        .map(|i| (i.id, i))
        .collect();
    let item_institutions: HashMap<String, String> = PluggyItem::query()
        .get()
        .await?
        .into_iter()
        .map(|i| (i.item_id, i.institution))
        .collect();

    let mut totals = ReconcileTotals::default();
    let mut sections = String::new();
    let mut summary_rows = Vec::new();
    let mut parse_warnings = Vec::new();

    for snap in snapshots {
        let item_inst = item_institutions.get(&snap.item_id).map(String::as_str);

        for acc_snap in &snap.accounts {
            let pluggy_acc: PluggyAccount = match serde_json::from_str(acc_snap.account.get()) {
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
            let bill_cycles: HashMap<String, String> = bills
                .iter()
                .filter_map(|b| {
                    let d = b.due_date.in_tz("America/Sao_Paulo").ok()?.date();
                    Some((b.id.clone(), d.to_string().chars().take(7).collect()))
                })
                .collect();

            let mut decoded_txs = Vec::with_capacity(acc_snap.transactions.len());
            for raw_tx in &acc_snap.transactions {
                match serde_json::from_str::<PluggyTransaction>(raw_tx.get()) {
                    Ok(t) => decoded_txs.push(t),
                    Err(err) => {
                        parse_warnings.push(format!("Conta {}: transação inválida no dump ({err})", pluggy_acc.name))
                    }
                }
            }

            let has_reserved_balance = pluggy_acc
                .bank_data
                .as_ref()
                .and_then(|b| b.has_reserved_balance)
                .unwrap_or(false);
            let multi_yield_ts = multi_yield_timestamps(&decoded_txs, has_reserved_balance);

            let mut pluggy_txs = Vec::new();
            let mut reserve_leak_rows: Vec<(Date, Decimal, String)> = Vec::new();

            for tx in &decoded_txs {
                if is_reserve_mirror_credit(tx, &decoded_txs, has_reserved_balance) {
                    if let Ok(z) = tx.date.in_tz("America/Sao_Paulo")
                        && let Ok(d) = to_framework_date(z.date())
                    {
                        reserve_leak_rows.push((
                            d,
                            tx.amount.normalize(),
                            format!("{} (espelho de cofrinho)", clean_description(&tx.description)),
                        ));
                    }
                    continue;
                }

                let entry = match imported_entry(&pluggy_acc, tx) {
                    Ok(e) => e,
                    Err(err) => {
                        parse_warnings.push(format!("Conta {} tx {}: ignorada ({err})", pluggy_acc.name, tx.id));
                        continue;
                    }
                };
                let raw_desc = tx
                    .description_raw
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&tx.description);
                let installment = match (entry.installment_number, entry.total_installments) {
                    (Some(n), Some(t)) if n >= 1 && t >= n && t <= 120 => Some((n as i16, t as i16)),
                    _ => extract_installment(raw_desc).or_else(|| extract_installment(&tx.description)),
                };
                let cls = if pluggy_acc.kind == AccountType::Credit {
                    classify_card(raw_desc, entry.amount, None, installment)
                } else {
                    classify_bank(raw_desc, entry.amount, None)
                };
                let posted_on = to_framework_date(entry.date)?;
                let cycle_month = entry
                    .bill_id
                    .as_deref()
                    .and_then(|bid| bill_cycles.get(bid).cloned())
                    .or_else(|| {
                        (pluggy_acc.kind == AccountType::Credit)
                            .then(|| posted_on.to_string().chars().take(7).collect())
                    });

                pluggy_txs.push(NormalizedPluggyTx {
                    raw_timestamp: tx.date,
                    is_yield: is_yield_tx(tx),
                    external_id: entry.external_id,
                    provider_id: tx.provider_id.clone(),
                    posted_on,
                    amount: entry.amount.normalize(),
                    kind: map_movement_kind(cls.kind),
                    description_original: raw_desc.to_string(),
                    description_normalized: clean_description(&tx.description),
                    counterparty: cls.counterparty,
                    installment_number: cls.installment_number,
                    installment_total: cls.installment_total,
                    cycle_month,
                    is_pending: entry.status == Some(PluggyStatus::Pending),
                    is_internal_transfer: cls.transfer_candidate.is_some(),
                });
            }

            let local_match = match_local_account(&pluggy_acc, item_inst, &local_accounts, &institutions);
            let Some(local_acc) = local_match else {
                totals.accounts_unmatched += 1;
                sections.push_str(&format!(
                    "## {} (sem conta local correspondente)\n\n- Pluggy ID: `{}` · Tipo: `{:?}` · Saldo Pluggy: `R$ {:.2}` · Lançamentos no dump: **{}**\n\n",
                    pluggy_acc.name,
                    pluggy_acc.id,
                    pluggy_acc.subtype,
                    signed_pluggy_balance(&pluggy_acc).round_dp(2),
                    pluggy_txs.len()
                ));
                continue;
            };

            totals.accounts_checked += 1;

            let file_movements = BankMovement::query()
                .filter(
                    BankMovement::account_id.eq(local_acc.id)
                        & BankMovement::source.eq(MovementSource::File)
                        & BankMovement::deleted_at.is_null(),
                )
                .order_by(BankMovement::posted_on)
                .order_by(BankMovement::id)
                .get()
                .await?;

            // Saldo atual calculado no sistema (inclui lançamentos Pluggy + saldo inicial; para cartão, inclui pendentes)
            let all_local_movements = BankMovement::query()
                .filter(BankMovement::account_id.eq(local_acc.id) & BankMovement::deleted_at.is_null())
                .get()
                .await?;
            let system_balance: Decimal = all_local_movements
                .iter()
                .filter(|m| local_acc.kind == AccountKind::CreditCard || m.status == MovementStatus::Posted)
                .map(|m| to_rust_decimal(&m.amount))
                .sum();

            let stmts = CreditCardStatement::query()
                .filter(CreditCardStatement::account_id.eq(local_acc.id) & CreditCardStatement::deleted_at.is_null())
                .get()
                .await?;
            let statement_cycles: HashMap<i64, String> = stmts.iter().map(|s| (s.id, s.cycle_month.clone())).collect();

            // Janela coberta pelos arquivos importados nesta conta
            let file_min_date = file_movements.iter().map(|m| m.posted_on).min();
            let file_max_date = file_movements.iter().map(|m| m.posted_on).max();
            let file_max_cycle: Option<String> = file_movements
                .iter()
                .filter_map(|m| m.statement_id.and_then(|sid| statement_cycles.get(&sid)))
                .max()
                .cloned();

            // Separa liquidados dos pendentes no Pluggy
            let mut pending_txs = Vec::new();
            let mut posted_txs = Vec::new();
            for t in pluggy_txs {
                if t.is_pending {
                    pending_txs.push(t);
                } else {
                    posted_txs.push(t);
                }
            }

            let mut used_file_ids: HashSet<i64> = HashSet::new();
            let mut used_posted_idx: HashSet<usize> = HashSet::new();
            let mut used_pending_idx: HashSet<usize> = HashSet::new();
            let mut matched_yield_ts: HashSet<laravel::time::Timestamp> = HashSet::new();
            let mut matched_pairs: Vec<(&BankMovement, &NormalizedPluggyTx)> = Vec::new();
            let mut divergences: Vec<DivergenceRow> = Vec::new();
            let mut expected_card_date_shifts = 0usize;
            let mut cent_rounding_diffs = 0usize;

            // Passo 1a: Casamento forte para POSTED (mesma regra do sync)
            for (idx, ptx) in posted_txs.iter().enumerate() {
                let cand = as_candidate(ptx);
                if let Some((fm, reason)) =
                    find_cross_source_match(&cand, &file_movements, &statement_cycles, &used_file_ids)
                {
                    used_file_ids.insert(fm.id);
                    used_posted_idx.insert(idx);
                    if ptx.is_yield && multi_yield_ts.contains(&ptx.raw_timestamp) {
                        matched_yield_ts.insert(ptx.raw_timestamp);
                    }
                    record_match_deltas(
                        pluggy_acc.kind,
                        fm,
                        ptx,
                        reason,
                        &mut expected_card_date_shifts,
                        &mut cent_rounding_diffs,
                        &mut divergences,
                    );
                    matched_pairs.push((fm, ptx));
                }
            }

            // Passo 1b: Fallback de data+valor exatos e únicos para POSTED restantes
            let mut unmatched_counts: HashMap<(Date, Decimal), usize> = HashMap::new();
            for (idx, ptx) in posted_txs.iter().enumerate() {
                if !used_posted_idx.contains(&idx) {
                    *unmatched_counts.entry((ptx.posted_on, ptx.amount)).or_default() += 1;
                }
            }
            for (idx, ptx) in posted_txs.iter().enumerate() {
                if used_posted_idx.contains(&idx) {
                    continue;
                }
                let cnt = unmatched_counts.get(&(ptx.posted_on, ptx.amount)).copied().unwrap_or(0);
                let cand = as_candidate(ptx);
                if let Some((fm, reason)) = find_unique_date_amount_match(&cand, cnt, &file_movements, &used_file_ids) {
                    used_file_ids.insert(fm.id);
                    used_posted_idx.insert(idx);
                    if ptx.is_yield && multi_yield_ts.contains(&ptx.raw_timestamp) {
                        matched_yield_ts.insert(ptx.raw_timestamp);
                    }
                    record_match_deltas(
                        pluggy_acc.kind,
                        fm,
                        ptx,
                        reason,
                        &mut expected_card_date_shifts,
                        &mut cent_rounding_diffs,
                        &mut divergences,
                    );
                    matched_pairs.push((fm, ptx));
                }
            }

            // Passo 1c: Casa PENDING que já aparecem em arquivos abertos (ex.: fatura aberta OFX Nubank / CSV Inter)
            for (idx, ptx) in pending_txs.iter().enumerate() {
                let cand = as_candidate(ptx);
                if let Some((fm, reason)) =
                    find_cross_source_match(&cand, &file_movements, &statement_cycles, &used_file_ids)
                {
                    used_file_ids.insert(fm.id);
                    used_pending_idx.insert(idx);
                    record_match_deltas(
                        pluggy_acc.kind,
                        fm,
                        ptx,
                        reason,
                        &mut expected_card_date_shifts,
                        &mut cent_rounding_diffs,
                        &mut divergences,
                    );
                    matched_pairs.push((fm, ptx));
                }
            }

            // Separa rendimentos de cofrinho vazados no lote multi-rendimento antes da detecção de divergências
            let mut reserve_leak_posted_idx: HashSet<usize> = HashSet::new();
            for (idx, ptx) in posted_txs.iter().enumerate() {
                if used_posted_idx.contains(&idx) {
                    continue;
                }
                if ptx.is_yield
                    && multi_yield_ts.contains(&ptx.raw_timestamp)
                    && matched_yield_ts.contains(&ptx.raw_timestamp)
                {
                    reserve_leak_posted_idx.insert(idx);
                    reserve_leak_rows.push((
                        ptx.posted_on,
                        ptx.amount,
                        format!("{} (rendimento de cofrinho)", ptx.description_normalized),
                    ));
                }
            }

            // Passo 2: Detecta divergências reais nos POSTED restantes dentro do período dos arquivos
            for (idx, ptx) in posted_txs.iter().enumerate() {
                if used_posted_idx.contains(&idx) || reserve_leak_posted_idx.contains(&idx) {
                    continue;
                }
                if !in_period(ptx.posted_on, file_min_date, file_max_date) {
                    continue;
                }
                let cand = as_candidate(ptx);

                // 2a. Sinal invertido (mesmo valor absoluto, sinal oposto, data ±2d, descrição parecida)
                let sign_match = file_movements.iter().find(|fm| {
                    !used_file_ids.contains(&fm.id)
                        && to_rust_decimal(&fm.amount) == -ptx.amount
                        && days_diff(fm.posted_on, ptx.posted_on) <= 2
                        && best_description_similarity(&cand, fm) >= 0.40
                });
                if let Some(fm) = sign_match {
                    used_file_ids.insert(fm.id);
                    used_posted_idx.insert(idx);
                    totals.sign_divergences += 1;
                    divergences.push(DivergenceRow {
                        kind: "sinal",
                        month: month_of(ptx.posted_on),
                        file_date: fm.posted_on,
                        pluggy_date: ptx.posted_on,
                        file_amount: to_rust_decimal(&fm.amount),
                        pluggy_amount: ptx.amount,
                        file_desc: fm.description_normalized.clone(),
                        pluggy_desc: ptx.description_normalized.clone(),
                        detail: "sinal invertido entre arquivo e Pluggy".into(),
                    });
                    continue;
                }

                // 2b. Data fora da tolerância de sync (3..=5 dias) com mesmo valor e descrição
                let drift_match = file_movements.iter().find(|fm| {
                    !used_file_ids.contains(&fm.id)
                        && to_rust_decimal(&fm.amount) == ptx.amount
                        && days_diff(fm.posted_on, ptx.posted_on) <= RECONCILE_DATE_DRIFT_DAYS
                        && best_description_similarity(&cand, fm) >= 0.40
                });
                if let Some(fm) = drift_match {
                    used_file_ids.insert(fm.id);
                    used_posted_idx.insert(idx);
                    divergences.push(DivergenceRow {
                        kind: "data",
                        month: month_of(ptx.posted_on),
                        file_date: fm.posted_on,
                        pluggy_date: ptx.posted_on,
                        file_amount: to_rust_decimal(&fm.amount),
                        pluggy_amount: ptx.amount,
                        file_desc: fm.description_normalized.clone(),
                        pluggy_desc: ptx.description_normalized.clone(),
                        detail: format!("diferença de {} dia(s)", days_diff(fm.posted_on, ptx.posted_on)),
                    });
                    continue;
                }

                // 2c. Valor divergente na mesma data (±1d) com descrição muito parecida (>= 0.60)
                let amt_match = file_movements.iter().find(|fm| {
                    !used_file_ids.contains(&fm.id)
                        && days_diff(fm.posted_on, ptx.posted_on) <= 1
                        && best_description_similarity(&cand, fm) >= 0.60
                });
                if let Some(fm) = amt_match {
                    used_file_ids.insert(fm.id);
                    used_posted_idx.insert(idx);
                    totals.amount_divergences += 1;
                    let file_amt = to_rust_decimal(&fm.amount);
                    let diff = (file_amt - ptx.amount).normalize();
                    divergences.push(DivergenceRow {
                        kind: "valor",
                        month: month_of(ptx.posted_on),
                        file_date: fm.posted_on,
                        pluggy_date: ptx.posted_on,
                        file_amount: file_amt,
                        pluggy_amount: ptx.amount,
                        file_desc: fm.description_normalized.clone(),
                        pluggy_desc: ptx.description_normalized.clone(),
                        detail: format!("diferença R$ {:.2}", diff.round_dp(2)),
                    });
                }
            }

            let only_file: Vec<&BankMovement> = file_movements
                .iter()
                .filter(|fm| !used_file_ids.contains(&fm.id))
                .collect();

            let mut only_pluggy_in_period: Vec<&NormalizedPluggyTx> = Vec::new();
            let mut out_of_period_before: Vec<&NormalizedPluggyTx> = Vec::new();
            let mut out_of_period_after: Vec<&NormalizedPluggyTx> = Vec::new();
            for (idx, ptx) in posted_txs.iter().enumerate() {
                if used_posted_idx.contains(&idx) || reserve_leak_posted_idx.contains(&idx) {
                    continue;
                }
                if file_min_date.is_some_and(|min_d| ptx.posted_on < min_d) {
                    out_of_period_before.push(ptx);
                } else if file_max_date.is_some_and(|max_d| ptx.posted_on > max_d) {
                    out_of_period_after.push(ptx);
                } else {
                    only_pluggy_in_period.push(ptx);
                }
            }

            let mut pending_open: Vec<&NormalizedPluggyTx> = Vec::new();
            let mut future_inst: Vec<&NormalizedPluggyTx> = Vec::new();
            for (idx, ptx) in pending_txs.iter().enumerate() {
                if used_pending_idx.contains(&idx) {
                    continue;
                }
                let is_future_inst = ptx.installment_number.is_some()
                    && (file_max_date.is_some_and(|max_d| ptx.posted_on > max_d)
                        || file_max_cycle
                            .as_deref()
                            .is_some_and(|max_c| ptx.cycle_month.as_deref().is_some_and(|c| c > max_c)));
                if is_future_inst {
                    future_inst.push(ptx);
                } else {
                    pending_open.push(ptx);
                }
            }

            let account_date_divs = divergences.iter().filter(|d| d.kind == "data").count();
            totals.matched_exact += matched_pairs.len();
            totals.expected_card_date_shifts += expected_card_date_shifts;
            totals.cent_rounding_diffs += cent_rounding_diffs;
            totals.only_in_file += only_file.len();
            totals.only_in_pluggy += only_pluggy_in_period.len();
            totals.out_of_period_before += out_of_period_before.len();
            totals.out_of_period_after += out_of_period_after.len();
            totals.reserve_leaks += reserve_leak_rows.len();
            totals.pending_in_pluggy += pending_open.len();
            totals.future_installments += future_inst.len();
            totals.date_divergences += account_date_divs;

            // Agrega por mês
            let mut by_month: BTreeMap<String, MonthBucket> = BTreeMap::new();
            for (fm, ptx) in &matched_pairs {
                let b = by_month.entry(month_of(fm.posted_on)).or_default();
                b.matched += 1;
                b.file_sum += to_rust_decimal(&fm.amount);
                b.pluggy_sum += ptx.amount;
            }
            for fm in &only_file {
                let b = by_month.entry(month_of(fm.posted_on)).or_default();
                b.only_file += 1;
                b.file_sum += to_rust_decimal(&fm.amount);
            }
            for ptx in &only_pluggy_in_period {
                let b = by_month.entry(month_of(ptx.posted_on)).or_default();
                b.only_pluggy += 1;
                b.pluggy_sum += ptx.amount;
            }
            for ptx in out_of_period_before.iter().chain(out_of_period_after.iter()) {
                let b = by_month.entry(month_of(ptx.posted_on)).or_default();
                b.out_of_period += 1;
                b.pluggy_sum += ptx.amount;
            }
            for ptx in &pending_open {
                let b = by_month.entry(month_of(ptx.posted_on)).or_default();
                b.pending += 1;
            }
            for ptx in &future_inst {
                let b = by_month.entry(month_of(ptx.posted_on)).or_default();
                b.future_inst += 1;
            }
            for div in &divergences {
                let b = by_month.entry(div.month.clone()).or_default();
                b.divergences += 1;
            }

            // Recortes especiais dentro do período dos arquivos: parcelas, IOF, estornos
            let file_installments = file_movements.iter().filter(|m| m.installment_total.is_some()).count();
            let pluggy_installments_in_period = posted_txs
                .iter()
                .chain(
                    pending_txs
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| used_pending_idx.contains(i))
                        .map(|(_, t)| t),
                )
                .filter(|p| p.installment_total.is_some() && in_period(p.posted_on, file_min_date, file_max_date))
                .count();
            let file_iof = file_movements
                .iter()
                .filter(|m| m.kind == BankMovementKind::Iof)
                .count();
            let pluggy_iof = posted_txs
                .iter()
                .chain(
                    pending_txs
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| used_pending_idx.contains(i))
                        .map(|(_, t)| t),
                )
                .filter(|p| p.kind == BankMovementKind::Iof && in_period(p.posted_on, file_min_date, file_max_date))
                .count();
            let file_refunds = file_movements
                .iter()
                .filter(|m| {
                    m.kind == BankMovementKind::CardRefund
                        || m.external_id.as_deref().is_some_and(|e| e.ends_with(":reversal"))
                })
                .count();
            let pluggy_refunds = posted_txs
                .iter()
                .filter(|p| {
                    in_period(p.posted_on, file_min_date, file_max_date)
                        && (p.kind == BankMovementKind::CardRefund
                            || importers::normalize::fold(&p.description_original).starts_with("estorno"))
                })
                .count();

            let pluggy_bal = signed_pluggy_balance(&pluggy_acc);
            let bal_diff = (system_balance - pluggy_bal).normalize();
            let out_of_period_total = out_of_period_before.len() + out_of_period_after.len();

            summary_rows.push(format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {file_installments}/{pluggy_installments_in_period} · IOF {file_iof}/{pluggy_iof} · Est. {file_refunds}/{pluggy_refunds} | R$ {:.2} | R$ {:.2} | R$ {:.2} |",
                local_acc.name,
                matched_pairs.len(),
                only_file.len(),
                only_pluggy_in_period.len(),
                out_of_period_total,
                pending_open.len(),
                future_inst.len(),
                divergences.len(),
                system_balance.round_dp(2),
                pluggy_bal.round_dp(2),
                bal_diff.round_dp(2),
            ));

            sections.push_str(&format!("## {}\n\n", local_acc.name));
            let period_label = match (file_min_date, file_max_date) {
                (Some(a), Some(b)) => format!("`{a}` a `{b}`"),
                _ => "sem lançamentos de arquivo".into(),
            };
            sections.push_str(&format!(
                "- Conta Pluggy: `{}` (`{}`) · Período dos arquivos: {period_label}\n\
                 - Saldo sistema: `R$ {:.2}` · Saldo Pluggy: `R$ {:.2}` · Diferença: `R$ {:.2}`\n",
                pluggy_acc.name,
                pluggy_acc.id,
                system_balance.round_dp(2),
                pluggy_bal.round_dp(2),
                bal_diff.round_dp(2),
            ));
            sections.push_str(&format!(
                "- Conciliados: **{}** (deslocamentos esperados de data em cartão: **{}**, arredondamentos R$ 0,01: **{}**)\n\
                 - No período — Só arquivo: **{}** · Só Pluggy: **{}** · Divergências reais: **{}**\n\
                 - Fora do período / pendentes — Anterior: **{}** · Posterior: **{}** · Pendentes em aberto: **{}** · Parcelas futuras: **{}** · Vazamentos cofrinho: **{}**\n",
                matched_pairs.len(),
                expected_card_date_shifts,
                cent_rounding_diffs,
                only_file.len(),
                only_pluggy_in_period.len(),
                divergences.len(),
                out_of_period_before.len(),
                out_of_period_after.len(),
                pending_open.len(),
                future_inst.len(),
                reserve_leak_rows.len(),
            ));
            sections.push_str(&format!(
                "- Recortes no período (Arquivo / Pluggy): Parcelas **{file_installments}/{pluggy_installments_in_period}** · IOF **{file_iof}/{pluggy_iof}** · Estornos **{file_refunds}/{pluggy_refunds}**\n\n"
            ));

            if let Some(bd) = &pluggy_acc.bank_data
                && !bd.reserved_balances.is_empty()
            {
                sections.push_str("### Cofrinhos / Saldo reservado (Pluggy)\n\n");
                for rb in &bd.reserved_balances {
                    let amt: Decimal = rb.available_amounts.iter().map(|a| a.amount).sum();
                    sections.push_str(&format!("- {}: `R$ {:.2}`\n", rb.name, amt.round_dp(2)));
                }
                sections.push('\n');
            }

            if !by_month.is_empty() {
                sections.push_str("### Por mês\n\n");
                sections.push_str("| Mês | Conciliados | Só arquivo | Só Pluggy (período) | Fora período | Pendentes | Parc. futuras | Divergências | Soma arquivo | Soma Pluggy |\n");
                sections.push_str("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
                for (month, b) in &by_month {
                    sections.push_str(&format!(
                        "| {month} | {} | {} | {} | {} | {} | {} | {} | R$ {:.2} | R$ {:.2} |\n",
                        b.matched,
                        b.only_file,
                        b.only_pluggy,
                        b.out_of_period,
                        b.pending,
                        b.future_inst,
                        b.divergences,
                        b.file_sum.round_dp(2),
                        b.pluggy_sum.round_dp(2),
                    ));
                }
                sections.push('\n');
            }

            if !divergences.is_empty() {
                sections.push_str("### Divergências (data / valor / sinal)\n\n");
                sections.push_str("| Tipo | Data arq. | Data Pluggy | Valor arq. | Valor Pluggy | Descrição arq. | Descrição Pluggy | Detalhe |\n");
                sections.push_str("|---|---|---|---:|---:|---|---|---|\n");
                for d in &divergences {
                    sections.push_str(&format!(
                        "| {} | {} | {} | R$ {:.2} | R$ {:.2} | {} | {} | {} |\n",
                        d.kind,
                        d.file_date,
                        d.pluggy_date,
                        d.file_amount.round_dp(2),
                        d.pluggy_amount.round_dp(2),
                        escape_md(&d.file_desc),
                        escape_md(&d.pluggy_desc),
                        d.detail
                    ));
                }
                sections.push('\n');
            }

            if !pending_open.is_empty() {
                sections.push_str("### Pendentes no Pluggy (`PENDING` em aberto)\n\n");
                for p in &pending_open {
                    sections.push_str(&format!(
                        "- `{}` · `R$ {:.2}` · {}{}\n",
                        p.posted_on,
                        p.amount.round_dp(2),
                        escape_md(&p.description_normalized),
                        installment_tag(p.installment_number, p.installment_total)
                    ));
                }
                sections.push('\n');
            }

            if !future_inst.is_empty() {
                sections.push_str("### Parcelas futuras (`PENDING`)\n\n");
                for p in &future_inst {
                    sections.push_str(&format!(
                        "- `{}` · `R$ {:.2}` · {}{}\n",
                        p.posted_on,
                        p.amount.round_dp(2),
                        escape_md(&p.description_normalized),
                        installment_tag(p.installment_number, p.installment_total)
                    ));
                }
                sections.push('\n');
            }

            if !only_file.is_empty() {
                sections.push_str("### Lançamentos só no arquivo\n\n");
                for fm in only_file.iter().take(50) {
                    sections.push_str(&format!(
                        "- `{}` · `R$ {:.2}` · {}{}\n",
                        fm.posted_on,
                        to_rust_decimal(&fm.amount).round_dp(2),
                        escape_md(&fm.description_normalized),
                        installment_tag(fm.installment_number, fm.installment_total)
                    ));
                }
                if only_file.len() > 50 {
                    sections.push_str(&format!("- _… e mais {} lançamento(s)_\n", only_file.len() - 50));
                }
                sections.push('\n');
            }

            if !only_pluggy_in_period.is_empty() {
                sections.push_str("### Lançamentos só no Pluggy (`POSTED` no período)\n\n");
                for p in only_pluggy_in_period.iter().take(50) {
                    sections.push_str(&format!(
                        "- `{}` · `R$ {:.2}` · {}{}\n",
                        p.posted_on,
                        p.amount.round_dp(2),
                        escape_md(&p.description_normalized),
                        installment_tag(p.installment_number, p.installment_total)
                    ));
                }
                if only_pluggy_in_period.len() > 50 {
                    sections.push_str(&format!(
                        "- _… e mais {} lançamento(s)_\n",
                        only_pluggy_in_period.len() - 50
                    ));
                }
                sections.push('\n');
            }

            if !out_of_period_before.is_empty() || !out_of_period_after.is_empty() {
                sections.push_str(&format!(
                    "### Fora do período dos arquivos (anterior: {}, posterior: {})\n\n",
                    out_of_period_before.len(),
                    out_of_period_after.len()
                ));
                if !out_of_period_before.is_empty() {
                    let sum_before: Decimal = out_of_period_before.iter().map(|p| p.amount).sum();
                    sections.push_str(&format!(
                        "- Anteriores ao período: **{}** lançamento(s), soma `R$ {:.2}`\n",
                        out_of_period_before.len(),
                        sum_before.round_dp(2)
                    ));
                }
                if !out_of_period_after.is_empty() {
                    let sum_after: Decimal = out_of_period_after.iter().map(|p| p.amount).sum();
                    sections.push_str(&format!(
                        "- Posteriores ao período: **{}** lançamento(s), soma `R$ {:.2}`\n",
                        out_of_period_after.len(),
                        sum_after.round_dp(2)
                    ));
                    for p in out_of_period_after.iter().take(20) {
                        sections.push_str(&format!(
                            "  - `{}` · `R$ {:.2}` · {}\n",
                            p.posted_on,
                            p.amount.round_dp(2),
                            escape_md(&p.description_normalized)
                        ));
                    }
                }
                sections.push('\n');
            }

            if !reserve_leak_rows.is_empty() {
                let sum_leaks: Decimal = reserve_leak_rows.iter().map(|(_, a, _)| *a).sum();
                sections.push_str(&format!(
                    "### Vazamentos de cofrinho/reserva descartados na conta corrente ({}, soma R$ {:.2})\n\n",
                    reserve_leak_rows.len(),
                    sum_leaks.round_dp(2)
                ));
                for (d, amt, desc) in reserve_leak_rows.iter().take(10) {
                    sections.push_str(&format!(
                        "- `{d}` · `R$ {:.2}` · {}\n",
                        amt.round_dp(2),
                        escape_md(desc)
                    ));
                }
                if reserve_leak_rows.len() > 10 {
                    sections.push_str(&format!("- _… e mais {} registro(s)_\n", reserve_leak_rows.len() - 10));
                }
                sections.push('\n');
            }

            if !bills.is_empty() {
                sections.push_str("### Faturas (Pluggy × Arquivo)\n\n");
                sections.push_str("| Ciclo | Vencimento Pluggy | Total Pluggy | Total arquivo |\n");
                sections.push_str("|---|---|---:|---:|\n");
                for b in &bills {
                    let due = b
                        .due_date
                        .in_tz("America/Sao_Paulo")
                        .map(|z| z.date().to_string())
                        .unwrap_or_else(|_| "—".into());
                    let cm: String = due.chars().take(7).collect();
                    let pluggy_bill_total = (-b.total_amount.abs()).round_dp(2);
                    let file_bill = stmts
                        .iter()
                        .find(|s| s.cycle_month == cm)
                        .and_then(|s| s.reported_total.as_ref())
                        .map(|d| format!("R$ {:.2}", to_rust_decimal(d).round_dp(2)))
                        .unwrap_or_else(|| "—".into());
                    sections.push_str(&format!("| {cm} | {due} | R$ {pluggy_bill_total:.2} | {file_bill} |\n"));
                }
                sections.push('\n');
            }
        }
    }

    let mut report = String::new();
    report.push_str("# Conferência Extratos de Arquivo × Pluggy\n\n");
    report.push_str(&format!(
        "- Contas conferidas: **{}** (sem correspondência local: **{}**)\n\
         - Conciliados: **{}** (deslocamentos esperados de data em cartão: **{}**, arredondamentos R$ 0,01: **{}**)\n\
         - No período dos arquivos — Só no arquivo: **{}** · Só no Pluggy: **{}**\n\
         - Fora do período — Anteriores: **{}** · Posteriores: **{}** · Vazamentos cofrinho: **{}**\n\
         - Pendentes (`PENDING`) — Em aberto: **{}** · Parcelas futuras: **{}**\n\
         - Divergências reais — data: **{}**, valor: **{}**, sinal: **{}**\n\n",
        totals.accounts_checked,
        totals.accounts_unmatched,
        totals.matched_exact,
        totals.expected_card_date_shifts,
        totals.cent_rounding_diffs,
        totals.only_in_file,
        totals.only_in_pluggy,
        totals.out_of_period_before,
        totals.out_of_period_after,
        totals.reserve_leaks,
        totals.pending_in_pluggy,
        totals.future_installments,
        totals.date_divergences,
        totals.amount_divergences,
        totals.sign_divergences,
    ));

    if !summary_rows.is_empty() {
        report.push_str("## Resumo por conta\n\n");
        report.push_str("| Conta | Conciliados | Só arquivo | Só Pluggy (per.) | Fora per. | Pend. | Parc. fut. | Div. | Parcelas · IOF · Estornos (Arq/Pluggy) | Saldo sistema | Saldo Pluggy | Diferença |\n");
        report.push_str("|---|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|\n");
        for row in summary_rows {
            report.push_str(&row);
            report.push('\n');
        }
        report.push('\n');
    }

    report.push_str(&sections);

    if !parse_warnings.is_empty() {
        report.push_str("## Avisos na leitura do dump\n\n");
        for w in parse_warnings {
            report.push_str(&format!("- {w}\n"));
        }
        report.push('\n');
    }

    Ok((totals, report))
}

fn record_match_deltas(
    account_type: AccountType,
    fm: &BankMovement,
    ptx: &NormalizedPluggyTx,
    reason: MatchReason,
    expected_card_date_shifts: &mut usize,
    cent_rounding_diffs: &mut usize,
    divergences: &mut Vec<DivergenceRow>,
) {
    let file_amt = to_rust_decimal(&fm.amount);
    if file_amt != ptx.amount {
        *cent_rounding_diffs += 1;
    }

    if fm.posted_on == ptx.posted_on {
        return;
    }

    let diff = days_diff(fm.posted_on, ptx.posted_on);
    let is_expected_card_shift = account_type == AccountType::Credit
        && (matches!(reason, MatchReason::InstallmentCycle | MatchReason::InstallmentPurchase) || diff <= 2);

    if is_expected_card_shift {
        *expected_card_date_shifts += 1;
    } else {
        divergences.push(DivergenceRow {
            kind: "data",
            month: month_of(ptx.posted_on),
            file_date: fm.posted_on,
            pluggy_date: ptx.posted_on,
            file_amount: file_amt,
            pluggy_amount: ptx.amount,
            file_desc: fm.description_normalized.clone(),
            pluggy_desc: ptx.description_normalized.clone(),
            detail: format!("diferença de {diff} dia(s)"),
        });
    }
}

fn in_period(date: Date, min: Option<Date>, max: Option<Date>) -> bool {
    let ge_min = min.is_none_or(|a| date >= a);
    let le_max = max.is_none_or(|b| date <= b);
    ge_min && le_max
}

fn as_candidate(tx: &NormalizedPluggyTx) -> PluggyCandidate<'_> {
    PluggyCandidate {
        external_id: &tx.external_id,
        provider_id: tx.provider_id.as_deref(),
        posted_on: tx.posted_on,
        amount: tx.amount,
        kind: tx.kind,
        description_original: &tx.description_original,
        description_normalized: &tx.description_normalized,
        counterparty: tx.counterparty.as_deref(),
        installment_number: tx.installment_number,
        installment_total: tx.installment_total,
        cycle_month: tx.cycle_month.as_deref(),
        is_internal_transfer: tx.is_internal_transfer,
    }
}

fn month_of(d: Date) -> String {
    d.to_string().chars().take(7).collect()
}

fn escape_md(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

fn installment_tag(num: Option<i16>, total: Option<i16>) -> String {
    match (num, total) {
        (Some(n), Some(t)) => format!(" _(Parcela {n}/{t})_"),
        _ => String::new(),
    }
}
