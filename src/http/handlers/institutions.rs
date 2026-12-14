//! Instituições (bancos, corretoras, exchanges, carteiras). Listadas na tela de contas.

use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Sometimes, ValidRequest};

use crate::actions::manual_edit;
use crate::audit;
use crate::http::actor::Actor;
use crate::models::{Institution, InstitutionKind, Origin};

#[laravel::input(fills = Institution)]
#[validate(anyone)]
pub struct NewInstitution {
    #[validate(required, max_length(120))]
    pub name: String,
    pub kind: InstitutionKind,
    #[validate(required, min_length(2), max_length(2))]
    pub country: String,
    #[validate(max_length(2000))]
    pub notes: Option<String>,
}

#[laravel::input(fills = Institution)]
#[validate(anyone)]
pub struct EditInstitution {
    #[validate(required, max_length(120))]
    pub name: Sometimes<String>,
    pub kind: Sometimes<InstitutionKind>,
    #[validate(required, min_length(2), max_length(2))]
    pub country: Sometimes<String>,
    #[validate(max_length(2000))]
    pub notes: Sometimes<Option<String>>,
}

impl EditInstitution {
    fn sent_fields(&self) -> Vec<&'static str> {
        [
            ("name", self.name.is_missing()),
            ("kind", self.kind.is_missing()),
            ("country", self.country.is_missing()),
            ("notes", self.notes.is_missing()),
        ]
        .into_iter()
        .filter_map(|(field, missing)| (!missing).then_some(field))
        .collect()
    }
}

pub async fn store(input: ValidRequest<NewInstitution>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        create!(Institution {
            origin: Origin::Manual,
            ..form
        })
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}

pub async fn update(mut institution: Institution, input: ValidRequest<EditInstitution>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    if institution.deleted_at.is_some() {
        return Err(laravel::abort(404));
    }
    let locked_fields = manual_edit::lock(&institution.locked_fields, &form.sent_fields());

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(institution {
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

pub async fn destroy(mut institution: Institution, request: Request) -> laravel::Result<Redirect> {
    let Actor(actor) = Actor::from_request(&request);

    db::transaction(async |tx| {
        audit::set_actor(tx, &actor, Origin::Manual).await?;
        update!(institution {
            deleted_at: laravel::now()
        })
        .await?;
        Ok(())
    })
    .await?;

    Ok(Redirect::back())
}
