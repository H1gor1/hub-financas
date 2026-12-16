use app::models::{
    Account, AccountKind, AuditLog, BankMovement, BankMovementKind, Institution, InstitutionKind, MovementStatus,
    Transaction, TransactionKind,
};
use app::testing::via_proxy;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::civil::{Date, date};

#[laravel::test]
async fn create_account_requires_institution(app: Application) {
    via_proxy(app.post("/accounts"))
        .json(json!({ "institution_id": 999, "name": "Conta", "currency": "BRL", "kind": "brokerage" }))
        .await
        .assert_invalid(&["institution_id"]);

    assert_eq!(Account::query().count().await.unwrap(), 0);
}

#[laravel::test]
async fn editing_marks_field_locked_and_manual(app: Application) {
    let broker = create!(Institution {
        name: "Corretora",
        kind: InstitutionKind::BrBroker
    })
    .await
    .unwrap();
    let account = create!(Account {
        institution_id: broker.id,
        name: "Antigo",
        kind: AccountKind::Brokerage
    })
    .await
    .unwrap();

    via_proxy(app.patch(format!("/accounts/{}", account.id)))
        .json(json!({ "name": "Novo" }))
        .await
        .assert_redirect();

    let account = Account::find(account.id).await.unwrap().expect("conta existe");
    assert_eq!(account.name, "Novo");
    assert!(account.manually_edited);
    assert_eq!(account.locked_fields.0, ["name"]);

    let audit = AuditLog::query()
        .filter(AuditLog::table_name.eq("accounts") & AuditLog::field.eq("name"))
        .first()
        .await
        .unwrap()
        .expect("edição auditada");
    assert_eq!(audit.actor, app::testing::ALLOWED_USER);
    assert_eq!(audit.origin, "manual");
}

#[laravel::test]
async fn accounts_page_uses_the_same_balance_rule_as_the_overview(app: Application) {
    let bank = create!(Institution {
        name: "Banco Exemplo",
        kind: InstitutionKind::Bank
    })
    .await
    .unwrap();
    let account = |name: &'static str, kind| {
        let institution_id = bank.id;
        async move {
            create!(Account {
                name,
                institution_id,
                kind
            })
            .await
            .unwrap()
        }
    };
    let checking = account("Conta Exemplo", AccountKind::Checking).await;
    let savings = account("Caixinha", AccountKind::Savings).await;
    let card = account("Cartão Exemplo", AccountKind::CreditCard).await;
    let manual = account("Conta manual", AccountKind::Checking).await;

    // Saldo manual de conta que hoje vem do extrato não conta de novo.
    for (account_id, amount) in [(checking.id, 5000), (manual.id, 100)] {
        create!(Transaction {
            account_id,
            kind: TransactionKind::InitialBalance,
            trade_date: date(2026, 11, 1),
            gross_amount: Decimal::from(amount)
        })
        .await
        .unwrap();
    }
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
    movement(
        checking.id,
        date(2026, 11, 11),
        "-10",
        MovementStatus::Pending,
        false,
        "c-2",
    )
    .await;
    movement(
        savings.id,
        date(2026, 12, 15),
        "3742.19",
        MovementStatus::Posted,
        true,
        "s-open",
    )
    .await;
    movement(card.id, date(2026, 11, 20), "-50", MovementStatus::Posted, false, "k-1").await;
    movement(
        card.id,
        date(2027, 1, 10),
        "-26.33",
        MovementStatus::Pending,
        false,
        "k-2",
    )
    .await;

    via_proxy(app.get("/accounts"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Accounts/Index")
        .equals(&format!("balances.{}", checking.id), "205.5")
        .equals(&format!("balances.{}", savings.id), "3742.19")
        .equals(&format!("balances.{}", card.id), "-76.33")
        .equals(&format!("balances.{}", manual.id), "100")
        .equals("statement_accounts", json!([checking.id, savings.id, card.id]));
}

async fn movement(account_id: i64, on: Date, amount: &str, status: MovementStatus, opening: bool, key: &str) {
    create!(BankMovement {
        account_id,
        kind: if opening {
            BankMovementKind::Adjustment
        } else {
            BankMovementKind::Expense
        },
        status,
        posted_on: on,
        amount: amount.parse::<Decimal>().unwrap(),
        description_original: "Movimento",
        description_normalized: "movimento",
        category: opening.then(|| "opening_balance".to_string()),
        dedupe_key: key,
    })
    .await
    .unwrap();
}
