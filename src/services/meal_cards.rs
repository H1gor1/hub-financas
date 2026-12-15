use std::collections::{BTreeMap, HashSet};

use laravel::db::{self, col};
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::pagination::SimplePaginator;
use laravel::prelude::*;
use laravel::time::civil::{Date, date};
use laravel::validation::invalid;
use serde::Serialize;

use crate::audit;
use crate::models::{MealCard, MealCardEntry, MealCategory, MealEntryKind, Origin};

pub enum Movement {
    Recharge(Decimal),
    Expense {
        amount: Decimal,
        merchant: String,
        category: MealCategory,
    },
    Refund(i64),
    SetBalance(Decimal),
}

pub fn today() -> laravel::Result<Date> {
    Ok(laravel::now().in_tz("America/Sao_Paulo")?.date())
}

async fn balance(card_id: i64, day: Date) -> laravel::Result<Decimal> {
    let amount = db::query!(
        "SELECT COALESCE(SUM(delta), 0) AS balance FROM meal_card_entries
         WHERE meal_card_id = {card_id} AND on_date <= {day}"
    )
    .scalar()
    .await?
    .unwrap_or_default();
    Ok(amount)
}

pub async fn record(
    card_id: i64,
    movement: Movement,
    on_date: Date,
    notes: Option<String>,
    actor: &str,
) -> laravel::Result<()> {
    db::transaction(async |tx| {
        // Ajustes e estornos precisam ler o histórico depois de qualquer outro lançamento no cartão.
        let active: bool = db::table("meal_cards")
            .filter(col("id").eq(card_id))
            .lock_for_update()
            .value("active")
            .await?
            .or_abort(404)?;
        if !active {
            invalid!(operation => "Reative o cartão para lançar uma movimentação.");
        }

        let (kind, delta, merchant, category, reverses_id) = match movement {
            Movement::Recharge(amount) => (MealEntryKind::Recharge, amount, None, None, None),
            Movement::Expense {
                amount,
                merchant,
                category,
            } => (
                MealEntryKind::Expense,
                -amount,
                Some(merchant.trim().to_owned()),
                Some(category),
                None,
            ),
            Movement::Refund(id) => {
                let Some(original) = MealCardEntry::query()
                    .filter(
                        MealCardEntry::id.eq(id)
                            & MealCardEntry::meal_card_id.eq(card_id)
                            & MealCardEntry::kind.eq(MealEntryKind::Expense),
                    )
                    .first()
                    .await?
                else {
                    invalid!(reverses_id => "Selecione um gasto deste cartão.");
                };
                if on_date < original.on_date {
                    invalid!(on_date => "O estorno deve ocorrer na data do gasto ou depois.");
                }
                if MealCardEntry::query()
                    .filter(MealCardEntry::reverses_id.eq(id))
                    .exists()
                    .await?
                {
                    invalid!(reverses_id => "Este gasto já foi estornado.");
                }
                (
                    MealEntryKind::Refund,
                    -original.delta,
                    original.merchant,
                    original.category,
                    Some(id),
                )
            }
            Movement::SetBalance(real) => {
                let difference = real - balance(card_id, on_date).await?;
                if difference.is_zero() {
                    return Ok(());
                }
                (MealEntryKind::Adjustment, difference, None, None, None)
            }
        };

        audit::set_actor(tx, actor, Origin::Manual).await?;
        create!(MealCardEntry {
            meal_card_id: card_id,
            kind,
            on_date,
            delta,
            merchant,
            category,
            notes,
            reverses_id,
        })
        .await?;
        Ok(())
    })
    .await
}

#[derive(Serialize)]
pub struct EntryRow {
    id: i64,
    kind: MealEntryKind,
    on_date: Date,
    delta: Decimal,
    merchant: Option<String>,
    category: Option<MealCategory>,
    notes: Option<String>,
    refunded: bool,
}

#[derive(Serialize)]
pub struct Summary {
    balance: Decimal,
    received: Decimal,
    spent: Decimal,
    daily_average: Decimal,
    categories: BTreeMap<MealCategory, Decimal>,
    recharge: Option<RechargeForecast>,
}

#[derive(Serialize)]
struct RechargeForecast {
    next_on: Date,
    days: i32,
    daily_budget: Decimal,
    overdue_amount: Option<Decimal>,
    projected_balance: Option<Decimal>,
}

pub async fn statement(card: &MealCard, today: Date) -> laravel::Result<(Summary, SimplePaginator<EntryRow>)> {
    let month = MealCardEntry::query()
        .filter(
            MealCardEntry::meal_card_id.eq(card.id)
                & MealCardEntry::on_date.ge(today.first_of_month())
                & MealCardEntry::on_date.le(today),
        )
        .get()
        .await?;
    let summary = summarize(card, today, balance(card.id, today).await?, &month)?;

    let history = MealCardEntry::query()
        .filter(MealCardEntry::meal_card_id.eq(card.id) & MealCardEntry::on_date.le(today))
        .order_by(MealCardEntry::on_date.desc())
        .order_by(MealCardEntry::id.desc())
        .simple_paginate(20)
        .await?;
    let expense_ids: Vec<_> = history
        .items()
        .iter()
        .filter(|entry| entry.kind == MealEntryKind::Expense)
        .map(|entry| entry.id)
        .collect();
    let refunds = MealCardEntry::query()
        .filter(MealCardEntry::reverses_id.is_in(expense_ids))
        .get()
        .await?;
    let reversed: HashSet<_> = refunds.into_iter().filter_map(|entry| entry.reverses_id).collect();
    let entries = history.map(|entry| EntryRow {
        id: entry.id,
        kind: entry.kind,
        on_date: entry.on_date,
        delta: entry.delta,
        merchant: entry.merchant,
        category: entry.category,
        notes: entry.notes,
        refunded: reversed.contains(&entry.id),
    });

    Ok((summary, entries))
}

fn summarize(card: &MealCard, today: Date, balance: Decimal, entries: &[MealCardEntry]) -> laravel::Result<Summary> {
    let month_expenses: HashSet<_> = entries
        .iter()
        .filter(|entry| entry.kind == MealEntryKind::Expense)
        .map(|entry| entry.id)
        .collect();
    let mut received = Decimal::default();
    let mut categories = BTreeMap::<MealCategory, Decimal>::new();

    for entry in entries {
        match (entry.kind, entry.category) {
            (MealEntryKind::Recharge, _) => received += &entry.delta,
            (MealEntryKind::Expense, Some(category)) => {
                *categories.entry(category).or_default() -= &entry.delta;
            }
            (MealEntryKind::Refund, Some(category))
                if entry.reverses_id.is_some_and(|id| month_expenses.contains(&id)) =>
            {
                *categories.entry(category).or_default() -= &entry.delta;
            }
            _ => {}
        }
    }

    categories.retain(|_, amount| !amount.is_zero());
    let spent = categories
        .values()
        .cloned()
        .fold(Decimal::default(), |sum, amount| sum + amount);
    let daily_average = &spent / Decimal::from(i32::from(today.day()));
    let recharge = card
        .active
        .then(|| forecast(card, today, &balance, &received, &daily_average))
        .transpose()?;

    Ok(Summary {
        balance,
        received,
        spent,
        daily_average: daily_average.round(2),
        categories,
        recharge,
    })
}

fn forecast(
    card: &MealCard,
    today: Date,
    balance: &Decimal,
    received: &Decimal,
    daily_average: &Decimal,
) -> laravel::Result<RechargeForecast> {
    let this_month = recharge_on(today, card.recharge_day);
    let missing = &card.expected_amount - received;
    let overdue_amount = (today >= this_month && missing > Decimal::default()).then_some(missing);
    let next_on = if this_month > today && received < &card.expected_amount {
        this_month
    } else {
        recharge_on(today.last_of_month().tomorrow()?, card.recharge_day)
    };
    let days = today.until(next_on)?.get_days();
    let daily_budget = (balance.clone().max(Decimal::default()) / Decimal::from(days)).with_scale(2);
    let projected_balance = overdue_amount
        .as_ref()
        .map(|_| (balance - daily_average * Decimal::from(days)).round(2));

    Ok(RechargeForecast {
        next_on,
        days,
        daily_budget,
        overdue_amount,
        projected_balance,
    })
}

fn recharge_on(month: Date, recharge_day: i16) -> Date {
    let day = recharge_day.min(i16::from(month.days_in_month())) as i8;
    date(month.year(), month.month(), day)
}
