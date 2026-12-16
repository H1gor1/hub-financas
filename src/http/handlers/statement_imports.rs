//! Upload múltiplo e prévia de extratos bancários e faturas (OFX, CSV e PDF).

use laravel::http::UploadedFile;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::{ValidRequest, invalid};
use serde::Serialize;

use crate::http::actor::Actor;
use crate::models::{Account, ImportBatch, ImportKind, ImportRow};
use crate::services::statements::get_owner_name;
use crate::services::statements::preview::{self, PreviewOptions, StatementBatchSummary, StatementUpload};

const MAX_STATEMENT_FILE_BYTES: usize = 10 * 1024 * 1024;

#[laravel::input]
#[validate(anyone)]
pub struct NewStatementImport {
    #[validate(required, min_items(1), max_items(50))]
    pub files: Vec<UploadedFile>,
    #[validate(exists(Account::id))]
    pub account_id: Option<i64>,
    #[validate(max_length(160))]
    pub owner_name: Option<String>,
}

#[laravel::query]
pub struct PreviewQuery {
    #[default]
    pub group: String,
}

#[derive(Serialize)]
struct BatchWithRows {
    batch: ImportBatch,
    rows: Vec<ImportRow>,
}

pub async fn index() -> laravel::Result<Page> {
    let batches = ImportBatch::query()
        .filter(ImportBatch::kind.eq(ImportKind::BankStatement))
        .order_by(ImportBatch::id.desc())
        .limit(40)
        .get()
        .await?;
    let accounts = Account::query()
        .filter(Account::deleted_at.is_null())
        .order_by(Account::name)
        .get()
        .await?;
    let owner_name = get_owner_name().await?;

    Ok(inertia::render(
        "Statements/Import",
        props! { batches, accounts, owner_name },
    ))
}

pub async fn store(input: ValidRequest<NewStatementImport>) -> laravel::Result<Redirect> {
    let (form, request) = input.into_parts();
    let Actor(actor) = Actor::from_request(&request);

    if form.files.is_empty() {
        invalid!(files => "Selecione ao menos um arquivo de extrato ou fatura (OFX, CSV ou PDF).");
    }

    if let Some(acc_id) = form.account_id {
        if form.files.len() > 1 {
            invalid!(account_id => "Escolha uma conta específica apenas ao enviar um único arquivo; para vários arquivos use detecção automática.");
        }
        let active_exists = Account::query()
            .filter(Account::id.eq(acc_id) & Account::deleted_at.is_null())
            .exists()
            .await?;
        if !active_exists {
            invalid!(account_id => "Conta selecionada não existe ou foi excluída.");
        }
    }

    let mut buffers: Vec<(String, Vec<u8>)> = Vec::with_capacity(form.files.len());
    for file in &form.files {
        let name = file.client_name().to_string();
        let ext = name.rsplit('.').next().map(str::to_ascii_lowercase).unwrap_or_default();
        if !matches!(ext.as_str(), "ofx" | "csv" | "pdf") {
            invalid!(files => format!("Extensão não suportada em `{name}`. Envie OFX, CSV ou PDF."));
        }
        let bytes = file.bytes().await?;
        if bytes.len() > MAX_STATEMENT_FILE_BYTES {
            invalid!(files => format!("Arquivo `{name}` excede o limite de 10 MB."));
        }
        buffers.push((name, bytes));
    }

    let uploads: Vec<StatementUpload<'_>> = buffers
        .iter()
        .map(|(name, bytes)| StatementUpload {
            file_name: name.as_str(),
            bytes: bytes.as_slice(),
        })
        .collect();

    let result = preview::preview_files(
        &uploads,
        PreviewOptions {
            account_id: form.account_id,
            owner_name: form.owner_name,
            actor,
        },
    )
    .await?;

    let Some(first) = result.batches.first() else {
        let details = result
            .failed_files
            .into_iter()
            .map(|(f, e)| format!("{f}: {e}"))
            .collect::<Vec<_>>()
            .join("; ");
        invalid!(files => format!("Nenhum arquivo pôde ser lido: {details}"));
    };

    if result.batches.len() > 1 {
        Ok(Redirect::to(format!(
            "/statements/imports/{}?group={}",
            first.id, result.upload_group_id
        )))
    } else {
        Ok(Redirect::to(format!("/statements/imports/{}", first.id)))
    }
}

pub async fn show(import_batch: ImportBatch, Query(query): Query<PreviewQuery>) -> laravel::Result<Page> {
    if import_batch.kind != ImportKind::BankStatement {
        return Err(laravel::abort(404));
    }

    let group_id = if !query.group.is_empty() {
        Some(query.group)
    } else {
        serde_json::from_value::<StatementBatchSummary>(import_batch.summary.clone())
            .ok()
            .map(|s| s.upload_group_id)
    };

    let batches = if let Some(ref gid) = group_id {
        let recent = ImportBatch::query()
            .filter(ImportBatch::kind.eq(ImportKind::BankStatement))
            .order_by(ImportBatch::id)
            .get()
            .await?;
        let matching: Vec<ImportBatch> = recent
            .into_iter()
            .filter(|b| b.summary.get("upload_group_id").and_then(|v| v.as_str()) == Some(gid.as_str()))
            .collect();
        if matching.is_empty() {
            vec![import_batch.clone()]
        } else {
            matching
        }
    } else {
        vec![import_batch.clone()]
    };

    let mut items = Vec::with_capacity(batches.len());
    for batch in batches {
        let rows = ImportRow::query()
            .filter(ImportRow::import_batch_id.eq(batch.id))
            .order_by(ImportRow::line)
            .get()
            .await?;
        items.push(BatchWithRows { batch, rows });
    }

    Ok(inertia::render(
        "Statements/Preview",
        props! {
            primary_batch => import_batch,
            items,
            group_id,
        },
    ))
}
