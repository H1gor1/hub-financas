use laravel::db::Transaction;

use crate::schema::{ORIGINS, audit};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("meal_cards", |table| {
            table.id();
            table.string("name").length(120);
            table.string("issuer").length(120);
            table.enumeration("kind", ["food", "meal", "multi_benefit"]);
            table.decimal("expected_amount", 18, 2);
            table.small_integer("recharge_day");
            table.boolean("active").default(true);
            table.enumeration("origin", ORIGINS).default("manual");
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("meal_card_entries", |table| {
            table.id();
            table.foreign_id("meal_card_id").constrained().restrict_on_delete();
            table.enumeration("kind", ["recharge", "expense", "refund", "adjustment"]);
            table.date("on_date");
            table.decimal("delta", 18, 2);
            table.string("merchant").length(120).nullable();
            table.enumeration("category", ["grocery", "restaurant", "bakery", "delivery", "other"]).nullable();
            table.text("notes").nullable();
            table.foreign_id("reverses_id").nullable().references("meal_card_entries").restrict_on_delete();
            table.unique(["reverses_id"]);
            table.enumeration("origin", ORIGINS).default("manual");
            table.timestamps();
            table.index(["meal_card_id", "on_date", "id"]);
        })
        .await?;

    tx.query(
        "ALTER TABLE meal_cards ADD CONSTRAINT meal_cards_schedule_check
         CHECK (expected_amount > 0 AND recharge_day BETWEEN 1 AND 31)",
    )
    .statement()
    .await?;
    tx.query(
        "ALTER TABLE meal_card_entries ADD CONSTRAINT meal_card_entries_movement_check CHECK (
            (kind = 'recharge' AND delta > 0 AND reverses_id IS NULL AND category IS NULL AND merchant IS NULL)
         OR (kind = 'expense' AND delta < 0 AND reverses_id IS NULL AND category IS NOT NULL AND merchant IS NOT NULL)
         OR (kind = 'refund' AND delta > 0 AND reverses_id IS NOT NULL AND category IS NOT NULL AND merchant IS NOT NULL)
         OR (kind = 'adjustment' AND delta <> 0 AND reverses_id IS NULL AND category IS NULL AND merchant IS NULL)
        )",
    )
    .statement()
    .await?;

    audit(tx, "meal_cards").await?;
    audit(tx, "meal_card_entries").await
}
