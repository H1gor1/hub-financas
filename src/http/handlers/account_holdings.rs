//! Saldo de moedas de uma carteira cripto informado à mão (sub-recurso de `accounts`).
//! Serve para carteiras sem API, como a OKX Pay. Nunca envia ordens: só registra o que o usuário tem.

use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::validation::{ValidRequest, invalid};

use crate::http::actor::Actor;
use crate::models::{Account, AccountKind, Origin};
use crate::services::holdings::{self, Reported};

#[laravel::input]
#[validate(anyone)]
pub struct NewHolding {
    #[validate(required, min_length(2), max_length(12))]
    pub symbol: String,
    #[validate(required, min_value(0))]
    pub quantity: Decimal,
    #[validate(min_value(0))]
    pub total_cost: Option<Decimal>,
}

pub async fn store(account: Account, input: ValidRequest<NewHolding>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    if account.deleted_at.is_some() {
        return Err(laravel::abort(404));
    }
    if account.kind != AccountKind::Crypto {
        invalid!(symbol => "Só carteiras cripto recebem saldo de moedas.");
    }
    // A sync realinha a conta da API ao saldo da OKX; um ajuste à mão ali seria desfeito ou brigaria com ela.
    if account.origin == Origin::ImportOkx {
        invalid!(symbol => "Esta conta é atualizada pela sincronização da OKX. Use uma conta à parte, como \"OKX Pay\".");
    }
    if !form.symbol.trim().chars().all(|c| c.is_ascii_alphanumeric()) {
        invalid!(symbol => "Use só letras e números, como BTC ou USDT.");
    }

    let reported = Reported {
        symbol: form.symbol,
        quantity: form.quantity,
        total_cost: form.total_cost,
    };
    holdings::report(&account, reported, &actor).await?;
    Ok(Redirect::back())
}
