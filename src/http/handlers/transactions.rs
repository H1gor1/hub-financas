//! Lançamentos (livro-razão). Toda mudança dispara o recálculo das posições do ativo.

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::civil::Date;
use laravel::validation::{Sometimes, ValidRequest, invalid};

use crate::actions::manual_edit;
use crate::audit;
use crate::http::actor::Actor;
use crate::jobs::RecalculatePositions;
use crate::models::{Account, Asset, Origin, Transaction, TransactionKind};
use crate::services::balances::CASH_KINDS;
use crate::services::overview;

#[laravel::input(fills = Transaction)]
#[validate(anyone)]
pub struct NewTransaction {
    #[validate(required, exists(Account::id))]
    pub account_id: i64,
    #[validate(exists(Asset::id))]
    pub asset_id: Option<i64>,
    pub kind: TransactionKind,
    #[validate(required)]
    pub trade_date: Date,
    #[validate(min_value(0))]
    pub quantity: Option<Decimal>,
    #[validate(min_value(0))]
    pub unit_price: Option<Decimal>,
    pub gross_amount: Option<Decimal>,
    /// Sem custos informados, o banco grava 0...
    #[validate(min_value(0))]
    pub fees: Sometimes<Decimal>,
    pub ratio: Option<Decimal>,
    #[validate(max_length(2000))]
    pub notes: Option<String>,
}

/// Campos editáveis pelo formulário (conta, ativo e tipo não mudam: exclua e lance de novo).
#[laravel::input(fills = Transaction)]
#[validate(anyone)]
pub struct EditTransaction {
    #[validate(required)]
    pub trade_date: Sometimes<Date>,
    #[validate(min_value(0))]
    pub quantity: Sometimes<Option<Decimal>>,
    #[validate(min_value(0))]
    pub unit_price: Sometimes<Option<Decimal>>,
    pub gross_amount: Sometimes<Option<Decimal>>,
    #[validate(min_value(0))]
    pub fees: Sometimes<Decimal>,
    pub ratio: Sometimes<Option<Decimal>>,
    #[validate(max_length(2000))]
    pub notes: Sometimes<Option<String>>,
}

impl EditTransaction {
    fn sent_fields(&self) -> Vec<&'static str> {
        [
            ("trade_date", self.trade_date.is_missing()),
            ("quantity", self.quantity.is_missing()),
            ("unit_price", self.unit_price.is_missing()),
            ("gross_amount", self.gross_amount.is_missing()),
            ("fees", self.fees.is_missing()),
            ("ratio", self.ratio.is_missing()),
            ("notes", self.notes.is_missing()),
        ]
        .into_iter()
        .filter_map(|(field, missing)| (!missing).then_some(field))
        .collect()
    }
}

pub async fn index() -> laravel::Result<Page> {
    let transactions = overview::transactions(500).await?;
    let (accounts, assets) = overview::choices().await?;
    let cash = overview::cash(&accounts).await?.accounts;
    let today = laravel::now().in_tz("America/Sao_Paulo")?.date();
    Ok(inertia::render(
        "Transactions/Index",
        props! { transactions, accounts, assets, cash, today },
    ))
}

fn validate_amount(kind: TransactionKind, asset_id: Option<i64>, amount: Option<&Decimal>) -> laravel::Result<()> {
    use TransactionKind::*;

    let Some(amount) = amount else {
        if asset_id.is_none() && CASH_KINDS.contains(&kind) {
            invalid!(gross_amount => "Informe o valor do lançamento em dinheiro.");
        }
        return Ok(());
    };

    // A direção do movimento já está no tipo. Só o ajuste registra a diferença com sinal.
    if kind == BalanceAdjustment {
        return Ok(());
    }
    if matches!(
        kind,
        Contribution | Withdrawal | Dividend | Jcp | FiiIncome | Fee | Interest | TransferIn | TransferOut
    ) && amount <= &Decimal::default()
    {
        invalid!(gross_amount => "Informe um valor maior que zero.");
    }
    if amount < &Decimal::default() {
        invalid!(gross_amount => "O valor não pode ser negativo.");
    }
    Ok(())
}

fn validate_transfer_quantity(
    kind: TransactionKind,
    asset_id: Option<i64>,
    quantity: Option<&Decimal>,
) -> laravel::Result<()> {
    if asset_id.is_some() && matches!(kind, TransactionKind::TransferIn | TransactionKind::TransferOut) {
        let valid = quantity.is_some_and(|value| value > &Decimal::default());
        if !valid {
            invalid!(quantity => "Informe uma quantidade maior que zero.");
        }
    }
    Ok(())
}

pub async fn store(input: ValidRequest<NewTransaction>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);

    validate_amount(form.kind, form.asset_id, form.gross_amount.as_ref())?;
    validate_transfer_quantity(form.kind, form.asset_id, form.quantity.as_ref())?;

    let entry = db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        create!(Transaction {
            origin: Origin::Manual,
            ..form
        })
        .await
    })
    .await?;

    recalculate(&entry).await?;
    Ok(Redirect::back())
}

pub async fn update(mut entry: Transaction, input: ValidRequest<EditTransaction>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    if entry.deleted_at.is_some() {
        return Err(laravel::abort(404));
    }
    if let Sometimes::Present(amount) = &form.gross_amount {
        validate_amount(entry.kind, entry.asset_id, amount.as_ref())?;
    }
    if let Sometimes::Present(quantity) = &form.quantity {
        validate_transfer_quantity(entry.kind, entry.asset_id, quantity.as_ref())?;
    }
    let locked_fields = manual_edit::lock(&entry.locked_fields, &form.sent_fields());

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(entry {
            manually_edited: true,
            locked_fields,
            ..form
        })
        .await?;
        Ok(())
    })
    .await?;

    recalculate(&entry).await?;
    Ok(Redirect::back())
}

pub async fn destroy(mut entry: Transaction, request: Request) -> laravel::Result<Redirect> {
    let Actor(actor) = Actor::from_request(&request);

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(entry {
            deleted_at: laravel::now()
        })
        .await?;
        Ok(())
    })
    .await?;

    recalculate(&entry).await?;
    Ok(Redirect::back())
}

/// Despacha depois do commit, para o job enxergar o lançamento gravado.
async fn recalculate(entry: &Transaction) -> laravel::Result<()> {
    if let Some(asset_id) = entry.asset_id {
        RecalculatePositions { asset_id }.dispatch().await?;
    }
    Ok(())
}
