//! Edição pontual e exclusão lógica de movimentações bancárias/cartão (respeitando `locked_fields`).

use laravel::db;
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::{Sometimes, ValidRequest};

use crate::actions::manual_edit;
use crate::audit;
use crate::http::actor::Actor;
use crate::models::{BankMovement, Origin};
use crate::services::statements::confirm::recompute_statement_total;

#[laravel::input(fills = BankMovement)]
#[validate(anyone)]
pub struct EditBankMovement {
    #[validate(required, max_length(255))]
    pub description_normalized: Sometimes<String>,
    #[validate(max_length(64))]
    pub category: Sometimes<Option<String>>,
    pub is_internal_transfer: Sometimes<bool>,
    #[validate(max_length(2000))]
    pub notes: Sometimes<Option<String>>,
}

impl EditBankMovement {
    fn sent_fields(&self) -> Vec<&'static str> {
        [
            ("description_normalized", self.description_normalized.is_missing()),
            ("category", self.category.is_missing()),
            ("is_internal_transfer", self.is_internal_transfer.is_missing()),
            ("notes", self.notes.is_missing()),
        ]
        .into_iter()
        .filter_map(|(field, missing)| (!missing).then_some(field))
        .collect()
    }
}

pub async fn update(mut movement: BankMovement, input: ValidRequest<EditBankMovement>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    if movement.deleted_at.is_some() {
        return Err(laravel::abort(404));
    }

    let locked_fields = manual_edit::lock(&movement.locked_fields, &form.sent_fields());

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(movement {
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

pub async fn destroy(mut movement: BankMovement, request: Request) -> laravel::Result<Redirect> {
    let Actor(actor) = Actor::from_request(&request);
    let statement_id = movement.statement_id;

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(movement {
            deleted_at: laravel::now()
        })
        .await?;
        if let Some(stmt_id) = statement_id {
            recompute_statement_total(stmt_id).await?;
        }
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}
