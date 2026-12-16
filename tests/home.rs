use app::models::{
    Account, AccountKind, Asset, AssetClass, B3PositionSnapshot, ImportBatch, ImportKind, Institution, InstitutionKind,
    SnapshotSheet,
};
use app::testing::via_proxy;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::civil::date;

#[laravel::test]
async fn empty_overview_does_not_invent_history(app: Application) {
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Overview")
        .equals("total", "0")
        .equals("history", json!([]))
        .equals("transactions", json!([]));
}

#[laravel::test]
async fn overview_uses_only_prices_known_by_each_day_and_lists_four_latest_entries(app: Application) {
    let bank = create!(Institution {
        name: "Exemplo",
        kind: InstitutionKind::Bank
    })
    .await
    .unwrap();
    let account = create!(Account {
        name: "Conta",
        institution_id: bank.id,
        kind: AccountKind::Checking
    })
    .await
    .unwrap();
    let asset = create!(Asset {
        symbol: "EXMP3",
        name: "Exemplo",
        class: AssetClass::Stock
    })
    .await
    .unwrap();
    via_proxy(app.post("/transactions")).json(json!({
        "kind":"buy", "account_id":account.id, "asset_id":asset.id, "quantity":"10", "unit_price":"5","trade_date":"2026-01-01"
    })).await.assert_redirect();
    for (day, kind, amount) in [
        ("02", "contribution", "100"),
        ("04", "withdrawal", "10"),
        ("05", "balance_adjustment", "-5"),
        ("06", "contribution", "1"),
    ] {
        via_proxy(app.post("/transactions"))
            .json(json!({
                "account_id":account.id,"kind":kind,"gross_amount":amount,"trade_date":format!("2026-01-{day}")
            }))
            .await
            .assert_redirect();
    }
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("total", "86")
        .equals("history.4.value", "136")
        .equals("history.4.estimated", true);
    let batch = create!(ImportBatch {
        kind: ImportKind::B3Position,
        file_name: "exemplo.xlsx",
        file_sha256: "teste",
        created_by: "alice"
    })
    .await
    .unwrap();
    for (day, price) in [(3, 7), (5, 8)] {
        create!(B3PositionSnapshot {
            import_batch_id: batch.id,
            sheet: SnapshotSheet::Stocks,
            code: "EXMP3",
            quantity: Decimal::from(10),
            snapshot_on: date(2026, 1, day),
            close_price: Decimal::from(price)
        })
        .await
        .unwrap();
    }
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Overview")
        .equals("cash", "86")
        .equals("total", "166")
        .equals("history.0.value", "50")
        .equals("history.0.estimated", true)
        .equals("history.1.value", "150")
        .equals("history.2.value", "170")
        .equals("history.3.value", "160")
        .equals("history.4.value", "165")
        .equals("history.5.estimated", false)
        .equals("history.5.value", "166")
        .equals("transactions.0.trade_date", "2026-01-06")
        .equals("transactions.3.trade_date", "2026-01-02")
        .missing("transactions.4");
}

#[laravel::test]
async fn total_counts_bank_accounts_and_savings_once_and_subtracts_card_debt(app: Application) {
    use app::models::{BankMovement, BankMovementKind, MovementStatus, Transaction, TransactionKind};

    let bank = create!(Institution {
        name: "Banco Exemplo",
        kind: InstitutionKind::Bank
    })
    .await
    .unwrap();
    let account = |name: &'static str, kind: AccountKind| async move {
        create!(Account {
            name,
            institution_id: bank.id,
            kind
        })
        .await
        .unwrap()
    };
    let checking = account("Conta Exemplo", AccountKind::Checking).await;
    let savings = account("Cofrinho Viagem", AccountKind::Savings).await;
    let card = account("Cartão Exemplo", AccountKind::CreditCard).await;
    let manual = account("Conta manual", AccountKind::Checking).await;

    // Saldo inicial manual da conta que hoje vem do extrato: não pode somar de novo.
    create!(Transaction {
        account_id: checking.id,
        kind: TransactionKind::InitialBalance,
        trade_date: date(2026, 11, 1),
        gross_amount: Decimal::from(5000)
    })
    .await
    .unwrap();
    create!(Transaction {
        account_id: manual.id,
        kind: TransactionKind::Contribution,
        trade_date: date(2026, 11, 1),
        gross_amount: Decimal::from(100)
    })
    .await
    .unwrap();

    let movement = |account_id: i64, on, amount: &str, status: MovementStatus, opening: bool, key: &str| {
        let amount: Decimal = amount.parse().unwrap();
        let key = key.to_string();
        async move {
            create!(BankMovement {
                account_id,
                kind: if opening {
                    BankMovementKind::Adjustment
                } else {
                    BankMovementKind::Expense
                },
                status,
                posted_on: on,
                amount,
                description_original: "Movimento",
                description_normalized: "movimento",
                category: opening.then(|| "opening_balance".to_string()),
                dedupe_key: key,
            })
            .await
            .unwrap()
        }
    };
    movement(
        checking.id,
        date(2026, 11, 9),
        "300",
        MovementStatus::Posted,
        true,
        "c-open",
    )
    .await;
    movement(
        checking.id,
        date(2026, 11, 10),
        "-94.50",
        MovementStatus::Posted,
        false,
        "c-1",
    )
    .await;
    // Pendente em conta corrente ainda não saiu do saldo.
    movement(
        checking.id,
        date(2026, 11, 11),
        "-10",
        MovementStatus::Pending,
        false,
        "c-2",
    )
    .await;
    // Cofrinho: um único lançamento de saldo, datado no dia da sincronização.
    movement(
        savings.id,
        date(2026, 12, 15),
        "7656.19",
        MovementStatus::Posted,
        true,
        "s-open",
    )
    .await;
    movement(card.id, date(2026, 11, 20), "-50", MovementStatus::Posted, false, "k-1").await;
    // Parcela futura do cartão já é dívida.
    movement(
        card.id,
        date(2027, 1, 10),
        "-26.33",
        MovementStatus::Pending,
        false,
        "k-2",
    )
    .await;
    let mut deleted = movement(
        checking.id,
        date(2026, 11, 12),
        "-999",
        MovementStatus::Posted,
        false,
        "c-3",
    )
    .await;
    laravel::model::update!(deleted {
        deleted_at: laravel::now()
    })
    .await
    .unwrap();

    // contas 205,50 + cofrinho 7.656,19 + manual 100 = 7.961,69; cartão −76,33.
    // O cofrinho e o saldo anterior ao extrato já existiam no primeiro ponto: sem salto na sincronização.
    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Overview")
        .equals("cash", "7961.69")
        .equals("card_debt", "-76.33")
        .equals("invested", "0")
        .equals("total", "7885.36")
        .equals("history.0.date", "2026-11-01")
        .equals("history.0.value", "8056.19")
        .equals("history.1.value", "7961.69")
        .equals("history.2.value", "7911.69")
        .equals("history.3.value", "7885.36")
        .missing("history.4");
}
