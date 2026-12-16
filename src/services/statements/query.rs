//! Consultas agregadas para a tela de extratos/faturas e geração do relatório de conferência.

use std::collections::BTreeMap;

use laravel::db;
use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use serde::Serialize;

use super::preview::StatementBatchSummary;
use super::{to_framework_decimal, to_rust_decimal};
use crate::models::{
    Account, AccountKind, BankMovement, CreditCardStatement, ImportBatch, ImportKind, ImportStatus, Institution,
    StatementBalanceCheck,
};

#[derive(Debug, Clone, Serialize)]
pub struct AccountStatementSummary {
    pub account_id: i64,
    pub institution_name: String,
    pub account_name: String,
    pub account_kind: AccountKind,
    pub currency: String,
    pub bank_code: Option<String>,
    pub account_number: Option<String>,
    pub excluded_from_net_worth: bool,
    pub total_count: i64,
    pub inflows: Decimal,
    pub outflows: Decimal,
    pub internal_transfers_count: i64,
    pub paired_transfers_count: i64,
    pub computed_balance: Decimal,
    pub pending_count: i64,
    pub pending_balance: Decimal,
    pub display_balance: Decimal,
    pub latest_check: Option<StatementBalanceCheck>,
}

/// Resumo de todas as contas que possuem movimentações bancárias/cartão (ou são checking/savings/credit_card).
pub async fn account_summaries() -> laravel::Result<Vec<AccountStatementSummary>> {
    let institutions: BTreeMap<i64, String> = Institution::query()
        .filter(Institution::deleted_at.is_null())
        .get()
        .await?
        .into_iter()
        .map(|i| (i.id, i.name))
        .collect();

    let accounts = Account::query()
        .filter(Account::deleted_at.is_null())
        .order_by(Account::name)
        .get()
        .await?;

    let stats_rows = db::query!(
        "SELECT account_id, \
                COUNT(*) FILTER (WHERE status = 'posted')::bigint AS total_count, \
                COALESCE(SUM(CASE WHEN status = 'posted' AND amount > 0 AND NOT is_internal_transfer THEN amount ELSE 0 END), 0) AS inflows, \
                COALESCE(SUM(CASE WHEN status = 'posted' AND amount < 0 AND NOT is_internal_transfer THEN amount ELSE 0 END), 0) AS outflows, \
                COALESCE(SUM(CASE WHEN status = 'posted' AND is_internal_transfer THEN 1 ELSE 0 END), 0)::bigint AS internal_count, \
                COALESCE(SUM(CASE WHEN status = 'posted' AND transfer_group_id IS NOT NULL THEN 1 ELSE 0 END), 0)::bigint AS paired_count, \
                COALESCE(SUM(CASE WHEN status = 'posted' THEN amount ELSE 0 END), 0) AS computed_balance, \
                COUNT(*) FILTER (WHERE status = 'pending')::bigint AS pending_count, \
                COALESCE(SUM(CASE WHEN status = 'pending' THEN amount ELSE 0 END), 0) AS pending_balance \
         FROM bank_movements \
         WHERE deleted_at IS NULL \
         GROUP BY account_id"
    )
    .select()
    .await?;

    struct RawStats {
        total_count: i64,
        inflows: Decimal,
        outflows: Decimal,
        internal_count: i64,
        paired_count: i64,
        computed_balance: Decimal,
        pending_count: i64,
        pending_balance: Decimal,
    }

    let mut stats_map: BTreeMap<i64, RawStats> = BTreeMap::new();
    for row in stats_rows {
        let account_id: i64 = row.try_get("account_id")?;
        stats_map.insert(
            account_id,
            RawStats {
                total_count: row.try_get("total_count")?,
                inflows: row.try_get::<Decimal>("inflows")?.normalized(),
                outflows: row.try_get::<Decimal>("outflows")?.normalized(),
                internal_count: row.try_get("internal_count")?,
                paired_count: row.try_get("paired_count")?,
                computed_balance: row.try_get::<Decimal>("computed_balance")?.normalized(),
                pending_count: row.try_get("pending_count")?,
                pending_balance: row.try_get::<Decimal>("pending_balance")?.normalized(),
            },
        );
    }

    let checks = StatementBalanceCheck::query()
        .order_by(StatementBalanceCheck::id.desc())
        .get()
        .await?;
    let mut latest_check_map: BTreeMap<i64, StatementBalanceCheck> = BTreeMap::new();
    for check in checks {
        latest_check_map.entry(check.account_id).or_insert(check);
    }

    let mut result = Vec::new();
    for account in accounts {
        let stats = stats_map.remove(&account.id);
        let is_banking = matches!(
            account.kind,
            AccountKind::Checking | AccountKind::Savings | AccountKind::CreditCard
        );
        if stats.is_none() && !is_banking {
            continue;
        }
        let s = stats.unwrap_or(RawStats {
            total_count: 0,
            inflows: Decimal::default(),
            outflows: Decimal::default(),
            internal_count: 0,
            paired_count: 0,
            computed_balance: Decimal::default(),
            pending_count: 0,
            pending_balance: Decimal::default(),
        });

        // Para cartão de crédito, o saldo total comprometido (limite usado, equivalente ao saldo
        // reportado pela Pluggy) inclui compras da fatura aberta e parcelas futuras pendentes;
        // para contas bancárias, o saldo exibido considera apenas lançamentos liquidados (`posted`).
        let display_balance = if account.kind == AccountKind::CreditCard {
            (s.computed_balance.clone() + s.pending_balance.clone()).normalized()
        } else {
            s.computed_balance.clone()
        };

        result.push(AccountStatementSummary {
            account_id: account.id,
            institution_name: institutions
                .get(&account.institution_id)
                .cloned()
                .unwrap_or_else(|| "Sem instituição".into()),
            account_name: account.name,
            account_kind: account.kind,
            currency: account.currency,
            bank_code: account.bank_code,
            account_number: account.account_number,
            excluded_from_net_worth: account.excluded_from_net_worth,
            total_count: s.total_count,
            inflows: s.inflows,
            outflows: s.outflows,
            internal_transfers_count: s.internal_count,
            paired_transfers_count: s.paired_count,
            computed_balance: s.computed_balance,
            pending_count: s.pending_count,
            pending_balance: s.pending_balance,
            display_balance,
            latest_check: latest_check_map.remove(&account.id),
        });
    }

    Ok(result)
}

/// Faturas de um cartão de crédito ordenadas da mais recente para a mais antiga.
pub async fn statements_for_account(account_id: i64) -> laravel::Result<Vec<CreditCardStatement>> {
    CreditCardStatement::query()
        .filter(CreditCardStatement::account_id.eq(account_id) & CreditCardStatement::deleted_at.is_null())
        .order_by(CreditCardStatement::cycle_month.desc())
        .get()
        .await
}

/// Gera relatório Markdown completo de conferência por conta (usado pelo CLI).
pub async fn generate_reconciliation_report(
    extra_duplicates: usize,
    failed_files: &[(String, String)],
) -> laravel::Result<String> {
    let summaries = account_summaries().await?;
    let all_checks = StatementBalanceCheck::query()
        .order_by(StatementBalanceCheck::account_id)
        .order_by(StatementBalanceCheck::as_of_date)
        .order_by(StatementBalanceCheck::id)
        .get()
        .await?;

    let confirmed_batches = ImportBatch::query()
        .filter(ImportBatch::kind.eq(ImportKind::BankStatement) & ImportBatch::status.eq(ImportStatus::Confirmed))
        .order_by(ImportBatch::id)
        .get()
        .await?;

    let mut dups_by_account: BTreeMap<i64, usize> = BTreeMap::new();
    let mut warnings_by_account: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    for batch in &confirmed_batches {
        if let Some(acc_id) = batch.account_id
            && let Ok(sum) = serde_json::from_value::<StatementBatchSummary>(batch.summary.clone())
        {
            let d = sum.counts.get("duplicate").copied().unwrap_or(0);
            *dups_by_account.entry(acc_id).or_default() += d;
            for w in sum.warnings {
                warnings_by_account
                    .entry(acc_id)
                    .or_default()
                    .push(format!("`{}`: {w}", batch.file_name));
            }
        }
    }

    let mut out = String::new();
    out.push_str("# Conferência de Importação de Extratos e Faturas (2026)\n\n");
    out.push_str(&format!(
        "- Lotes confirmados: **{}**\n- Duplicados descartados nesta execução: **{}**\n",
        confirmed_batches.len(),
        extra_duplicates
    ));
    if !failed_files.is_empty() {
        out.push_str(&format!("- Arquivos com erro de leitura: **{}**\n", failed_files.len()));
    }
    out.push('\n');

    out.push_str("## Resumo por conta\n\n");
    out.push_str("| Conta | Tipo | Lançamentos | Entradas (não-transf.) | Saídas (não-transf.) | Transf. internas (pareadas) | Saldo calculado | Saldo arquivo | Diferença | Duplicados descartados |\n");
    out.push_str("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|\n");

    for s in &summaries {
        let kind_label = match s.account_kind {
            AccountKind::CreditCard => "Cartão",
            AccountKind::Checking => "Corrente",
            AccountKind::Savings => "Poupança",
            _ => "Outra",
        };
        let (rep_str, diff_str) = match &s.latest_check {
            Some(c) => (format_money(&c.reported_balance), format_money(&c.difference)),
            None => ("— (sem saldo no arquivo)".into(), "—".into()),
        };
        let dups = dups_by_account.get(&s.account_id).copied().unwrap_or(0);
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} ({}) | {} | {} | {} | {} |\n",
            s.account_name,
            kind_label,
            s.total_count,
            format_money(&s.inflows),
            format_money(&s.outflows),
            s.internal_transfers_count,
            s.paired_transfers_count,
            format_money(&s.computed_balance),
            rep_str,
            diff_str,
            dups
        ));
    }
    out.push('\n');

    // Detalhe por conta: cheques de saldo mês a mês, deltas e anomalias
    for s in &summaries {
        out.push_str(&format!("## {}\n\n", s.account_name));

        // Entradas/saídas brutas (incluindo transferências)
        let gross = gross_totals(s.account_id).await?;
        out.push_str(&format!(
            "- Lançamentos ativos: **{}** (entradas brutas `{}`, saídas brutas `{}`, líquido `{}`)\n",
            s.total_count,
            format_money(&gross.0),
            format_money(&gross.1),
            format_money(&s.computed_balance)
        ));
        out.push_str(&format!(
            "- Transferências internas: **{}** (**{}** pareadas com contraparte)\n",
            s.internal_transfers_count, s.paired_transfers_count
        ));

        let acct_checks: Vec<&StatementBalanceCheck> =
            all_checks.iter().filter(|c| c.account_id == s.account_id).collect();

        if !acct_checks.is_empty() {
            out.push_str("\n### Conferência de saldo por período\n\n");
            out.push_str("| Data ref. | Saldo arquivo | Saldo acumulado calc. | Diferença acumulada | Conferência delta período |\n");
            out.push_str("|---|---:|---:|---:|---|\n");

            // Deduplica snapshots por `as_of_date` mantendo o mais recente
            let mut by_date: BTreeMap<Date, &StatementBalanceCheck> = BTreeMap::new();
            for c in acct_checks {
                by_date.insert(c.as_of_date, c);
            }
            let ordered: Vec<&StatementBalanceCheck> = by_date.into_values().collect();

            let mut prev: Option<&StatementBalanceCheck> = None;
            for c in ordered {
                let delta_note = match prev {
                    None => {
                        if let Some(open) = &c.opening_balance {
                            let expected = to_rust_decimal(open) + period_sum(s.account_id, None, c.as_of_date).await?;
                            let d = (expected - to_rust_decimal(&c.reported_balance)).normalize();
                            if d.is_zero() {
                                "OK (bate com inicial)".to_string()
                            } else {
                                format!("Diverge {}", format_money(&to_framework_decimal(d)))
                            }
                        } else if c.difference.is_zero() {
                            "OK".to_string()
                        } else {
                            let implied_opening = (-to_rust_decimal(&c.difference)).normalize();
                            format!(
                                "Saldo anterior implícito: {}",
                                format_money(&to_framework_decimal(implied_opening))
                            )
                        }
                    }
                    Some(p) => {
                        let sum_between = if s.account_kind == AccountKind::CreditCard {
                            (to_rust_decimal(&c.computed_balance) - to_rust_decimal(&p.computed_balance)).normalize()
                        } else {
                            period_sum(s.account_id, Some(p.as_of_date), c.as_of_date).await?
                        };
                        let expected = to_rust_decimal(&p.reported_balance) + sum_between;
                        let d = (expected - to_rust_decimal(&c.reported_balance)).normalize();
                        if d.is_zero() {
                            "OK (delta R$ 0,00)".to_string()
                        } else {
                            format!("Diverge {}", format_money(&to_framework_decimal(d)))
                        }
                    }
                };

                out.push_str(&format!(
                    "| {} | {} | {} | {} | {} |\n",
                    c.as_of_date,
                    format_money(&c.reported_balance),
                    format_money(&c.computed_balance),
                    format_money(&c.difference),
                    delta_note
                ));
                prev = Some(c);
            }
            out.push('\n');
        }

        if s.account_kind == AccountKind::CreditCard {
            let stmts = statements_for_account(s.account_id).await?;
            if !stmts.is_empty() {
                out.push_str("### Faturas\n\n");
                out.push_str("| Ciclo | Vencimento | Total reportado | Soma dos lançamentos |\n");
                out.push_str("|---|---|---:|---:|\n");
                for st in stmts {
                    let due = st.due_date.map(|d| d.to_string()).unwrap_or_else(|| "—".into());
                    let rep = st
                        .reported_total
                        .as_ref()
                        .map(format_money)
                        .unwrap_or_else(|| "—".into());
                    out.push_str(&format!(
                        "| {} | {} | {} | {} |\n",
                        st.cycle_month,
                        due,
                        rep,
                        format_money(&st.computed_total)
                    ));
                }
                out.push('\n');
            }
        }

        if let Some(warns) = warnings_by_account.get(&s.account_id)
            && !warns.is_empty()
        {
            out.push_str("### Avisos / pontos estranhos\n\n");
            for w in warns {
                out.push_str(&format!("- {w}\n"));
            }
            out.push('\n');
        }
    }

    // Lista pares de transferências internas e transferências sem par
    let unpaired = BankMovement::query()
        .filter(
            BankMovement::deleted_at.is_null()
                & BankMovement::is_internal_transfer.eq(true)
                & BankMovement::transfer_group_id.is_null(),
        )
        .count()
        .await?;
    let paired_rows = BankMovement::query()
        .filter(BankMovement::deleted_at.is_null() & BankMovement::transfer_group_id.is_not_null())
        .count()
        .await?;

    out.push_str("## Pareamento de transferências internas\n\n");
    out.push_str(&format!(
        "- Pares formados (2 pontas ligadas): **{}** ({} movimentações)\n",
        paired_rows / 2,
        paired_rows
    ));
    out.push_str(&format!(
        "- Transferências internas unilaterais (ex.: caixinha RDB, Dinheiro reservado ou Pix/fatura de conta não importada): **{}**\n\n",
        unpaired
    ));

    if !failed_files.is_empty() {
        out.push_str("## Arquivos não importados\n\n");
        for (file, err) in failed_files {
            out.push_str(&format!("- `{file}`: {err}\n"));
        }
        out.push('\n');
    }

    Ok(out)
}

async fn gross_totals(account_id: i64) -> laravel::Result<(Decimal, Decimal)> {
    let rows = db::query!(
        "SELECT COALESCE(SUM(CASE WHEN amount > 0 THEN amount ELSE 0 END), 0) AS pos, \
                COALESCE(SUM(CASE WHEN amount < 0 THEN amount ELSE 0 END), 0) AS neg \
         FROM bank_movements \
         WHERE account_id = {account_id} AND deleted_at IS NULL AND status = 'posted'"
    )
    .select()
    .await?;

    let row = rows.first();
    let pos = row
        .map(|r| r.try_get::<Decimal>("pos"))
        .transpose()?
        .unwrap_or_default()
        .normalized();
    let neg = row
        .map(|r| r.try_get::<Decimal>("neg"))
        .transpose()?
        .unwrap_or_default()
        .normalized();
    Ok((pos, neg))
}

async fn period_sum(account_id: i64, after: Option<Date>, until: Date) -> laravel::Result<rust_decimal::Decimal> {
    let rows = match after {
        Some(start) => {
            db::query!(
                "SELECT COALESCE(SUM(amount), 0) AS total \
                 FROM bank_movements \
                 WHERE account_id = {account_id} AND deleted_at IS NULL AND status = 'posted' \
                   AND posted_on > {start} AND posted_on <= {until}"
            )
            .select()
            .await?
        }
        None => {
            db::query!(
                "SELECT COALESCE(SUM(amount), 0) AS total \
                 FROM bank_movements \
                 WHERE account_id = {account_id} AND deleted_at IS NULL AND status = 'posted' \
                   AND posted_on <= {until}"
            )
            .select()
            .await?
        }
    };
    let val = rows
        .first()
        .map(|r| r.try_get::<Decimal>("total"))
        .transpose()?
        .unwrap_or_default();
    Ok(to_rust_decimal(&val))
}

fn format_money(d: &Decimal) -> String {
    let r = to_rust_decimal(d).round_dp(2);
    format!("R$ {r:.2}")
}
