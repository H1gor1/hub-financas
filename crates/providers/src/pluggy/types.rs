use crate::{
    ProviderError,
    http::{exact_decimal, optional_decimal},
};
use jiff::{Timestamp, civil::Date};
use rust_decimal::Decimal;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub connector: Option<Connector>,
    pub status: String,
    pub last_updated_at: Option<Timestamp>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connector {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub is_open_finance: bool,
}

#[derive(Deserialize, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "UPPERCASE")]
pub enum AccountType {
    Bank,
    Credit,
}

#[derive(Deserialize, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AccountSubtype {
    CheckingAccount,
    SavingsAccount,
    CreditCard,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub item_id: String,
    pub name: String,
    #[serde(default)]
    pub marketing_name: Option<String>,
    #[serde(default)]
    pub number: Option<String>,
    #[serde(rename = "type")]
    pub kind: AccountType,
    pub subtype: AccountSubtype,
    pub currency_code: String,
    #[serde(deserialize_with = "exact_decimal")]
    pub balance: Decimal,
    #[serde(default)]
    pub bank_data: Option<BankData>,
    #[serde(default)]
    pub credit_data: Option<CreditData>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BankData {
    /// `COMPE/agência/conta` (ex.: `077/0001/1234567-8`): o código COMPE identifica o banco real.
    #[serde(default)]
    pub transfer_number: Option<String>,
    #[serde(default, deserialize_with = "optional_decimal")]
    pub closing_balance: Option<Decimal>,
    #[serde(default)]
    pub has_reserved_balance: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_null_vec")]
    pub reserved_balances: Vec<ReservedBalance>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReservedBalance {
    pub name: String,
    #[serde(default)]
    pub identification: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_vec")]
    pub available_amounts: Vec<ReservedAvailableAmount>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReservedAvailableAmount {
    #[serde(deserialize_with = "exact_decimal")]
    pub amount: Decimal,
    #[serde(default)]
    pub currency_code: Option<String>,
}

fn deserialize_null_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreditData {
    #[serde(default, deserialize_with = "optional_decimal")]
    pub credit_limit: Option<Decimal>,
    #[serde(default)]
    pub brand: Option<String>,
}

#[derive(Deserialize, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "UPPERCASE")]
pub enum Direction {
    Debit,
    Credit,
}

#[derive(Deserialize, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "UPPERCASE")]
pub enum Status {
    Posted,
    Pending,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transaction {
    pub id: String,
    pub account_id: String,
    pub provider_id: Option<String>,
    pub date: Timestamp,
    pub description: String,
    pub description_raw: Option<String>,
    pub currency_code: String,
    #[serde(deserialize_with = "exact_decimal")]
    pub amount: Decimal,
    #[serde(default, deserialize_with = "optional_decimal")]
    pub amount_in_account_currency: Option<Decimal>,
    #[serde(rename = "type")]
    pub direction: Option<Direction>,
    pub status: Option<Status>,
    #[serde(default)]
    pub operation_type: Option<String>,
    pub credit_card_metadata: Option<CreditCardMetadata>,
    pub payment_data: Option<PaymentData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreditCardMetadata {
    pub installment_number: Option<u32>,
    pub total_installments: Option<u32>,
    pub bill_id: Option<String>,
    #[serde(default)]
    pub purchase_date: Option<Timestamp>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentData {
    pub payer: Option<Participant>,
    pub receiver: Option<Participant>,
    pub payment_method: Option<String>,
    pub reason: Option<String>,
    pub reference_number: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    pub name: Option<String>,
    pub account_number: Option<String>,
    pub branch_number: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bill {
    pub id: String,
    pub due_date: Timestamp,
    #[serde(default)]
    pub bill_closing_date: Option<Timestamp>,
    pub total_amount_currency_code: String,
    #[serde(deserialize_with = "exact_decimal")]
    pub total_amount: Decimal,
    #[serde(default, deserialize_with = "optional_decimal")]
    pub minimum_payment_amount: Option<Decimal>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Investment {
    pub id: String,
    pub item_id: String,
    pub name: String,
    pub code: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub subtype: Option<String>,
    pub currency_code: String,
    #[serde(deserialize_with = "exact_decimal")]
    pub balance: Decimal,
    #[serde(default, deserialize_with = "optional_decimal")]
    pub quantity: Option<Decimal>,
    #[serde(default)]
    pub status: Option<String>,
}

pub struct ImportedEntry {
    pub date: Date,
    pub amount: Decimal,
    pub currency: String,
    pub description: String,
    pub external_id: String,
    pub installment_number: Option<u32>,
    pub total_installments: Option<u32>,
    pub bill_id: Option<String>,
    pub account_type: AccountType,
    pub status: Option<Status>,
}

/// BANK já expressa o fluxo do titular. CREDIT expressa a variação da dívida
/// (compra positiva, pagamento negativo), portanto invertemos o sinal uma vez.
pub fn imported_entry(account: &Account, transaction: &Transaction) -> Result<ImportedEntry, ProviderError> {
    if transaction.account_id != account.id {
        return Err(ProviderError::Decode("conta divergente"));
    }
    let amount = match transaction.amount_in_account_currency {
        Some(value) => value,
        None if transaction.currency_code == account.currency_code => transaction.amount,
        None => return Err(ProviderError::Decode("valor sem conversão para a moeda da conta")),
    };
    let card = transaction.credit_card_metadata.as_ref();
    Ok(ImportedEntry {
        date: transaction
            .date
            .in_tz("America/Sao_Paulo")
            .map_err(|_| ProviderError::Decode("fuso horário"))?
            .date(),
        amount: match account.kind {
            AccountType::Bank => amount,
            AccountType::Credit => -amount,
        },
        currency: account.currency_code.clone(),
        description: transaction.description.clone(),
        external_id: transaction.id.clone(),
        installment_number: card.and_then(|c| c.installment_number),
        total_installments: card.and_then(|c| c.total_installments),
        bill_id: card.and_then(|c| c.bill_id.clone()),
        account_type: account.kind,
        status: transaction.status,
    })
}
