//! Contas. A tela `Accounts/Index` mostra instituições e contas juntas.

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Sometimes, ValidRequest};

use crate::actions::manual_edit;
use crate::audit;
use crate::http::actor::Actor;
use crate::models::{Account, AccountKind, Asset, AssetClass, AssetItem, Institution, Origin};

/// Corpo do POST (equivalente a um FormRequest no Laravel PHP).
#[laravel::input(fills = Account)]
#[validate(anyone)]
pub struct NewAccount {
    #[validate(required, exists(Institution::id))]
    pub institution_id: i64,
    #[validate(required, max_length(120))]
    pub name: String,
    #[validate(required, min_length(3), max_length(3))]
    pub currency: String,
    pub kind: AccountKind,
    #[validate(max_length(2000))]
    pub notes: Option<String>,
    #[serde(default)]
    pub excluded_from_net_worth: bool,
}

/// Corpo do PATCH vindo da grade: só os campos alterados chegam.
#[laravel::input(fills = Account)]
#[validate(anyone)]
pub struct EditAccount {
    #[validate(required, max_length(120))]
    pub name: Sometimes<String>,
    #[validate(required, min_length(3), max_length(3))]
    pub currency: Sometimes<String>,
    pub kind: Sometimes<AccountKind>,
    #[validate(max_length(2000))]
    pub notes: Sometimes<Option<String>>,
}

impl EditAccount {
    fn sent_fields(&self) -> Vec<&'static str> {
        [
            ("name", self.name.is_missing()),
            ("currency", self.currency.is_missing()),
            ("kind", self.kind.is_missing()),
            ("notes", self.notes.is_missing()),
        ]
        .into_iter()
        .filter_map(|(field, missing)| (!missing).then_some(field))
        .collect()
    }
}

pub async fn index() -> laravel::Result<Page> {
    let institutions = Institution::query()
        .filter(Institution::deleted_at.is_null())
        .order_by(Institution::name)
        .get()
        .await?;
    let accounts = Account::query()
        .filter(Account::deleted_at.is_null())
        .order_by(Account::name)
        .get()
        .await?;
    let balances = crate::services::balances::current().await?;
    let holdings = crate::services::portfolio::by_account().await?;
    let crypto_assets = crypto_choices().await?;

    Ok(inertia::render(
        "Accounts/Index",
        props! {
            institutions, accounts, holdings, crypto_assets,
            balances => balances.by_account,
            statement_accounts => balances.from_statement
        },
    ))
}

/// Moedas oferecidas em "Informar saldo atual": as cripto já cadastradas e as de cotação conhecida.
async fn crypto_choices() -> laravel::Result<Vec<AssetItem>> {
    Ok(Asset::query()
        .filter(Asset::deleted_at.is_null() & Asset::class.eq(AssetClass::Crypto))
        .order_by(Asset::symbol)
        .get()
        .await?
        .into_iter()
        .map(AssetItem::from)
        .collect())
}

pub async fn store(input: ValidRequest<NewAccount>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        create!(Account {
            origin: Origin::Manual,
            ..form
        })
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}

pub async fn update(mut account: Account, input: ValidRequest<EditAccount>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    if account.deleted_at.is_some() {
        return Err(laravel::abort(404));
    }
    let locked_fields = manual_edit::lock(&account.locked_fields, &form.sent_fields());

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(account {
            manually_edited: true,
            locked_fields,
            ..form
        })
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}

pub async fn destroy(mut account: Account, request: Request) -> laravel::Result<Redirect> {
    let Actor(actor) = Actor::from_request(&request);

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(account {
            deleted_at: laravel::now()
        })
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}
