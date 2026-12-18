//! Importação da B3: upload → prévia → confirmar, e a fila de revisão.

use laravel::http::UploadedFile;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::{ValidRequest, invalid};

use crate::http::actor::Actor;
use crate::models::{Account, Asset, ImportBatch, ImportKind, ImportRow, ReviewStatus, TransactionKind};
use crate::services::import::divergence;
use crate::services::import::preview::{self, Upload};
use crate::services::import::review::{self, Resolution};

#[laravel::input]
#[validate(anyone)]
pub struct NewImport {
    #[validate(required, extensions("xlsx", "xls"), max_kilobytes(5120))]
    pub file: UploadedFile,
    pub kind: ImportKind,
    /// Obrigatória para Movimentação (a planilha não diz em que conta caiu).
    #[validate(exists(Account::id))]
    pub account_id: Option<i64>,
}

#[laravel::input]
#[validate(anyone)]
pub struct ResolveRow {
    /// `None` = ignorar a linha de propósito.
    pub kind: Option<TransactionKind>,
    #[validate(exists(Asset::id))]
    pub asset_id: Option<i64>,
}

pub async fn index() -> laravel::Result<Page> {
    let batches = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .limit(30)
        .get()
        .await?;
    let accounts = Account::query()
        .filter(Account::deleted_at.is_null())
        .order_by(Account::name)
        .get()
        .await?;
    let pending = ImportRow::query()
        .filter(ImportRow::review_status.eq(ReviewStatus::Pending))
        .count()
        .await?;

    Ok(inertia::render("Imports/Index", props! { batches, accounts, pending }))
}

pub async fn store(input: ValidRequest<NewImport>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    let bytes = form.file.bytes().await?;
    let upload = Upload {
        file_name: form.file.client_name(),
        bytes: &bytes,
        actor: &actor,
    };

    let batch = match form.kind {
        ImportKind::B3Movement => {
            let Some(account_id) = form.account_id else {
                invalid!(account_id => "Escolha a conta onde estas movimentações aconteceram.");
            };
            preview::movements(upload, account_id).await?
        }
        ImportKind::B3Position => preview::positions(upload).await?,
        ImportKind::Cotahist => invalid!(kind => "COTAHIST entra na fase 2."),
        ImportKind::BankStatement => invalid!(kind => "Use a tela de extratos bancários para este formato."),
    };

    match batch {
        Ok(batch) => Ok(Redirect::to(format!("/imports/{}", batch.id))),
        Err(error) => invalid!(file => error.to_string()),
    }
}

pub async fn show(import_batch: ImportBatch) -> laravel::Result<Page> {
    let rows = ImportRow::query()
        .filter(ImportRow::import_batch_id.eq(import_batch.id))
        .order_by(ImportRow::line)
        .get()
        .await?;
    let divergences = match import_batch.kind {
        ImportKind::B3Position => divergence::report(&import_batch, &rows).await?,
        _ => Vec::new(),
    };

    Ok(inertia::render(
        "Imports/Preview",
        props! { batch => import_batch, rows, divergences },
    ))
}

pub async fn confirm(import_batch: ImportBatch, request: Request) -> laravel::Result<Redirect> {
    let Actor(actor) = Actor::from_request(&request);
    let id = import_batch.id;
    crate::services::import::confirm::confirm(import_batch, &actor).await?;
    Ok(Redirect::to(format!("/imports/{id}")))
}

pub async fn review() -> laravel::Result<Page> {
    let rows = ImportRow::query()
        .filter(ImportRow::review_status.eq(ReviewStatus::Pending))
        .order_by(ImportRow::id)
        .get()
        .await?;
    let assets = Asset::query()
        .filter(Asset::deleted_at.is_null())
        .order_by(Asset::symbol)
        .get()
        .await?;

    Ok(inertia::render("Imports/Review", props! { rows, assets }))
}

pub async fn resolve(import_row: ImportRow, input: ValidRequest<ResolveRow>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);
    let resolution = match form.kind {
        Some(kind) => Resolution::Create {
            kind,
            asset_id: form.asset_id,
        },
        None => Resolution::Ignore,
    };

    review::resolve(import_row, resolution, &actor).await?;
    Ok(Redirect::back())
}
