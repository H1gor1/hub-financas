//! Modelo de dados da fase 1: migrações, auditoria por trigger e seeder de demonstração.

use app::audit;
use app::models::{
    Account, AccountKind, AuditAction, AuditLog, Institution, InstitutionKind, Origin, Transaction, TransactionKind,
};
use app::seeders;
use laravel::db;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;

#[laravel::test]
async fn migrations_run_clean(_app: Application) {
    let rows =
        db::query!("SELECT table_name::text AS name FROM information_schema.tables WHERE table_schema = 'public'")
            .select()
            .await
            .unwrap();
    let tables: Vec<String> = rows.iter().map(|row| row.try_get("name").unwrap()).collect();

    for expected in [
        "accounts",
        "assets",
        "audit_log",
        "b3_position_snapshots",
        "fixed_income_terms",
        "import_batches",
        "import_rows",
        "institutions",
        "job_runs",
        "manual_valuations",
        "positions_daily",
        "realized_gains",
        "settings",
        "transactions",
    ] {
        assert!(tables.contains(&expected.to_string()), "faltou a tabela {expected}");
    }
}

#[laravel::test]
async fn update_writes_audit_row_per_changed_field(_app: Application) {
    let tx_id = db::transaction(async |tx| {
        audit::set_actor(tx, "higor", Origin::Manual).await?;
        let mut entry = a_buy().await?;

        update!(entry {
            unit_price: "11.50".parse::<Decimal>()?,
            notes: "corrigido à mão",
        })
        .await?;

        Ok(entry.id)
    })
    .await
    .unwrap();

    let changes = AuditLog::query()
        .filter(AuditLog::table_name.eq("transactions") & AuditLog::record_id.eq(tx_id))
        .filter(AuditLog::action.eq(AuditAction::Update))
        .order_by(AuditLog::field)
        .get()
        .await
        .unwrap();

    let fields: Vec<_> = changes.iter().map(|row| row.field.clone().unwrap()).collect();
    assert_eq!(fields, ["notes", "unit_price"]);
    assert_eq!(changes[0].old_value, Some(serde_json::Value::Null));
    assert_eq!(changes[0].new_value, Some(json!("corrigido à mão")));
    assert_eq!(changes[1].old_value, Some(json!(10.0)));
    assert_eq!(changes[1].new_value, Some(json!(11.5)));
    assert!(changes.iter().all(|row| row.actor == "higor" && row.origin == "manual"));
}

#[laravel::test]
async fn soft_delete_is_audited(_app: Application) {
    let tx_id = db::transaction(async |tx| {
        audit::set_actor(tx, "higor", Origin::Manual).await?;
        let mut entry = a_buy().await?;
        update!(entry {
            deleted_at: laravel::now()
        })
        .await?;
        Ok(entry.id)
    })
    .await
    .unwrap();

    let deleted = AuditLog::query()
        .filter(AuditLog::record_id.eq(tx_id) & AuditLog::action.eq(AuditAction::SoftDelete))
        .count()
        .await
        .unwrap();
    assert_eq!(deleted, 1);
}

#[laravel::test]
async fn demo_seeder_runs_twice_without_duplicates(_app: Application) {
    seeders::demo().await.unwrap();
    seeders::demo().await.unwrap();

    assert_eq!(Institution::query().count().await.unwrap(), 1);
    assert_eq!(Account::query().count().await.unwrap(), 1);
    assert_eq!(Transaction::query().count().await.unwrap(), 2);
}

async fn a_buy() -> laravel::Result<Transaction> {
    let broker = create!(Institution {
        name: "Corretora Teste",
        kind: InstitutionKind::BrBroker
    })
    .await?;
    let account = create!(Account {
        institution_id: broker.id,
        name: "Conta",
        kind: AccountKind::Brokerage
    })
    .await?;

    create!(Transaction {
        account_id: account.id,
        kind: TransactionKind::Buy,
        trade_date: "2026-03-02".parse::<laravel::time::civil::Date>()?,
        quantity: "10".parse::<Decimal>()?,
        unit_price: "10".parse::<Decimal>()?,
    })
    .await
}
