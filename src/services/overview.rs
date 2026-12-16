//! Histórico esparso: só há um novo ponto quando muda o caixa, a posição ou o preço.
//!
//! Conta marcada como fora do patrimônio (`excluded_from_net_worth`) não entra em nada daqui,
//! nem no passado: marcar ou desmarcar redesenha a curva inteira, sem salto no dia da troca.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db;
use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use serde::Serialize;

use crate::models::{Account, AccountKind, Asset, AssetItem, Transaction};

#[derive(Serialize)]
pub struct Point {
    date: Date,
    value: Decimal,
    estimated: bool,
}

#[derive(Default)]
pub struct History {
    pub points: Vec<Point>,
    pub prices: BTreeMap<i64, Vec<Decimal>>,
}

#[derive(Default)]
struct Day {
    cash_change: Decimal,
    positions: Vec<(i64, Decimal, Decimal)>,
    prices: Vec<(i64, Decimal)>,
}

pub async fn history() -> laravel::Result<History> {
    let mut days = BTreeMap::<Date, Day>::new();
    // A posição consolidada no CPF menos o que está em contas fora do patrimônio naquele dia.
    let positions = db::query!(
        "SELECT p.on_date, p.asset_id,
                p.quantity - COALESCE(x.quantity, 0) AS quantity,
                p.total_cost - COALESCE(x.total_cost, 0) AS total_cost
         FROM positions_daily p JOIN assets a ON a.id = p.asset_id
         LEFT JOIN LATERAL (
             SELECT sum(d.quantity) AS quantity, sum(d.total_cost) AS total_cost
             FROM positions_daily d JOIN accounts c ON c.id = d.account_id
             WHERE d.asset_id = p.asset_id AND d.on_date = p.on_date AND c.excluded_from_net_worth
         ) x ON true
         WHERE p.account_id IS NULL AND a.deleted_at IS NULL"
    )
    .select()
    .await?;
    for row in positions {
        days.entry(row.try_get("on_date")?).or_default().positions.push((
            row.try_get("asset_id")?,
            row.try_get("quantity")?,
            row.try_get("total_cost")?,
        ));
    }

    for (date, id, price) in daily_prices().await? {
        days.entry(date).or_default().prices.push((id, price));
    }

    let cash = db::query!(
        "SELECT trade_date, sum(CASE WHEN kind = 'withdrawal' THEN -gross_amount ELSE gross_amount END) AS amount
         FROM transactions WHERE asset_id IS NULL AND deleted_at IS NULL AND gross_amount IS NOT NULL
         AND account_id IN (SELECT id FROM accounts WHERE deleted_at IS NULL AND NOT excluded_from_net_worth)
         AND account_id NOT IN (SELECT account_id FROM bank_movements WHERE deleted_at IS NULL)
         AND kind IN ('initial_balance', 'contribution', 'withdrawal', 'balance_adjustment')
         GROUP BY trade_date"
    )
    .select()
    .await?;
    for row in cash {
        let amount: Decimal = row.try_get("amount")?;
        days.entry(row.try_get("trade_date")?).or_default().cash_change += amount;
    }

    // Parcelas futuras de cartão já são dívida hoje: entram no dia de hoje, não no vencimento.
    let today = super::quotes::local_date(laravel::now().timestamp())?;
    let bank = db::query!(
        "SELECT LEAST(m.posted_on, {today}) AS on_date, sum(m.amount) AS amount
         FROM bank_movements m JOIN accounts a ON a.id = m.account_id
         WHERE m.deleted_at IS NULL AND a.deleted_at IS NULL AND NOT a.excluded_from_net_worth
           AND (m.status = 'posted' OR a.kind = 'credit_card')
           AND m.category IS DISTINCT FROM 'opening_balance'
         GROUP BY 1"
    )
    .select()
    .await?;
    for row in bank {
        let amount: Decimal = row.try_get("amount")?;
        days.entry(row.try_get("on_date")?).or_default().cash_change += amount;
    }

    // O saldo anterior ao histórico (inclusive cofrinhos, que só têm esse lançamento) já existia
    // antes do primeiro dia do gráfico; datá-lo no dia da sincronização inventaria um ganho.
    let opening = db::query!(
        "SELECT COALESCE(sum(m.amount), 0) AS amount
         FROM bank_movements m JOIN accounts a ON a.id = m.account_id
         WHERE m.deleted_at IS NULL AND a.deleted_at IS NULL AND NOT a.excluded_from_net_worth
           AND m.category = 'opening_balance'"
    )
    .select()
    .await?;
    let opening: Decimal = match opening.first() {
        Some(row) => row.try_get("amount")?,
        None => Decimal::default(),
    };
    if !opening.is_zero() {
        let first = days.keys().next().copied().unwrap_or(today);
        days.entry(first).or_default().cash_change += opening;
    }

    Ok(accumulate(days))
}

async fn daily_prices() -> laravel::Result<Vec<(Date, i64, Decimal)>> {
    let today = super::quotes::local_date(laravel::now().timestamp())?;
    let prices = db::query!(
        "WITH daily AS (
             SELECT DISTINCT ON (p.asset_id, p.on_date) p.asset_id, p.on_date, p.brl
             FROM market_prices_brl p JOIN assets a ON a.id = p.asset_id
             WHERE a.deleted_at IS NULL AND p.on_date <= {today}
             ORDER BY p.asset_id, p.on_date, p.source_priority, p.live DESC, p.quote_time DESC
         ), first_market AS (
             SELECT asset_id, min(on_date) AS on_date FROM daily GROUP BY asset_id
         ), snapshots AS (
             SELECT DISTINCT ON (a.id, s.snapshot_on) a.id AS asset_id, s.snapshot_on AS on_date, s.close_price AS brl
             FROM b3_position_snapshots s JOIN assets a ON upper(a.symbol) = upper(s.code)
             LEFT JOIN first_market f ON f.asset_id = a.id
             WHERE s.close_price IS NOT NULL AND a.deleted_at IS NULL
               AND (f.on_date IS NULL OR s.snapshot_on < f.on_date)
             ORDER BY a.id, s.snapshot_on, s.id DESC
         )
         SELECT asset_id, on_date, brl FROM daily
         UNION ALL
         SELECT asset_id, on_date, brl FROM snapshots
         ORDER BY asset_id, on_date"
    )
    .select()
    .await?;
    prices
        .into_iter()
        .map(|row| Ok((row.try_get("on_date")?, row.try_get("asset_id")?, row.try_get("brl")?)))
        .collect()
}

pub async fn sparklines() -> laravel::Result<BTreeMap<i64, Vec<Decimal>>> {
    let mut prices = BTreeMap::<i64, Vec<Decimal>>::new();
    for (_, id, price) in daily_prices().await? {
        prices.entry(id).or_default().push(price.normalized());
    }
    Ok(prices)
}

fn accumulate(days: BTreeMap<Date, Day>) -> History {
    let mut history = History::default();
    let mut portfolio = BTreeMap::new();
    let mut cash = Decimal::default();
    for (date, day) in days {
        let mut changed = !day.cash_change.is_zero() || !day.positions.is_empty();
        cash += day.cash_change;
        for (id, quantity, cost) in day.positions {
            if quantity.is_zero() {
                portfolio.remove(&id);
            } else {
                portfolio.insert(id, (quantity, cost));
            }
        }
        for (id, price) in day.prices {
            changed |= portfolio.contains_key(&id);
            history.prices.entry(id).or_default().push(price.normalized());
        }
        if !changed {
            continue;
        }

        let mut value = cash.clone();
        let mut estimated = false;
        for (id, (quantity, cost)) in &portfolio {
            let amount = match history.prices.get(id).and_then(|prices| prices.last()) {
                Some(price) => quantity.clone() * price.clone(),
                None => {
                    estimated = true;
                    cost.clone()
                }
            };
            value += amount.round(2);
        }
        history.points.push(Point {
            date,
            value: value.round(2).normalized(),
            estimated,
        });
    }
    history
}

/// Dinheiro fora dos investimentos, separado entre o que há nas contas e o que se deve nos cartões.
#[derive(Clone, Debug, Default)]
pub struct Cash {
    /// Contas correntes, cofrinhos, caixinhas e caixa das corretoras.
    pub accounts: Decimal,
    /// Saldo devedor dos cartões (negativo), com as parcelas futuras.
    pub cards: Decimal,
    /// Saldo das contas fora do patrimônio (ex.: dinheiro guardado para outra pessoa).
    pub set_aside: Decimal,
}

impl Cash {
    pub fn net(&self) -> Decimal {
        (self.accounts.clone() + self.cards.clone()).normalized()
    }
}

/// Saldo de cada conta não excluída, pela regra de `balances::current`. Conta fora do
/// patrimônio vai só para `set_aside`.
pub async fn cash(accounts: &[Account]) -> laravel::Result<Cash> {
    let mut balances = super::balances::current().await?.by_account;

    let mut cash = Cash::default();
    for account in accounts {
        let Some(balance) = balances.remove(&account.id) else {
            continue;
        };
        if account.excluded_from_net_worth {
            cash.set_aside += balance;
        } else if account.kind == AccountKind::CreditCard {
            cash.cards += balance;
        } else {
            cash.accounts += balance;
        }
    }
    cash.accounts = cash.accounts.round(2).normalized();
    cash.cards = cash.cards.round(2).normalized();
    cash.set_aside = cash.set_aside.round(2).normalized();
    Ok(cash)
}

/// Valor de mercado das posições em contas fora do patrimônio (ex.: cripto numa carteira de terceiros).
/// Conta apagada entra também: a posição dela segue no consolidado, como no histórico e no MCP.
pub async fn excluded_investments() -> laravel::Result<Decimal> {
    let excluded: BTreeSet<i64> = Account::query()
        .filter(Account::excluded_from_net_worth.eq(true))
        .get()
        .await?
        .into_iter()
        .map(|account| account.id)
        .collect();
    if excluded.is_empty() {
        return Ok(Decimal::default());
    }
    let mut total = Decimal::default();
    for holding in super::portfolio::by_account().await? {
        if let Some(value) = holding.market_value
            && excluded.contains(&holding.account_id)
        {
            total += value;
        }
    }
    Ok(total.round(2).normalized())
}

pub async fn choices() -> laravel::Result<(Vec<Account>, Vec<AssetItem>)> {
    let accounts = Account::query()
        .filter(Account::deleted_at.is_null())
        .order_by(Account::name)
        .get()
        .await?;
    let assets = Asset::query()
        .filter(Asset::deleted_at.is_null())
        .order_by(Asset::symbol)
        .get()
        .await?
        .into_iter()
        .map(AssetItem::from)
        .collect();
    Ok((accounts, assets))
}

pub async fn transactions(limit: u64) -> laravel::Result<Vec<Transaction>> {
    Transaction::query()
        .filter(Transaction::deleted_at.is_null())
        .order_by(Transaction::trade_date.desc())
        .order_by(Transaction::id.desc())
        .limit(limit)
        .get()
        .await
}
