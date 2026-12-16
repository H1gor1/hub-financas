use providers::pluggy::{Account, AccountType, Bill, Direction, Investment, Status, Transaction, imported_entry};
use serde_json::{from_str, json};

fn account(credit: bool) -> Account {
    let (kind, subtype) = if credit {
        ("CREDIT", "CREDIT_CARD")
    } else {
        ("BANK", "CHECKING_ACCOUNT")
    };
    from_str(&json!({"id":"a","itemId":"i","type":kind,"subtype":subtype,"name":"Banco fictício","balance":0,"currencyCode":"BRL"}).to_string()).unwrap()
}

fn purchase() -> Transaction {
    from_str(
        r#"{
        "id":"synthetic-1","accountId":"a","description":"Livraria","descriptionRaw":"LIVROS 02/03",
        "providerId":"reference","date":"2026-05-02T01:00:00.000Z","currencyCode":"USD","amount":10,
        "amountInAccountCurrency":52.39,"type":"DEBIT","status":"PENDING",
        "creditCardMetadata":{"installmentNumber":2,"totalInstallments":3,"billId":"fatura-1"}
    }"#,
    )
    .unwrap()
}

#[test]
fn purchase_uses_local_date_and_converted_value_once() {
    let tx = purchase();
    assert_eq!(tx.description_raw.as_deref(), Some("LIVROS 02/03"));
    assert_eq!(tx.provider_id.as_deref(), Some("reference"));
    assert_eq!(tx.direction, Some(Direction::Debit));
    let entry = imported_entry(&account(true), &tx).unwrap();
    assert_eq!(entry.date.to_string(), "2026-05-01");
    assert_eq!(entry.amount.to_string(), "-52.39");
    assert_eq!(entry.currency, "BRL");
    assert_eq!(entry.description, "Livraria");
    assert_eq!(entry.external_id, "synthetic-1");
    assert_eq!(entry.installment_number, Some(2));
    assert_eq!(entry.total_installments, Some(3));
    assert_eq!(entry.bill_id.as_deref(), Some("fatura-1"));
    assert_eq!(entry.status, Some(Status::Pending));
    assert_eq!(entry.account_type, AccountType::Credit);
}

#[test]
fn payment_reduces_cash_and_debt() {
    let tx:Transaction=from_str(r#"{"id":"payment","accountId":"a","date":"2026-06-12T12:00:00Z","amount":-123.45,"description":"Pagamento","currencyCode":"BRL","type":"CREDIT","status":"POSTED","paymentData":{"paymentMethod":"PIX","receiver":{"name":"Banco fictício"}}}"#).unwrap();
    assert_eq!(tx.payment_data.as_ref().unwrap().payment_method.as_deref(), Some("PIX"));
    let entry = imported_entry(&account(true), &tx).unwrap();
    assert_eq!(entry.amount.to_string(), "123.45");
    assert_eq!(entry.bill_id, None);
    assert_eq!(entry.status, Some(Status::Posted));
    let mut debit = tx;
    debit.direction = Some(Direction::Debit);
    assert_eq!(
        imported_entry(&account(false), &debit).unwrap().amount.to_string(),
        "-123.45"
    );
    debit.amount = -debit.amount;
    debit.direction = Some(Direction::Credit);
    assert_eq!(
        imported_entry(&account(false), &debit).unwrap().amount.to_string(),
        "123.45"
    );
}

#[test]
fn refuses_wrong_currency_or_account() {
    let mut tx = purchase();
    tx.account_id = "b".into();
    assert!(imported_entry(&account(true), &tx).is_err());
    tx.account_id = "a".into();
    tx.amount_in_account_currency = None;
    assert!(imported_entry(&account(true), &tx).is_err());
}

#[test]
fn bill_and_investment_retain_precision() {
    let bill:Bill=from_str(r#"{"id":"b","dueDate":"2026-06-12T00:00:00.000Z","totalAmount":33.77,"totalAmountCurrencyCode":"BRL","payments":[],"financeCharges":[]}"#).unwrap();
    assert_eq!(bill.total_amount.to_string(), "33.77");
    let investment:Investment=from_str(r#"{"id":"i","itemId":"a","name":"Fundo fictício","currencyCode":"BRL","balance":5.10,"type":"MUTUAL_FUND","quantity":0.123456789012345678}"#).unwrap();
    assert_eq!(investment.quantity.unwrap().to_string(), "0.123456789012345678");
}
