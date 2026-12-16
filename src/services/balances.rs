//! Saldo em dinheiro de uma conta. Nunca é um número gravado: é sempre a soma do histórico
//! de lançamentos sem ativo (decisão em docs/decisions.md).
//!
//! Sinais: `initial_balance` e `contribution` somam, `withdrawal` subtrai (os três guardam o
//! valor positivo) e `balance_adjustment` guarda a diferença já com sinal.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::time::civil::Date;

use crate::audit;
use crate::models::{Origin, Transaction, TransactionKind};

/// O que o usuário fez na tela da conta.
pub enum Movement {
    /// "Informar saldo real": na primeira vez vira saldo inicial; depois, ajuste pela diferença.
    SetBalance(Decimal),
    Deposit(Decimal),
    Withdraw(Decimal),
}

pub(crate) const CASH_KINDS: [TransactionKind; 4] = [
    TransactionKind::InitialBalance,
    TransactionKind::Contribution,
    TransactionKind::Withdrawal,
    TransactionKind::BalanceAdjustment,
];

pub async fn balance(account_id: i64) -> laravel::Result<Decimal> {
    Ok(all().await?.remove(&account_id).unwrap_or_default())
}

/// Saldo de todas as contas que já têm algum lançamento de dinheiro.
pub async fn all() -> laravel::Result<BTreeMap<i64, Decimal>> {
    // Mesmos tipos de CASH_KINDS; só a saída entra negativa.
    let rows = db::query!(
        "SELECT account_id, COALESCE(SUM(CASE kind WHEN 'withdrawal' THEN -gross_amount ELSE gross_amount END), 0) AS balance \
         FROM transactions \
         WHERE asset_id IS NULL AND deleted_at IS NULL \
           AND kind IN ('initial_balance', 'contribution', 'withdrawal', 'balance_adjustment') \
         GROUP BY account_id"
    )
    .select()
    .await?;

    let mut balances = BTreeMap::new();
    for row in rows {
        let balance: Decimal = row.try_get("balance")?;
        balances.insert(row.try_get("account_id")?, balance.normalized());
    }
    Ok(balances)
}

/// Saldo que as telas mostram para cada conta: conta com extrato (`bank_movements`) usa só o
/// extrato; as demais usam os lançamentos de caixa. Cartão soma o lançado e o pendente
/// (parcelas futuras já são dívida). Assim a mesma conta nunca entra duas vezes.
#[derive(Debug, Default)]
pub struct Current {
    pub by_account: BTreeMap<i64, Decimal>,
    /// Contas cujo saldo vem do extrato: "Informar saldo real" não mexeria nelas.
    pub from_statement: BTreeSet<i64>,
}

pub async fn current() -> laravel::Result<Current> {
    let mut by_account = all().await?;
    let mut from_statement = BTreeSet::new();
    let rows = db::query!(
        "SELECT m.account_id,
                COALESCE(sum(m.amount) FILTER (WHERE m.status = 'posted' OR a.kind = 'credit_card'), 0) AS balance
         FROM bank_movements m JOIN accounts a ON a.id = m.account_id
         WHERE m.deleted_at IS NULL
         GROUP BY m.account_id"
    )
    .select()
    .await?;
    for row in rows {
        let account_id: i64 = row.try_get("account_id")?;
        let balance: Decimal = row.try_get("balance")?;
        by_account.insert(account_id, balance.normalized());
        from_statement.insert(account_id);
    }
    Ok(Current {
        by_account,
        from_statement,
    })
}

/// Grava o movimento como lançamento novo. Devolve `None` quando não há nada a lançar
/// (saldo informado igual ao calculado).
pub async fn record(
    account_id: i64,
    movement: Movement,
    on: Date,
    notes: Option<String>,
    actor: &str,
) -> laravel::Result<Option<Transaction>> {
    let (kind, amount) = match movement {
        Movement::Deposit(amount) => (TransactionKind::Contribution, amount),
        Movement::Withdraw(amount) => (TransactionKind::Withdrawal, amount),
        Movement::SetBalance(real) => {
            if has_history(account_id).await? {
                let difference = real - balance(account_id).await?;
                if difference.is_zero() {
                    return Ok(None);
                }
                (TransactionKind::BalanceAdjustment, difference)
            } else {
                (TransactionKind::InitialBalance, real)
            }
        }
    };

    let entry = db::transaction(async |tx| {
        audit::set_actor(tx, actor, Origin::Manual).await?;
        create!(Transaction {
            account_id,
            asset_id: None,
            kind,
            trade_date: on,
            gross_amount: amount,
            notes,
            origin: Origin::Manual,
        })
        .await
    })
    .await?;
    Ok(Some(entry))
}

async fn has_history(account_id: i64) -> laravel::Result<bool> {
    Transaction::query()
        .filter(
            Transaction::account_id.eq(account_id)
                & Transaction::asset_id.is_null()
                & Transaction::deleted_at.is_null()
                & Transaction::kind.is_in(CASH_KINDS),
        )
        .exists()
        .await
}
