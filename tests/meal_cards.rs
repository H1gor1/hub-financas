use app::models::{AuditLog, MealCard, MealCardEntry, MealEntryKind, Origin};
use app::testing::{ALLOWED_USER, via_proxy};
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

#[laravel::test]
async fn creates_lists_and_edits_cards(app: Application) {
    via_proxy(app.get("/meal-cards"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("MealCards/Index");

    let id = create_card(&app, 15).await;
    via_proxy(app.get("/meal-cards"))
        .await
        .assert_redirect_to(format!("/meal-cards/{id}"));
    let response = via_proxy(app.get(format!("/meal-cards/{id}"))).await;
    let page = response.assert_ok().assert_inertia();
    assert_eq!(page.prop("card.name"), Some(&json!("VR Alimentação")));
    assert_eq!(page.prop("card.origin"), Some(&json!("manual")));
    assert_eq!(page.prop("entries.data"), Some(&json!([])));

    let mut data = card_details(31);
    data["name"] = json!("VR Refeição");
    data["kind"] = json!("meal");
    data["active"] = json!(false);
    via_proxy(app.patch(format!("/meal-cards/{id}")))
        .json(data)
        .await
        .assert_redirect();

    let card = MealCard::find_or_fail(id).await.unwrap();
    assert_eq!(card.name, "VR Refeição");
    assert_eq!(card.recharge_day, 31);
    assert!(!card.active);
}

#[laravel::test]
async fn redirects_to_first_active_card_in_tab_order(app: Application) {
    create_card(&app, 15).await;
    let mut data = card_details(20);
    data["name"] = json!("Alimentação");
    via_proxy(app.post("/meal-cards")).json(data).await.assert_redirect();
    let first = MealCard::query()
        .filter(MealCard::name.eq("Alimentação"))
        .first()
        .await
        .unwrap()
        .unwrap();
    let path = format!("/meal-cards/{}", first.id);
    via_proxy(app.get("/meal-cards")).await.assert_redirect_to(&path);
    via_proxy(app.get(path))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("cards.0.id", first.id);
}

#[laravel::test]
async fn records_recharge_expense_refund_and_balance_adjustment_with_audit(app: Application) {
    freeze(&app, "2027-02-10");
    let id = create_card(&app, 15).await;
    post(&app, id, recharge("2027-02-01", "100.50")).await;
    post(&app, id, expense("2027-02-02", "28.05", "grocery")).await;
    let purchase = last_entry(id).await;
    assert_eq!(purchase.merchant.as_deref(), Some("Loja"));
    assert_eq!(purchase.notes.as_deref(), Some("Compra teste"));
    assert_eq!(purchase.delta, decimal("-28.05"));

    post(&app, id, refund("2027-02-03", purchase.id)).await;
    let reversal = last_entry(id).await;
    assert_eq!(reversal.reverses_id, Some(purchase.id));
    assert_eq!(reversal.delta, decimal("28.05"));

    for _ in 0..2 {
        post(&app, id, json!({"operation":"adjustment","amount":"80.25"})).await;
    }
    let adjustment = last_entry(id).await;
    assert_eq!(adjustment.kind, MealEntryKind::Adjustment);
    assert_eq!(adjustment.delta, decimal("-20.25"));
    assert_eq!(adjustment.origin, Origin::Manual);
    assert_eq!(
        MealCardEntry::query()
            .filter(MealCardEntry::meal_card_id.eq(id))
            .count()
            .await
            .unwrap(),
        4
    );

    let audit = AuditLog::query()
        .filter(AuditLog::table_name.eq("meal_card_entries") & AuditLog::record_id.eq(adjustment.id))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(audit.actor, ALLOWED_USER);
    assert_eq!(audit.origin, "manual");
}

#[laravel::test]
async fn rejects_invalid_movements_and_inactive_or_missing_cards(app: Application) {
    freeze(&app, "2027-02-10");
    let id = create_card(&app, 15).await;
    let path = format!("/meal-cards/{id}/entries");

    for amount in ["0", "-1", "19.999"] {
        via_proxy(app.post(&path))
            .json(recharge("2027-02-01", amount))
            .await
            .assert_invalid(&["amount"]);
    }
    via_proxy(app.post(&path))
        .json(json!({"operation":"expense", "amount":"1"}))
        .await
        .assert_invalid(&["merchant"]);
    via_proxy(app.post(&path))
        .json(recharge("2027-02-11", "1"))
        .await
        .assert_invalid(&["on_date"]);
    via_proxy(app.post("/meal-cards/9223372036854775807/entries"))
        .json(recharge("2027-02-01", "1"))
        .await
        .assert_not_found();

    let mut data = card_details(15);
    data["active"] = json!(false);
    via_proxy(app.patch(format!("/meal-cards/{id}")))
        .json(data)
        .await
        .assert_redirect();
    via_proxy(app.post(&path))
        .json(recharge("2027-02-01", "1"))
        .await
        .assert_invalid(&["operation"]);
    assert_eq!(MealCardEntry::query().count().await.unwrap(), 0);
}

#[laravel::test]
async fn refund_must_match_an_unreversed_expense_from_the_same_card(app: Application) {
    freeze(&app, "2027-02-10");
    let id = create_card(&app, 15).await;
    let other = create_card(&app, 15).await;
    post(&app, id, expense("2027-02-02", "10", "bakery")).await;
    let purchase = last_entry(id).await;

    via_proxy(app.post(format!("/meal-cards/{other}/entries")))
        .json(refund("2027-02-02", purchase.id))
        .await
        .assert_invalid(&["reverses_id"]);
    via_proxy(app.post(format!("/meal-cards/{id}/entries")))
        .json(refund("2027-02-01", purchase.id))
        .await
        .assert_invalid(&["on_date"]);
    post(&app, id, refund("2027-02-02", purchase.id)).await;
    via_proxy(app.post(format!("/meal-cards/{id}/entries")))
        .json(refund("2027-02-03", purchase.id))
        .await
        .assert_invalid(&["reverses_id"]);
}

#[laravel::test]
async fn month_summary_tracks_net_expenses_and_projects_a_missing_recharge(app: Application) {
    freeze(&app, "2027-02-10");
    let id = create_card(&app, 15).await;
    post(&app, id, recharge("2027-01-15", "100")).await;
    post(&app, id, expense("2027-01-30", "10", "bakery")).await;
    post(&app, id, refund("2027-02-01", last_entry(id).await.id)).await;
    post(&app, id, recharge("2027-02-01", "40")).await;
    post(&app, id, expense("2027-02-03", "30", "grocery")).await;
    post(&app, id, expense("2027-02-04", "20", "restaurant")).await;
    post(&app, id, refund("2027-02-05", last_entry(id).await.id)).await;

    let path = format!("/meal-cards/{id}");
    let response = via_proxy(app.get(&path)).await;
    let page = response.assert_ok().assert_inertia();
    page.component("MealCards/Index");
    assert_eq!(money_prop(page.prop("summary.balance")), decimal("110"));
    assert_eq!(money_prop(page.prop("summary.received")), decimal("40"));
    assert_eq!(money_prop(page.prop("summary.spent")), decimal("30"));
    assert_eq!(money_prop(page.prop("summary.daily_average")), decimal("3"));
    assert_eq!(money_prop(page.prop("summary.categories.grocery")), decimal("30"));
    assert!(page.prop("summary.categories.restaurant").is_none());
    assert_eq!(page.prop("summary.recharge.next_on"), Some(&json!("2027-02-15")));
    assert_eq!(page.prop("summary.recharge.days"), Some(&json!(5)));
    assert_eq!(money_prop(page.prop("summary.recharge.daily_budget")), decimal("22"));

    freeze(&app, "2027-02-16");
    let response = via_proxy(app.get(&path)).await;
    let page = response.assert_ok().assert_inertia();
    assert_eq!(page.prop("summary.recharge.next_on"), Some(&json!("2027-03-15")));
    assert_eq!(page.prop("summary.recharge.days"), Some(&json!(27)));
    assert_eq!(money_prop(page.prop("summary.recharge.daily_budget")), decimal("4.07"));
    assert_eq!(money_prop(page.prop("summary.recharge.overdue_amount")), decimal("160"));
    assert_eq!(
        money_prop(page.prop("summary.recharge.projected_balance")),
        decimal("59.38")
    );
}

#[laravel::test]
async fn recharge_day_uses_last_day_of_short_month_and_skips_a_paid_month(app: Application) {
    freeze(&app, "2027-02-20");
    let id = create_card(&app, 31).await;
    let path = format!("/meal-cards/{id}");
    let response = via_proxy(app.get(&path)).await;
    let page = response.assert_ok().assert_inertia();
    assert_eq!(page.prop("summary.recharge.next_on"), Some(&json!("2027-02-28")));

    post(&app, id, recharge("2027-02-18", "200")).await;
    let response = via_proxy(app.get(&path)).await;
    let page = response.assert_ok().assert_inertia();
    assert_eq!(page.prop("summary.recharge.next_on"), Some(&json!("2027-03-31")));
}

fn freeze(app: &Application, date: &str) {
    app.travel_to(format!("{date}T15:00:00Z").parse::<Timestamp>().unwrap());
}

fn decimal(value: &str) -> Decimal {
    value.parse().unwrap()
}

fn money_prop(value: Option<&Value>) -> Decimal {
    decimal(value.and_then(Value::as_str).unwrap())
}

fn card_details(recharge_day: i16) -> Value {
    json!({
        "name": "VR Alimentação",
        "issuer": "Emissor de teste",
        "kind": "food",
        "expected_amount": "200",
        "recharge_day": recharge_day,
        "active": true,
    })
}

async fn create_card(app: &Application, recharge_day: i16) -> i64 {
    via_proxy(app.post("/meal-cards"))
        .json(card_details(recharge_day))
        .await
        .assert_redirect();
    MealCard::query()
        .order_by(MealCard::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap()
        .id
}

async fn post(app: &Application, card_id: i64, input: Value) {
    via_proxy(app.post(format!("/meal-cards/{card_id}/entries")))
        .json(input)
        .await
        .assert_redirect_to(format!("/meal-cards/{card_id}"));
}

async fn last_entry(card_id: i64) -> MealCardEntry {
    MealCardEntry::query()
        .filter(MealCardEntry::meal_card_id.eq(card_id))
        .order_by(MealCardEntry::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap()
}

fn recharge(on_date: &str, amount: &str) -> Value {
    json!({"operation":"recharge", "on_date":on_date, "amount":amount})
}

fn expense(on_date: &str, amount: &str, category: &str) -> Value {
    json!({
        "operation":"expense", "on_date":on_date, "amount":amount, "category":category,
        "merchant":"Loja", "notes":"Compra teste"
    })
}

fn refund(on_date: &str, reverses_id: i64) -> Value {
    json!({"operation":"refund", "on_date":on_date, "reverses_id":reverses_id})
}
