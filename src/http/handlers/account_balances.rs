//! Saldo da conta (sub-recurso de `accounts`): cada envio vira um lançamento novo, nunca uma edição.

use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::civil::Date;
use laravel::validation::{ValidRequest, invalid};
use serde::{Deserialize, Serialize};

use crate::http::actor::Actor;
use crate::models::Account;
use crate::services::balances::{self, Movement};

/// Botões da tela: "Informar saldo real", "Entrada" e "Saída".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    SetBalance,
    Deposit,
    Withdraw,
}

#[laravel::input]
#[validate(anyone)]
pub struct NewBalanceEntry {
    pub operation: Operation,
    #[validate(required)]
    pub amount: Decimal,
    #[validate(required)]
    pub on_date: Date,
    #[validate(max_length(2000))]
    pub notes: Option<String>,
}

pub async fn store(account: Account, input: ValidRequest<NewBalanceEntry>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    if account.deleted_at.is_some() {
        return Err(laravel::abort(404));
    }

    let movement = match form.operation {
        Operation::SetBalance => Movement::SetBalance(form.amount),
        _ if form.amount <= Decimal::default() => invalid!(amount => "Informe um valor maior que zero."),
        Operation::Deposit => Movement::Deposit(form.amount),
        Operation::Withdraw => Movement::Withdraw(form.amount),
    };

    balances::record(account.id, movement, form.on_date, form.notes, &actor).await?;
    Ok(Redirect::back())
}
