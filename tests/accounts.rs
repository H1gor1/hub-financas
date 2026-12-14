use app::models::{Account, AccountKind, AuditLog, Institution, InstitutionKind};
use app::testing::via_proxy;
use laravel::model::create;
use laravel::testing::prelude::*;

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
