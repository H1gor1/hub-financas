//! Importação da B3 via HTTP: prévia → confirmar → revisão. Planilhas fictícias geradas em memória.

use app::models::{
    Account, AccountKind, Asset, AssetClass, B3PositionSnapshot, ImportBatch, ImportRow, Institution, InstitutionKind,
    Origin, ReviewStatus, RowAction, SnapshotSheet, Transaction,
};
use app::services::import::divergence;
use app::testing::via_proxy;
use laravel::http::client::Attachment;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use rust_xlsxwriter::Workbook;

const PRODUCT: &str = "ABCD3 - EMPRESA FICTICIA S.A.";

#[laravel::test]
async fn reimport_same_file_is_all_duplicate(app: Application) {
    let account = account().await;
    let file = movements(&[buy("02/01/2026", 100.0, 10.0), buy("05/01/2026", 50.0, 12.0)]);

    let first = upload_movements(&app, &file, account.id).await;
    confirm(&app, &first).await;
    assert_eq!(Transaction::query().count().await.unwrap(), 2);

    let second = upload_movements(&app, &file, account.id).await;
    assert!(second.summary["already_confirmed"].as_bool().unwrap());
    assert!(rows(&second).await.iter().all(|row| row.action == RowAction::Duplicate));

    confirm(&app, &second).await;
    assert_eq!(Transaction::query().count().await.unwrap(), 2);
}

#[laravel::test]
async fn two_identical_buys_create_two_transactions(app: Application) {
    let account = account().await;
    let file = movements(&[buy("02/01/2026", 100.0, 10.0), buy("02/01/2026", 100.0, 10.0)]);

    let batch = upload_movements(&app, &file, account.id).await;
    assert!(rows(&batch).await.iter().all(|row| row.action == RowAction::New));
    confirm(&app, &batch).await;

    assert_eq!(Transaction::query().count().await.unwrap(), 2);
}

#[laravel::test]
async fn changed_row_respects_locked_fields(app: Application) {
    let account = account().await;
    let batch = upload_movements(&app, &movements(&[buy("02/01/2026", 100.0, 10.0)]), account.id).await;
    confirm(&app, &batch).await;

    let entry = Transaction::query().first().await.unwrap().unwrap();
    via_proxy(app.patch(format!("/transactions/{}", entry.id)))
        .json(json!({ "unit_price": "11" }))
        .await
        .assert_redirect();

    // A corretora corrigiu a nota: mesmo dia, mesmo papel, preço e valor novos.
    let corrected = upload_movements(&app, &movements(&[buy("02/01/2026", 100.0, 12.0)]), account.id).await;
    let row = rows(&corrected).await.remove(0);
    assert_eq!(row.action, RowAction::ManualConflict);
    confirm(&app, &corrected).await;

    let entry = Transaction::find(entry.id).await.unwrap().unwrap();
    assert_eq!(
        number(&entry.unit_price),
        Some("11".parse().unwrap()),
        "campo editado à mão fica como está"
    );
    assert_eq!(
        number(&entry.gross_amount),
        Some("1200".parse().unwrap()),
        "campo livre recebe o valor novo"
    );
}

#[laravel::test]
async fn unknown_kind_goes_to_review_queue(app: Application) {
    let account = account().await;
    let batch = upload_movements(&app, &movements(&[unknown("20/01/2026")]), account.id).await;
    assert_eq!(rows(&batch).await[0].action, RowAction::Unrecognized);

    confirm(&app, &batch).await;

    let row = rows(&batch).await.remove(0);
    assert_eq!(row.review_status, ReviewStatus::Pending);
    assert_eq!(
        Transaction::query().count().await.unwrap(),
        0,
        "nada é criado sem decisão do usuário"
    );
    via_proxy(app.get("/imports/review"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Imports/Review")
        .has("rows");
}

#[laravel::test]
async fn resolving_review_item_creates_transaction_with_origin_import_b3(app: Application) {
    let account = account().await;
    let batch = upload_movements(&app, &movements(&[unknown("20/01/2026")]), account.id).await;
    confirm(&app, &batch).await;
    let row = rows(&batch).await.remove(0);

    via_proxy(app.post(format!("/import-rows/{}/resolve", row.id)))
        .json(json!({ "kind": "dividend", "asset_id": null }))
        .await
        .assert_redirect();

    let row = ImportRow::find(row.id).await.unwrap().unwrap();
    assert_eq!(row.review_status, ReviewStatus::Resolved);
    let entry = Transaction::find(row.transaction_id.expect("linha ligada ao lançamento"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(entry.origin, Origin::ImportB3);
    assert_eq!(entry.account_id, account.id);
    assert_eq!(number(&entry.gross_amount), Some("9.9".parse().unwrap()));
}

#[laravel::test]
async fn position_preview_reports_incomplete_sheet_and_saves_fixed_income_at_curve(app: Application) {
    let mut workbook = Workbook::new();
    let etf = workbook.add_worksheet();
    etf.set_name("ETF").unwrap();
    etf.write_row(0, 0, ["Código de Negociação", "Quantidade"]).unwrap();

    let fixed = workbook.add_worksheet();
    fixed.set_name("Renda Fixa").unwrap();
    fixed
        .write_row(
            0,
            0,
            [
                "Código",
                "Quantidade",
                "Preço Atualizado MTM",
                "Valor Atualizado MTM",
                "Preço Atualizado CURVA",
                "Valor Atualizado CURVA",
            ],
        )
        .unwrap();
    fixed.write_string(1, 0, "CDB-FICT").unwrap();
    fixed.write_row(1, 1, [2.0, 900.0, 1800.0, 1000.25, 2000.5]).unwrap();

    let file = workbook.save_to_buffer().unwrap();
    via_proxy(app.post("/imports"))
        .attach("file", Attachment::from_data(file, "posicao.xlsx"))
        .form([("kind", "b3_position")])
        .await
        .assert_redirect();

    let batch = latest_batch().await;
    via_proxy(app.get(format!("/imports/{}", batch.id)))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Imports/Preview")
        .equals(
            "batch.summary.ignored_sheets.0",
            "ETF — coluna obrigatória ausente: Preço de Fechamento",
        );
    confirm(&app, &batch).await;

    let snapshots = B3PositionSnapshot::query().get().await.unwrap();
    assert_eq!(snapshots.len(), 1);
    let snapshot = &snapshots[0];
    assert_eq!(snapshot.sheet, SnapshotSheet::FixedIncome);
    assert_eq!(snapshot.code, "CDB-FICT");
    assert_eq!(number(&snapshot.close_price), Some("1000.25".parse().unwrap()));
    assert_eq!(number(&snapshot.market_value), Some("2000.5".parse().unwrap()));
}

#[laravel::test]
async fn position_import_reports_divergence(app: Application) {
    let account = account().await;
    let batch = upload_movements(&app, &movements(&[buy("02/01/2026", 100.0, 10.0)]), account.id).await;
    confirm(&app, &batch).await;

    let file = positions(&[("ABCD3", 90.0), ("WXYZ11", 10.0)]);
    via_proxy(app.post("/imports"))
        .attach("file", Attachment::from_data(file, "posicao.xlsx"))
        .form([("kind", "b3_position")])
        .await
        .assert_redirect();
    let batch = latest_batch().await;

    let report = divergence::report(&batch, &rows(&batch).await).await.unwrap();
    let abcd = report.iter().find(|d| d.code == "ABCD3").unwrap();
    assert!(!abcd.matches);
    assert_eq!(abcd.computed_quantity.as_deref(), Some("100"));
    let unknown = report.iter().find(|d| d.code == "WXYZ11").unwrap();
    assert_eq!(unknown.computed_quantity, None);

    via_proxy(app.get(format!("/imports/{}", batch.id)))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Imports/Preview")
        .has("divergences");
}

#[laravel::test]
async fn movement_identity_and_file_warning_are_scoped_to_the_account(app: Application) {
    let a = account().await;
    let b = account().await;
    let file = movements(&[buy("02/01/2026", 100.0, 10.0)]);
    let first = upload_movements(&app, &file, a.id).await;
    confirm(&app, &first).await;

    let second = upload_movements(&app, &file, b.id).await;
    assert_eq!(second.summary["already_confirmed"], false);
    assert_eq!(rows(&second).await[0].action, RowAction::New);
    confirm(&app, &second).await;
    let correction = upload_movements(&app, &movements(&[buy("02/01/2026", 100.0, 12.0)]), b.id).await;
    confirm(&app, &correction).await;

    let entries = Transaction::query().order_by(Transaction::id).get().await.unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].account_id, a.id);
    assert_eq!(number(&entries[0].unit_price), Some(10.into()));
    assert_eq!(entries[1].account_id, b.id);
    assert_eq!(number(&entries[1].unit_price), Some(12.into()));
}

#[laravel::test]
async fn confirmation_rechecks_overlapping_previews(app: Application) {
    let account = account().await;
    let file = movements(&[buy("02/01/2026", 100.0, 10.0)]);
    let first = upload_movements(&app, &file, account.id).await;
    let second = upload_movements(&app, &file, account.id).await;
    assert_eq!(rows(&second).await[0].action, RowAction::New);
    confirm(&app, &first).await;
    confirm(&app, &second).await;
    assert_eq!(Transaction::query().count().await.unwrap(), 1);
    assert_eq!(rows(&second).await[0].action, RowAction::Duplicate);
    assert_eq!(latest_batch().await.summary["counts"]["duplicate"], 1);
}

#[laravel::test]
async fn review_queues_once_and_resolves_legacy_duplicates_only_once(app: Application) {
    let account = account().await;
    let file = movements(&[unknown("20/01/2026")]);
    let first = upload_movements(&app, &file, account.id).await;
    confirm(&app, &first).await;
    let second = upload_movements(&app, &file, account.id).await;
    assert_eq!(rows(&second).await[0].action, RowAction::Duplicate);
    confirm(&app, &second).await;
    let first_row = rows(&first).await.remove(0);
    let mut duplicate = rows(&second).await.remove(0);
    assert_eq!(first_row.review_status, ReviewStatus::Pending);
    assert_eq!(duplicate.review_status, ReviewStatus::NotNeeded);
    assert_eq!(duplicate.action, RowAction::Duplicate);

    // Simula uma fila antiga em que as duas linhas já estavam pendentes.
    update!(duplicate {
        review_status: ReviewStatus::Pending
    })
    .await
    .unwrap();
    for id in [first_row.id, duplicate.id] {
        via_proxy(app.post(format!("/import-rows/{id}/resolve")))
            .json(json!({"kind":"dividend","asset_id":null}))
            .await
            .assert_redirect();
    }
    let resolved = rows(&second).await.remove(0);
    assert_eq!(resolved.review_status, ReviewStatus::Resolved);
    assert_eq!(resolved.transaction_id, rows(&first).await[0].transaction_id);
    assert_eq!(Transaction::query().count().await.unwrap(), 1);
}

#[laravel::test]
async fn positions_group_by_symbol_and_movements_restore_deleted_assets(app: Application) {
    let account = account().await;
    let asset = create!(Asset {
        symbol: "abcd3",
        name: "Exemplo",
        class: AssetClass::Stock
    })
    .await
    .unwrap();
    let first = upload_movements(&app, &movements(&[buy("02/01/2026", 100.0, 10.0)]), account.id).await;
    confirm(&app, &first).await;
    let file = positions(&[("ABCD3", 40.0), ("abcd3", 60.0)]);
    via_proxy(app.post("/imports"))
        .attach("file", Attachment::from_data(file, "posicao.xlsx"))
        .form([("kind", "b3_position")])
        .await
        .assert_redirect();
    let position_batch = latest_batch().await;
    let positions = rows(&position_batch).await;
    let report = divergence::report(&position_batch, &positions).await.unwrap();
    assert_eq!(report.len(), 1);
    assert_eq!(report[0].b3_quantity, "100");
    assert!(report[0].matches);

    via_proxy(app.delete(format!("/assets/{}", asset.id)))
        .await
        .assert_redirect();
    let report = divergence::report(&position_batch, &positions).await.unwrap();
    assert_eq!(report[0].computed_quantity, None);
    let next = upload_movements(&app, &movements(&[buy("03/01/2026", 10.0, 10.0)]), account.id).await;
    confirm(&app, &next).await;
    assert_eq!(Asset::query().count().await.unwrap(), 1);
    assert!(Asset::find(asset.id).await.unwrap().unwrap().deleted_at.is_none());
    let report = divergence::report(&position_batch, &positions).await.unwrap();
    assert_eq!(report[0].computed_quantity.as_deref(), Some("110"));
}

// --- apoio ---------------------------------------------------------------

type Row = [&'static str; 4];

/// Compra liquidada: (data, quantidade, preço) → valor = quantidade × preço.
fn buy(date: &'static str, qty: f64, price: f64) -> (Row, [f64; 3]) {
    (
        ["Credito", date, "Transferência - Liquidação", PRODUCT],
        [qty, price, qty * price],
    )
}

/// Tipo que o sistema não conhece: tem que ir para a revisão.
fn unknown(date: &'static str) -> (Row, [f64; 3]) {
    (["Credito", date, "Cessão de Direitos", PRODUCT], [1.0, 9.9, 9.9])
}

fn movements(rows: &[(Row, [f64; 3])]) -> Vec<u8> {
    let header = [
        "Entrada/Saída",
        "Data",
        "Movimentação",
        "Produto",
        "Instituição",
        "Quantidade",
        "Preço unitário",
        "Valor da Operação",
    ];
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    sheet.set_name("Movimentação").unwrap();
    sheet.write_row(0, 0, header).unwrap();
    for (i, ([dir, date, kind, product], [qty, price, value])) in rows.iter().enumerate() {
        let line = i as u32 + 1;
        sheet
            .write_row(line, 0, [*dir, *date, *kind, *product, "CORRETORA FICTICIA S.A."])
            .unwrap();
        sheet.write_row(line, 5, [*qty, *price, *value]).unwrap();
    }
    workbook.save_to_buffer().unwrap()
}

fn positions(rows: &[(&str, f64)]) -> Vec<u8> {
    let header = [
        "Produto",
        "Instituição",
        "Código de Negociação",
        "Quantidade",
        "Preço de Fechamento",
        "Valor Atualizado",
    ];
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    sheet.set_name("Acoes").unwrap();
    sheet.write_row(0, 0, header).unwrap();
    for (i, (code, qty)) in rows.iter().enumerate() {
        let line = i as u32 + 1;
        sheet
            .write_row(line, 0, ["PRODUTO FICTICIO", "CORRETORA FICTICIA S.A.", code])
            .unwrap();
        sheet.write_row(line, 3, [*qty, 10.0, qty * 10.0]).unwrap();
    }
    workbook.save_to_buffer().unwrap()
}

async fn upload_movements(app: &Application, file: &[u8], account_id: i64) -> ImportBatch {
    via_proxy(app.post("/imports"))
        .attach("file", Attachment::from_data(file.to_vec(), "movimentacao.xlsx"))
        .form([("kind", "b3_movement"), ("account_id", &account_id.to_string())])
        .await
        .assert_redirect();
    latest_batch().await
}

async fn confirm(app: &Application, batch: &ImportBatch) {
    via_proxy(app.post(format!("/imports/{}/confirm", batch.id)))
        .await
        .assert_redirect();
}

async fn latest_batch() -> ImportBatch {
    ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .expect("lote criado")
}

async fn rows(batch: &ImportBatch) -> Vec<ImportRow> {
    ImportRow::query()
        .filter(ImportRow::import_batch_id.eq(batch.id))
        .order_by(ImportRow::line)
        .get()
        .await
        .unwrap()
}

async fn account() -> Account {
    let broker = create!(Institution {
        name: "Corretora",
        kind: InstitutionKind::BrBroker
    })
    .await
    .unwrap();
    create!(Account {
        institution_id: broker.id,
        name: "Investimentos",
        kind: AccountKind::Brokerage
    })
    .await
    .unwrap()
}

/// Compara pelo valor (o banco devolve 11.00000000).
fn number(value: &Option<laravel::numeric::Decimal>) -> Option<rust_decimal::Decimal> {
    value
        .as_ref()
        .map(|v| v.to_string().parse::<rust_decimal::Decimal>().unwrap().normalize())
}
