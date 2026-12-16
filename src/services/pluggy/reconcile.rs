//! Conferência offline entre o dump local do `pluggy:dump` e as movimentações importadas de arquivo.
//!
//! Compara por conta/cartão e por mês:
//! - lançamentos conciliados;
//! - só no arquivo vs. só no Pluggy (`POSTED`);
//! - pendentes (`PENDING`) no Pluggy;
//! - divergências de data, valor e sinal;
//! - recortes específicos de parcelas, IOF, estornos e conferência de saldo/faturas.

use std::collections::{BTreeMap, HashMap, HashSet};

use importers::statements::classify::{classify_bank, classify_card, clean_description, extract_installment};
use laravel::time::civil::Date;
use providers::pluggy::{
    Account as PluggyAccount, AccountType, Bill as PluggyBill, Snapshot, Status as PluggyStatus,
    Transaction as PluggyTransaction, imported_entry,
};
use rust_decimal::Decimal;

use super::matching::{
    PluggyCandidate, RECONCILE_DATE_DRIFT_DAYS, best_description_similarity, days_diff, find_cross_source_match,
    match_local_account, signed_pluggy_balance,
};
use crate::models::{
    Account, BankMovement, BankMovementKind, CreditCardStatement, Institution, MovementSource, PluggyItem,
};
use crate::services::statements::{map_movement_kind, to_framework_date, to_rust_decimal};

#[derive(Debug, Default)]
pub struct ReconcileTotals {
    pub accounts_checked: usize,
    pub accounts_unmatched: usize,
    pub matched_exact: usize,
    pub date_divergences: usize,
    pub sign_divergences: usize,
    pub amount_divergences: usize,
    pub only_in_file: usize,
    pub only_in_pluggy: usize,
    pub pending_in_pluggy: usize,
}

#[derive(Debug)]
struct NormalizedPluggyTx {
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
    pending: usize,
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

            let mut pluggy_txs = Vec::new();
            for raw_tx in &acc_snap.transactions {
                let tx: PluggyTransaction = match serde_json::from_str(raw_tx.get()) {
                    Ok(t) => t,
                    Err(err) => {
                        parse_warnings.push(format!("Conta {}: transação inválida no dump ({err})", pluggy_acc.name));
                        continue;
                    }
                };
                let entry = match imported_entry(&pluggy_acc, &tx) {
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
                    external_id: entry.external_id,
                    provider_id: tx.provider_id,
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

            let stmts = CreditCardStatement::query()
                .filter(CreditCardStatement::account_id.eq(local_acc.id) & CreditCardStatement::deleted_at.is_null())
                .get()
                .await?;
            let statement_cycles: HashMap<i64, String> = stmts.iter().map(|s| (s.id, s.cycle_month.clone())).collect();

            // Separa pendentes dos liquidados no Pluggy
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
            let mut used_pluggy_idx: HashSet<usize> = HashSet::new();
            let mut matched_pairs: Vec<(&BankMovement, &NormalizedPluggyTx)> = Vec::new();
            let mut divergences: Vec<DivergenceRow> = Vec::new();

            // Passo 1: Casamento normal (mesma regra do sync)
            for (idx, ptx) in posted_txs.iter().enumerate() {
                let cand = as_candidate(ptx);
                if let Some((fm, _reason)) =
                    find_cross_source_match(&cand, &file_movements, &statement_cycles, &used_file_ids)
                {
                    used_file_ids.insert(fm.id);
                    used_pluggy_idx.insert(idx);
                    matched_pairs.push((fm, ptx));
                    if fm.posted_on != ptx.posted_on {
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
                    }
                }
            }

            // Passo 2: Detecta divergências entre os restantes (sinal invertido, data >2d até 5d, valor diferente)
            for (idx, ptx) in posted_txs.iter().enumerate() {
                if used_pluggy_idx.contains(&idx) {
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
                    used_pluggy_idx.insert(idx);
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
                    used_pluggy_idx.insert(idx);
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
                    used_pluggy_idx.insert(idx);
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
            let only_pluggy: Vec<&NormalizedPluggyTx> = posted_txs
                .iter()
                .enumerate()
                .filter(|(idx, _)| !used_pluggy_idx.contains(idx))
                .map(|(_, p)| p)
                .collect();

            totals.matched_exact += matched_pairs.len();
            totals.only_in_file += only_file.len();
            totals.only_in_pluggy += only_pluggy.len();
            totals.pending_in_pluggy += pending_txs.len();
            totals.date_divergences += divergences.iter().filter(|d| d.kind == "data").count();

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
            for ptx in &only_pluggy {
                let b = by_month.entry(month_of(ptx.posted_on)).or_default();
                b.only_pluggy += 1;
                b.pluggy_sum += ptx.amount;
            }
            for ptx in &pending_txs {
                let b = by_month.entry(month_of(ptx.posted_on)).or_default();
                b.pending += 1;
            }
            for div in &divergences {
                let b = by_month.entry(div.month.clone()).or_default();
                b.divergences += 1;
            }

            // Recortes especiais: parcelas, IOF, estornos
            let file_installments = file_movements.iter().filter(|m| m.installment_total.is_some()).count();
            let pluggy_installments = posted_txs.iter().filter(|p| p.installment_total.is_some()).count();
            let file_iof = file_movements
                .iter()
                .filter(|m| m.kind == BankMovementKind::Iof)
                .count();
            let pluggy_iof = posted_txs.iter().filter(|p| p.kind == BankMovementKind::Iof).count();
            let file_refunds = file_movements
                .iter()
                .filter(|m| {
                    m.kind == BankMovementKind::CardRefund
                        || m.external_id.as_deref().is_some_and(|e| e.ends_with(":reversal"))
                })
                .count();
            let pluggy_refunds = posted_txs
                .iter()
                .filter(|p| p.kind == BankMovementKind::CardRefund)
                .count();

            let file_total: Decimal = file_movements.iter().map(|m| to_rust_decimal(&m.amount)).sum();
            let pluggy_bal = signed_pluggy_balance(&pluggy_acc);

            summary_rows.push(format!(
                "| {} | {} | {} | {} | {} | {} | {file_installments}/{pluggy_installments} · IOF {file_iof}/{pluggy_iof} · Est. {file_refunds}/{pluggy_refunds} | R$ {:.2} | R$ {:.2} |",
                local_acc.name,
                matched_pairs.len(),
                only_file.len(),
                only_pluggy.len(),
                pending_txs.len(),
                divergences.len(),
                file_total.round_dp(2),
                pluggy_bal.round_dp(2),
            ));

            sections.push_str(&format!("## {}\n\n", local_acc.name));
            sections.push_str(&format!(
                "- Conta Pluggy: `{}` (`{}`) · Saldo Pluggy: `R$ {:.2}` · Soma arquivo: `R$ {:.2}`\n",
                pluggy_acc.name,
                pluggy_acc.id,
                pluggy_bal.round_dp(2),
                file_total.round_dp(2)
            ));
            sections.push_str(&format!(
                "- Conciliados: **{}** · Só arquivo: **{}** · Só Pluggy: **{}** · Pendentes: **{}** · Divergências: **{}**\n",
                matched_pairs.len(),
                only_file.len(),
                only_pluggy.len(),
                pending_txs.len(),
                divergences.len()
            ));
            sections.push_str(&format!(
                "- Recortes (Arquivo / Pluggy): Parcelas **{file_installments}/{pluggy_installments}** · IOF **{file_iof}/{pluggy_iof}** · Estornos **{file_refunds}/{pluggy_refunds}**\n\n"
            ));

            if !by_month.is_empty() {
                sections.push_str("### Por mês\n\n");
                sections.push_str("| Mês | Conciliados | Só arquivo | Só Pluggy | Pendentes | Divergências | Soma arquivo | Soma Pluggy |\n");
                sections.push_str("|---|---:|---:|---:|---:|---:|---:|---:|\n");
                for (month, b) in &by_month {
                    sections.push_str(&format!(
                        "| {month} | {} | {} | {} | {} | {} | R$ {:.2} | R$ {:.2} |\n",
                        b.matched,
                        b.only_file,
                        b.only_pluggy,
                        b.pending,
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

            if !pending_txs.is_empty() {
                sections.push_str("### Pendentes no Pluggy (`PENDING`)\n\n");
                for p in &pending_txs {
                    sections.push_str(&format!(
                        "- `{}` · `R$ {:.2}` · {}\n",
                        p.posted_on,
                        p.amount.round_dp(2),
                        escape_md(&p.description_normalized)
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

            if !only_pluggy.is_empty() {
                sections.push_str("### Lançamentos só no Pluggy (`POSTED`)\n\n");
                for p in only_pluggy.iter().take(50) {
                    sections.push_str(&format!(
                        "- `{}` · `R$ {:.2}` · {}{}\n",
                        p.posted_on,
                        p.amount.round_dp(2),
                        escape_md(&p.description_normalized),
                        installment_tag(p.installment_number, p.installment_total)
                    ));
                }
                if only_pluggy.len() > 50 {
                    sections.push_str(&format!("- _… e mais {} lançamento(s)_\n", only_pluggy.len() - 50));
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
         - Conciliados: **{}** · Só no arquivo: **{}** · Só no Pluggy: **{}** · Pendentes: **{}**\n\
         - Divergências detectadas — data: **{}**, valor: **{}**, sinal: **{}**\n\n",
        totals.accounts_checked,
        totals.accounts_unmatched,
        totals.matched_exact,
        totals.only_in_file,
        totals.only_in_pluggy,
        totals.pending_in_pluggy,
        totals.date_divergences,
        totals.amount_divergences,
        totals.sign_divergences,
    ));

    if !summary_rows.is_empty() {
        report.push_str("## Resumo por conta\n\n");
        report.push_str("| Conta | Conciliados | Só arquivo | Só Pluggy | Pendentes | Divergências | Parcelas · IOF · Estornos (Arq/Pluggy) | Soma arquivo | Saldo Pluggy |\n");
        report.push_str("|---|---:|---:|---:|---:|---:|---|---:|---:|\n");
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
