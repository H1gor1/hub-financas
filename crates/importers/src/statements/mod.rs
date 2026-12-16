//! Leitura e detecção automática de extratos bancários e faturas de cartão de crédito.
//!
//! Formatos suportados:
//! - OFX conta corrente (`BANKMSGSRSV1`: Nubank, Inter e outros bancos);
//! - OFX cartão de crédito (`CREDITCARDMSGSRSV1`: Nubank e outros emissores);
//! - CSV cartão de crédito Inter (`Data,Lançamento,Categoria,Tipo,Valor`);
//! - CSV conta Mercado Pago (`INITIAL_BALANCE;CREDITS;DEBITS;FINAL_BALANCE` + `RELEASE_DATE;...`);
//! - PDF fatura cartão Mercado Pago (`Detalhes de consumo` / `Cartão Visa`).

/// Categoria do rendimento líquido que o OFX do Nubank só informa em `<BALLIST>`.
pub const BALLIST_YIELD_CATEGORY: &str = "ballist_yield";

pub mod classify;
pub mod inter_csv;
pub mod mercado_pago_csv;
pub mod mercado_pago_pdf;
pub mod ofx;

use std::collections::BTreeMap;

use chrono::NaiveDate;
use encoding_rs::WINDOWS_1252;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Formato detectado automaticamente a partir do conteúdo do arquivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatementFormat {
    OfxBank,
    OfxCreditCard,
    InterCardCsv,
    MercadoPagoAccountCsv,
    MercadoPagoCardPdf,
}

impl StatementFormat {
    pub fn label(self) -> &'static str {
        match self {
            StatementFormat::OfxBank => "OFX (conta bancária)",
            StatementFormat::OfxCreditCard => "OFX (cartão de crédito)",
            StatementFormat::InterCardCsv => "CSV (cartão Inter)",
            StatementFormat::MercadoPagoAccountCsv => "CSV (conta Mercado Pago)",
            StatementFormat::MercadoPagoCardPdf => "PDF (fatura Mercado Pago)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParsedAccountKind {
    Checking,
    CreditCard,
}

/// Tipo da movimentação no modelo de extratos/faturas (alinhado ao enum do banco).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MovementKind {
    Income,
    Expense,
    TransferIn,
    TransferOut,
    CardPurchase,
    CardPayment,
    CardRefund,
    Iof,
    Fee,
    Interest,
    Adjustment,
}

/// Sinalização de candidata a transferência interna (nunca entra como receita/despesa).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferCandidateKind {
    /// Pix que pode ser para conta própria (confirmado por pareamento ou nome do titular).
    OwnAccountPix,
    /// Pagamento de fatura saindo da conta corrente.
    BillPayment,
    /// Pagamento recebido / compensado no cartão de crédito.
    CardPaymentReceived,
    /// Aplicação/resgate RDB, caixinha ou Dinheiro reservado (cofrinho).
    ReserveBox,
}

/// Metadados de ciclo de fatura de cartão de crédito.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatementCycle {
    /// Mês de referência `YYYY-MM` (em geral o mês do vencimento).
    pub cycle_month: String,
    pub period_start: Option<NaiveDate>,
    pub period_end: Option<NaiveDate>,
    pub due_date: Option<NaiveDate>,
    pub issued_on: Option<NaiveDate>,
    /// Total a pagar / saldo devedor reportado (negativo no padrão de sinais unificado).
    pub reported_total: Option<Decimal>,
    /// Total apenas de compras do ciclo (quando informado à parte, ex.: PDF Mercado Pago).
    pub purchases_total: Option<Decimal>,
    pub credit_limit: Option<Decimal>,
}

/// Saldos reportados pelo arquivo para conferência.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceInfo {
    pub opening_balance: Option<Decimal>,
    pub reported_balance: Decimal,
    pub as_of_date: NaiveDate,
    pub reported_credits: Option<Decimal>,
    pub reported_debits: Option<Decimal>,
    /// Rendimento líquido em `<BALLIST>` (Nubank) quando informado fora do `<BANKTRANLIST>`.
    pub extra_yield: Option<Decimal>,
}

/// Uma movimentação extraída de qualquer formato suportado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedMovement {
    pub line: usize,
    pub posted_on: NaiveDate,
    /// Valor com sinal: positivo = entrada/pagamento recebido/estorno; negativo = saída/compra/IOF.
    pub amount: Decimal,
    pub currency: String,
    pub original_amount: Option<Decimal>,
    pub original_currency: Option<String>,
    pub fx_rate: Option<Decimal>,
    pub kind: MovementKind,
    pub external_id: Option<String>,
    pub description_original: String,
    pub description_normalized: String,
    pub category: Option<String>,
    pub installment_number: Option<i16>,
    pub installment_total: Option<i16>,
    pub counterparty: Option<String>,
    pub transfer_candidate: Option<TransferCandidateKind>,
    /// Semente estável para dedupe (o app aplica `SHA-256("{account_id}:{dedupe_seed}")`).
    pub dedupe_seed: String,
    /// Hash dos campos de conteúdo para detectar alterações em reimportações.
    pub content_hash: String,
    pub raw: BTreeMap<String, String>,
}

/// Resultado completo da leitura de um arquivo de extrato ou fatura.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedStatement {
    pub format: StatementFormat,
    pub file_name: String,
    pub institution_hint: Option<String>,
    pub account_kind: ParsedAccountKind,
    pub bank_code: Option<String>,
    pub account_number: Option<String>,
    pub owner_hint: Option<String>,
    pub currency: String,
    pub period_start: Option<NaiveDate>,
    pub period_end: Option<NaiveDate>,
    pub statement_cycle: Option<StatementCycle>,
    pub balance_info: Option<BalanceInfo>,
    pub entries: Vec<ParsedMovement>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum StatementError {
    #[error("formato de extrato ou fatura não reconhecido")]
    UnsupportedFormat,
    #[error("arquivo OFX inválido: {0}")]
    InvalidOfx(String),
    #[error("arquivo CSV inválido: {0}")]
    InvalidCsv(String),
    #[error("não foi possível extrair texto do PDF: {0}")]
    InvalidPdf(String),
    #[error("layout do PDF não reconhecido como fatura suportada: {0}")]
    UnsupportedPdfLayout(String),
}

/// Detecta automaticamente o formato pelos bytes do arquivo e faz o parsing.
pub fn detect_and_parse(file_name: &str, bytes: &[u8]) -> Result<ParsedStatement, StatementError> {
    if bytes.starts_with(b"%PDF-") {
        return mercado_pago_pdf::parse(file_name, bytes);
    }

    let text = decode_text(bytes);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();

    if is_ofx(trimmed) {
        return ofx::parse(file_name, trimmed);
    }

    if mercado_pago_csv::matches(trimmed) {
        return mercado_pago_csv::parse(file_name, trimmed);
    }

    if inter_csv::matches(trimmed) {
        return inter_csv::parse(file_name, trimmed);
    }

    Err(StatementError::UnsupportedFormat)
}

/// Tenta UTF-8 primeiro (mesmo quando cabeçalhos OFX declaram CHARSET:1252, alguns bancos gravam UTF-8);
/// se os bytes não forem UTF-8 válidos, decodifica como Windows-1252.
pub(crate) fn decode_text(bytes: &[u8]) -> String {
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return utf8.to_string();
    }
    let (decoded, _, _) = WINDOWS_1252.decode(bytes);
    decoded.into_owned()
}

fn is_ofx(text: &str) -> bool {
    let head: String = text.chars().take(512).collect();
    let upper = head.to_ascii_uppercase();
    upper.contains("OFXHEADER:") || upper.contains("<OFX>")
}
