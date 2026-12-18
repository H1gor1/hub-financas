//! Bonificação com fração na B3: a fração da unit é desmembrada em ON/PN, vai a leilão e vira dinheiro.
//! Planilha fictícia que reproduz a movimentação real (números iguais, nada copiado do arquivo da B3).

use app::models::{
    Account, AccountKind, Asset, ImportBatch, ImportRow, Institution, InstitutionKind, PositionDaily, RealizedGain,
    ReviewStatus, RowAction, Transaction,
};
use app::services::import::divergence;
use app::testing::via_proxy;
use laravel::http::client::Attachment;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use rust_xlsxwriter::Workbook;

const UNIT: &str = "KLBN11 - KLABIN S/A";
const ON: &str = "KLBN3 - KLABIN S/A";
const PN: &str = "KLBN4 - KLABIN S/A";

/// (Entrada/Saída, Data, Movimentação, Produto, Quantidade, Preço unitário, Valor) — `None` = "-".
type Line = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    f64,
    Option<f64>,
    Option<f64>,
);

const SETTLEMENT: Line = (
    "Credito",
    "16/10/2025",
    "Transferência - Liquidação",
    UNIT,
    15.0,
    Some(17.55),
    Some(263.25),
);
const BONUS: Line = ("Credito", "19/12/2025", "Bonificação em Ativos", UNIT, 0.15, None, None);
const FULL: [Line; 9] = [
    SETTLEMENT,
    BONUS,
    ("Debito", "23/12/2025", "Transferência", UNIT, 0.15, None, None),
    ("Credito", "23/12/2025", "Transferência", ON, 0.15, None, None),
    ("Credito", "23/12/2025", "Transferência", PN, 0.6, None, None),
    ("Debito", "22/01/2026", "Fração em Ativos", ON, 0.15, None, None),
    ("Debito", "22/01/2026", "Fração em Ativos", PN, 0.6, None, None),
    (
        "Credito",
        "24/02/2026",
        "Leilão de Fração",
        ON,
        0.15,
        Some(3.942),
        Some(0.59),
    ),
    (
        "Credito",
        "24/02/2026",
        "Leilão de Fração",
        PN,
        0.6,
        Some(3.943),
        Some(2.36),
    ),
];

#[laravel::test]
async fn fraction_chain_ends_with_unit_intact_no_residue_and_auction_cash(app: Application) {
    let account = account().await;
    let batch = upload(&app, &movements(&FULL), account.id).await;
    confirm(&app, &batch).await;

    assert_eq!(quantity("KLBN11").await, dec!(15));
    assert_eq!(quantity("KLBN3").await, dec!(0), "fração não vira posição residual");
    assert_eq!(quantity("KLBN4").await, dec!(0), "fração não vira posição residual");
    for symbol in ["KLBN11", "KLBN3", "KLBN4"] {
        assert_eq!(asset(symbol).await.ledger_error, None, "{symbol} sem erro no livro");
    }

    let gains = RealizedGain::query().get().await.unwrap();
    assert_eq!(gains.len(), 2, "uma venda por leilão");
    let proceeds: Decimal = gains.iter().map(|g| number(&g.net_proceeds)).sum();
    assert_eq!(proceeds, dec!(2.95), "caixa do leilão: 0,59 + 2,36");

    // A fração saiu da unit a preço médio (custo da bonificação = zero, regra de sempre) e esse custo
    // foi inteiro para ON/PN: nada some nem aparece no caminho.
    let unit = latest(asset("KLBN11").await.id).await;
    let fraction_cost: Decimal = gains.iter().map(|g| number(&g.cost)).sum();
    let removed = dec!(263.25) - number(&unit.total_cost);
    assert_eq!(
        removed.round_dp(6),
        (dec!(0.15) * dec!(263.25) / dec!(15.15)).round_dp(6)
    );
    assert_eq!(fraction_cost.round_dp(6), removed.round_dp(6));

    let entries = Transaction::query().count().await.unwrap();
    assert_eq!(
        entries, 7,
        "\"Fração em Ativos\" só informa; as outras 7 linhas viram lançamento"
    );
}

#[laravel::test]
async fn editing_the_bonus_cost_flows_to_the_auctioned_fraction(app: Application) {
    let account = account().await;
    let batch = upload(&app, &movements(&FULL), account.id).await;
    confirm(&app, &batch).await;

    // Custo atribuído pela empresa informado depois: R$ 10 por unit bonificada.
    let bonus = Transaction::query()
        .filter(Transaction::kind.eq(app::models::TransactionKind::Bonus))
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.patch(format!("/transactions/{}", bonus.id)))
        .json(json!({ "unit_price": "10" }))
        .await
        .assert_redirect();

    let fraction_cost: Decimal = RealizedGain::query()
        .get()
        .await
        .unwrap()
        .iter()
        .map(|g| number(&g.cost))
        .sum();
    let expected = dec!(0.15) * (dec!(263.25) + dec!(1.5)) / dec!(15.15);
    assert_eq!(fraction_cost.round_dp(6), expected.round_dp(6));
}

#[laravel::test]
async fn reimporting_after_the_fix_adds_only_the_lines_ignored_before(app: Application) {
    let account = account().await;

    // Antes da correção só a compra e a bonificação viravam lançamento; o resto ia para a revisão.
    let old = upload(&app, &movements(&[SETTLEMENT, BONUS]), account.id).await;
    confirm(&app, &old).await;
    let legacy = upload(&app, &movements(&FULL), account.id).await;
    simulate_old_review_queue(&legacy).await;
    assert_eq!(
        quantity("KLBN11").await,
        dec!(15.15),
        "o caso real: 15,15 contra 15 na B3"
    );

    let fixed = upload(&app, &movements(&FULL), account.id).await;
    let actions: Vec<RowAction> = rows(&fixed).await.iter().map(|row| row.action).collect();
    assert_eq!(
        actions,
        [
            RowAction::Duplicate,
            RowAction::Duplicate,
            RowAction::New,
            RowAction::New,
            RowAction::New,
            RowAction::Duplicate,
            RowAction::Duplicate,
            RowAction::New,
            RowAction::New,
        ]
    );
    confirm(&app, &fixed).await;

    assert_eq!(Transaction::query().count().await.unwrap(), 7);
    assert_eq!(quantity("KLBN11").await, dec!(15));
    assert_eq!(quantity("KLBN3").await, dec!(0));
    assert_eq!(quantity("KLBN4").await, dec!(0));
    let pending = ImportRow::query()
        .filter(ImportRow::review_status.eq(ReviewStatus::Pending))
        .count()
        .await
        .unwrap();
    assert_eq!(pending, 0, "a fila antiga é resolvida pelas linhas agora reconhecidas");

    let again = upload(&app, &movements(&FULL), account.id).await;
    assert!(rows(&again).await.iter().all(|row| row.action == RowAction::Duplicate));
    confirm(&app, &again).await;
    assert_eq!(Transaction::query().count().await.unwrap(), 7, "nada duplicado");
}

#[laravel::test]
async fn position_newer_than_last_movement_hints_missing_import(app: Application) {
    let account = account().await;
    let batch = upload(&app, &movements(&FULL), account.id).await;
    confirm(&app, &batch).await;

    let file = positions(&[("KLBN11", 20.0), ("KLBN3", 0.0)]);
    via_proxy(app.post("/imports"))
        .attach("file", Attachment::from_data(file, "posicao.xlsx"))
        .form([("kind", "b3_position")])
        .await
        .assert_redirect();
    let batch = latest_batch().await;

    let report = divergence::report(&batch, &rows(&batch).await).await.unwrap();
    let unit = report.iter().find(|d| d.code == "KLBN11").unwrap();
    assert!(!unit.matches);
    assert_eq!(unit.missing_since.map(|d| d.to_string()).as_deref(), Some("2026-02-24"));
    let on = report.iter().find(|d| d.code == "KLBN3").unwrap();
    assert!(on.matches);
    assert_eq!(on.missing_since, None, "só quando o calculado é menor");
}

#[laravel::test]
async fn custody_transfer_of_two_classes_on_the_same_day_keeps_each_average_price(app: Application) {
    const TAEE11: &str = "TAEE11 - TRANSMISSORA ALIANCA DE ENERGIA ELETRICA S.A.";
    const TAEE4: &str = "TAEE4 - TRANSMISSORA ALIANCA DE ENERGIA ELETRICA S.A.";
    let account = account().await;
    let lines: [Line; 6] = [
        (
            "Credito",
            "10/03/2025",
            "Transferência - Liquidação",
            TAEE11,
            10.0,
            Some(35.0),
            Some(350.0),
        ),
        (
            "Credito",
            "10/03/2025",
            "Transferência - Liquidação",
            TAEE4,
            30.0,
            Some(12.0),
            Some(360.0),
        ),
        ("Debito", "05/05/2025", "Transferência", TAEE11, 10.0, None, None),
        ("Credito", "05/05/2025", "Transferência", TAEE11, 10.0, None, None),
        ("Debito", "05/05/2025", "Transferência", TAEE4, 30.0, None, None),
        ("Credito", "05/05/2025", "Transferência", TAEE4, 30.0, None, None),
    ];
    let batch = upload(&app, &movements(&lines), account.id).await;
    confirm(&app, &batch).await;

    for (symbol, qty, cost) in [("TAEE11", dec!(10), dec!(350)), ("TAEE4", dec!(30), dec!(360))] {
        let asset = asset(symbol).await;
        assert_eq!(asset.ledger_error, None, "{symbol} sem erro no livro");
        let position = latest(asset.id).await;
        assert_eq!(number(&position.quantity), qty, "{symbol}");
        assert_eq!(
            number(&position.total_cost).round_dp(6),
            cost,
            "{symbol}: troca de custódia não mistura PM"
        );
    }
}

// --- apoio ---------------------------------------------------------------

/// Uma prévia antiga confirmada com as linhas desconhecidas pendentes de revisão.
async fn simulate_old_review_queue(batch: &ImportBatch) {
    for mut row in rows(batch).await {
        if row.action == RowAction::New || row.message.is_some() {
            update!(row {
                action: RowAction::Unrecognized,
                review_status: ReviewStatus::Pending
            })
            .await
            .unwrap();
        }
    }
    let mut batch = batch.clone();
    update!(batch {
        status: app::models::ImportStatus::Confirmed
    })
    .await
    .unwrap();
}

fn movements(lines: &[Line]) -> Vec<u8> {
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
    for (i, (dir, date, kind, product, qty, price, value)) in lines.iter().enumerate() {
        let line = i as u32 + 1;
        sheet
            .write_row(line, 0, [*dir, *date, *kind, *product, "CORRETORA FICTICIA S.A."])
            .unwrap();
        sheet.write_number(line, 5, *qty).unwrap();
        for (col, cell) in [(6, price), (7, value)] {
            match cell {
                Some(number) => sheet.write_number(line, col, *number).unwrap(),
                None => sheet.write_string(line, col, "-").unwrap(),
            };
        }
    }
    workbook.save_to_buffer().unwrap()
}

fn positions(lines: &[(&str, f64)]) -> Vec<u8> {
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
    for (i, (code, qty)) in lines.iter().enumerate() {
        let line = i as u32 + 1;
        sheet
            .write_row(line, 0, ["PRODUTO FICTICIO", "CORRETORA FICTICIA S.A.", code])
            .unwrap();
        sheet.write_row(line, 3, [*qty, 10.0, qty * 10.0]).unwrap();
    }
    workbook.save_to_buffer().unwrap()
}

async fn upload(app: &Application, file: &[u8], account_id: i64) -> ImportBatch {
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

async fn asset(symbol: &str) -> Asset {
    Asset::query()
        .filter(Asset::symbol.eq(symbol))
        .first()
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("ativo {symbol} cadastrado"))
}

async fn latest(asset_id: i64) -> PositionDaily {
    PositionDaily::query()
        .filter(PositionDaily::asset_id.eq(asset_id) & PositionDaily::account_id.is_null())
        .order_by(PositionDaily::on_date.desc())
        .first()
        .await
        .unwrap()
        .expect("posição calculada")
}

async fn quantity(symbol: &str) -> Decimal {
    number(&latest(asset(symbol).await.id).await.quantity)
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

fn number(value: &laravel::numeric::Decimal) -> Decimal {
    value.to_string().parse::<Decimal>().unwrap().normalize()
}
