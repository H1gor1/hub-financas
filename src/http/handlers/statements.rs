//! Tela principal de extratos bancários e faturas de cartão de crédito.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::models::{AccountKind, BankMovement, CreditCardStatement, MovementStatus};
use crate::services::statements::{get_owner_name, query};

#[laravel::query]
pub struct StatementFilters {
    pub account_id: Option<i64>,
    pub statement_id: Option<i64>,
    #[default]
    pub filter: String,
    #[default]
    pub category: String,
    #[default]
    pub q: String,
}

pub async fn index(Query(filters): Query<StatementFilters>) -> laravel::Result<Page> {
    let accounts = query::account_summaries().await?;
    let selected_account = match filters.account_id {
        Some(id) => accounts.iter().find(|a| a.account_id == id).cloned(),
        None => accounts.first().cloned(),
    };

    let statements = match &selected_account {
        Some(acc) if acc.account_kind == AccountKind::CreditCard => {
            query::statements_for_account(acc.account_id).await?
        }
        _ => Vec::new(),
    };

    let selected_statement: Option<CreditCardStatement> = match filters.statement_id {
        Some(id) => statements.iter().find(|s| s.id == id).cloned(),
        None => None,
    };

    let mut q = BankMovement::query().filter(BankMovement::deleted_at.is_null());

    if let Some(acc) = &selected_account {
        q = q.filter(BankMovement::account_id.eq(acc.account_id));
    }
    if let Some(stmt) = &selected_statement {
        q = q.filter(BankMovement::statement_id.eq(stmt.id));
    }

    match filters.filter.as_str() {
        "pending" => {
            q = q.filter(BankMovement::status.eq(MovementStatus::Pending));
        }
        "income" => {
            q = q.filter(
                BankMovement::status.eq(MovementStatus::Posted)
                    & BankMovement::amount.gt(laravel::numeric::Decimal::default())
                    & BankMovement::is_internal_transfer.eq(false),
            );
        }
        "expense" => {
            q = q.filter(
                BankMovement::status.eq(MovementStatus::Posted)
                    & BankMovement::amount.lt(laravel::numeric::Decimal::default())
                    & BankMovement::is_internal_transfer.eq(false),
            );
        }
        "transfer" => {
            q = q.filter(BankMovement::status.eq(MovementStatus::Posted) & BankMovement::is_internal_transfer.eq(true));
        }
        "installment" => {
            q = q.filter(
                BankMovement::status.eq(MovementStatus::Posted) & BankMovement::installment_total.is_not_null(),
            );
        }
        _ => {
            q = q.filter(BankMovement::status.eq(MovementStatus::Posted));
        }
    }

    let category = filters.category.trim().to_string();
    if !category.is_empty() {
        q = q.filter(BankMovement::category.eq(&category));
    }

    let search = filters.q.trim().to_string();
    if !search.is_empty() {
        q = q.filter(
            BankMovement::description_normalized.contains(&search)
                | BankMovement::description_original.contains(&search)
                | BankMovement::counterparty.contains(&search),
        );
    }

    let movements = q
        .order_by(BankMovement::posted_on.desc())
        .order_by(BankMovement::id.desc())
        .simple_paginate(30)
        .await?;

    let owner_name = get_owner_name().await?;
    let today = laravel::now().in_tz("America/Sao_Paulo")?.date();

    let active_filters = serde_json::json!({
        "account_id": selected_account.as_ref().map(|a| a.account_id),
        "statement_id": selected_statement.as_ref().map(|s| s.id),
        "filter": filters.filter,
        "category": category,
        "q": search,
    });

    Ok(inertia::render(
        "Statements/Index",
        props! {
            accounts,
            selected_account,
            statements,
            selected_statement,
            movements,
            filters => active_filters,
            owner_name,
            today,
        },
    ))
}
