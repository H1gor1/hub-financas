//! Edição pontual e exclusão lógica de movimentações bancárias/cartão (respeitando `locked_fields`).

use laravel::db;
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::{Sometimes, ValidRequest};

use crate::actions::manual_edit;
use crate::audit;
use crate::http::actor::Actor;
use crate::models::{BankMovement, BankMovementKind, Origin};
use crate::services::statements::confirm::recompute_statement_total;
use crate::services::statements::to_rust_decimal;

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
    let unmarking_internal =
        movement.is_internal_transfer && matches!(form.is_internal_transfer, Sometimes::Present(false));
    let old_group = movement.transfer_group_id;

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        if unmarking_internal {
            let restored_kind = restored_non_transfer_kind(&movement);
            update!(movement {
                manually_edited: true,
                locked_fields,
                transfer_group_id: None::<laravel::str::Uuid>,
                kind: restored_kind,
                ..form
            })
            .await?;
            if let Some(gid) = old_group {
                unlink_transfer_peers(gid, movement.id).await?;
            }
        } else {
            update!(movement {
                manually_edited: true,
                locked_fields,
                ..form
            })
            .await?;
        }
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}

pub async fn destroy(mut movement: BankMovement, request: Request) -> laravel::Result<Redirect> {
    let Actor(actor) = Actor::from_request(&request);
    let statement_id = movement.statement_id;
    let group_id = movement.transfer_group_id;
    let movement_id = movement.id;

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(movement {
            deleted_at: laravel::now(),
            transfer_group_id: None::<laravel::str::Uuid>,
        })
        .await?;
        if let Some(gid) = group_id {
            unlink_transfer_peers(gid, movement_id).await?;
        }
        if let Some(stmt_id) = statement_id {
            recompute_statement_total(stmt_id).await?;
        }
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}

fn restored_non_transfer_kind(m: &BankMovement) -> BankMovementKind {
    match m.kind {
        BankMovementKind::TransferIn | BankMovementKind::TransferOut => {
            if to_rust_decimal(&m.amount).is_sign_negative() {
                BankMovementKind::Expense
            } else {
                BankMovementKind::Income
            }
        }
        other => other,
    }
}

async fn unlink_transfer_peers(group_id: laravel::str::Uuid, exclude_id: i64) -> laravel::Result<()> {
    let peers = BankMovement::query()
        .filter(
            BankMovement::transfer_group_id.eq(group_id)
                & BankMovement::id.ne(exclude_id)
                & BankMovement::deleted_at.is_null(),
        )
        .get()
        .await?;

    for mut peer in peers {
        let locked = peer.locked_fields.0.iter().any(|l| l == "is_internal_transfer");
        let next_kind = if locked {
            peer.kind
        } else {
            restored_non_transfer_kind(&peer)
        };
        let next_internal = if locked { peer.is_internal_transfer } else { false };
        update!(peer {
            transfer_group_id: None::<laravel::str::Uuid>,
            is_internal_transfer: next_internal,
            kind: next_kind,
        })
        .await?;
    }
    Ok(())
}
