//! Histórico esparso: só há um novo ponto quando muda o caixa, a posição ou o preço.

use std::collections::BTreeMap;

use laravel::db;
use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use serde::Serialize;

use crate::models::{Account, Asset, AssetItem, Transaction};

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
    let positions = db::query!(
        "SELECT p.on_date, p.asset_id, p.quantity, p.total_cost
         FROM positions_daily p JOIN assets a ON a.id = p.asset_id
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
         AND account_id IN (SELECT id FROM accounts WHERE deleted_at IS NULL)
         AND kind IN ('initial_balance', 'contribution', 'withdrawal', 'balance_adjustment')
         GROUP BY trade_date"
    )
    .select()
    .await?;
    for row in cash {
        days.entry(row.try_get("trade_date")?).or_default().cash_change = row.try_get("amount")?;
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

pub async fn cash_total(accounts: &[Account]) -> laravel::Result<Decimal> {
    let mut balances = super::balances::all().await?;
    Ok(accounts
        .iter()
        .filter_map(|account| balances.remove(&account.id))
        .fold(Decimal::default(), |sum, amount| sum + amount)
        .round(2)
        .normalized())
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
