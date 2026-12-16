//! Modelos de resposta da OKX API v5 (endpoints de leitura), sanitização e erros do cliente.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Envelope padrão das respostas REST da OKX v5 (`code == "0"` indica sucesso).
#[derive(Debug, Clone, Deserialize)]
pub struct OkxEnvelope<T> {
    pub code: String,
    #[serde(default)]
    pub msg: String,
    #[serde(default = "Vec::new")]
    pub data: Vec<T>,
}

/// Resultado paginado de um endpoint histórico da OKX, sinalizando quando atingiu o teto de páginas.
#[derive(Debug, Clone)]
pub struct Paginated<T> {
    pub items: Vec<T>,
    pub truncated: bool,
}

/// Resposta de `GET /api/v5/account/config`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountConfig {
    #[serde(default)]
    pub uid: Option<String>,
    #[serde(default)]
    pub acct_lv: Option<String>,
    #[serde(default)]
    pub perm: String,
    #[serde(default)]
    pub label: Option<String>,
}

/// Resposta de `GET /api/v5/account/balance` (conta de trading).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradingBalanceAccount {
    #[serde(default)]
    pub total_eq: Option<String>,
    #[serde(default)]
    pub details: Vec<TradingBalanceDetail>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradingBalanceDetail {
    pub ccy: String,
    #[serde(default)]
    pub eq: String,
    #[serde(default)]
    pub cash_bal: Option<String>,
    #[serde(default)]
    pub avail_bal: Option<String>,
    #[serde(default)]
    pub frozen_bal: Option<String>,
}

/// Resposta de `GET /api/v5/asset/balances` (conta funding).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FundingBalance {
    pub ccy: String,
    pub bal: String,
    #[serde(default)]
    pub avail_bal: Option<String>,
    #[serde(default)]
    pub frozen_bal: Option<String>,
}

/// Resposta de `GET /api/v5/finance/savings/balance` (Simple Earn).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavingsBalance {
    pub ccy: String,
    pub amt: String,
    #[serde(default)]
    pub earnings: Option<String>,
}

/// Resposta de `GET /api/v5/asset/asset-valuation`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetValuation {
    pub total_bal: String,
    #[serde(default)]
    pub ts: Option<String>,
}

/// Resposta de `GET /api/v5/account/positions` (posições abertas de margem/derivativos).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenPosition {
    pub inst_id: String,
    #[serde(default)]
    pub inst_type: Option<String>,
    #[serde(default)]
    pub ccy: Option<String>,
    #[serde(default)]
    pub pos: String,
    #[serde(default)]
    pub avg_px: Option<String>,
    #[serde(default)]
    pub upl: Option<String>,
    #[serde(default)]
    pub u_time: Option<String>,
}

/// Resposta de `GET /api/v5/trade/fills-history` (execuções dos últimos 3 meses).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fill {
    #[serde(default)]
    pub inst_type: Option<String>,
    pub inst_id: String,
    pub trade_id: String,
    #[serde(default)]
    pub ord_id: Option<String>,
    #[serde(default)]
    pub bill_id: Option<String>,
    pub side: String,
    pub fill_px: String,
    pub fill_sz: String,
    #[serde(default)]
    pub fee: String,
    #[serde(default)]
    pub fee_ccy: String,
    #[serde(default)]
    pub fill_time: Option<String>,
    pub ts: String,
}

/// Resposta de `GET /api/v5/account/bills` e `GET /api/v5/account/bills-archive`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bill {
    pub bill_id: String,
    #[serde(default)]
    pub inst_type: Option<String>,
    #[serde(default)]
    pub inst_id: Option<String>,
    pub ccy: String,
    #[serde(rename = "type", default)]
    pub bill_type: String,
    #[serde(default)]
    pub sub_type: Option<String>,
    #[serde(default)]
    pub bal_chg: String,
    #[serde(default)]
    pub sz: Option<String>,
    #[serde(default)]
    pub px: Option<String>,
    #[serde(default)]
    pub fee: Option<String>,
    #[serde(default)]
    pub trade_id: Option<String>,
    pub ts: String,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Resposta de `GET /api/v5/asset/deposit-history`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deposit {
    pub dep_id: String,
    pub ccy: String,
    pub amt: String,
    pub state: String,
    pub ts: String,
    #[serde(default)]
    pub tx_id: Option<String>,
}

/// Resposta de `GET /api/v5/asset/bills-history` (conta funding, onde caem as compras do OKX Pay/"Comprar cripto").
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FundingBill {
    pub bill_id: String,
    pub ccy: String,
    #[serde(default)]
    pub bal_chg: String,
    #[serde(rename = "type", default)]
    pub bill_type: String,
    pub ts: String,
}

/// Resposta de `GET /api/v5/asset/convert/history`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertTrade {
    pub trade_id: String,
    pub inst_id: String,
    pub side: String,
    #[serde(default)]
    pub fill_px: String,
    #[serde(default)]
    pub fill_base_sz: String,
    #[serde(default)]
    pub fill_quote_sz: String,
    #[serde(default)]
    pub state: String,
    pub ts: String,
}

/// Resposta de `GET /api/v5/fiat/deposit-order-history` e `GET /api/v5/fiat/withdrawal-order-history` (PIX etc.).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FiatOrder {
    pub ord_id: String,
    pub ccy: String,
    pub amt: String,
    #[serde(default)]
    pub fee: Option<String>,
    pub state: String,
    pub c_time: String,
}

/// Resposta de `GET /api/v5/asset/withdrawal-history`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Withdrawal {
    pub wd_id: String,
    pub ccy: String,
    pub amt: String,
    #[serde(default)]
    pub fee: Option<String>,
    #[serde(default)]
    pub fee_ccy: Option<String>,
    pub state: String,
    pub ts: String,
    #[serde(default)]
    pub tx_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OkxError {
    #[error("credenciais da OKX não configuradas")]
    NotConfigured,
    #[error("URL base da OKX inválida ou fora da lista permitida: {0}")]
    InvalidBaseUrl(String),
    #[error("chave OKX recusada: permissão '{0}' não é estritamente read_only")]
    UnsafeKeyPermissions(String),
    #[error("OKX limitou a taxa de requisições (código {code}): {message}")]
    RateLimited { code: String, message: String },
    #[error("OKX recusou ou bloqueou a requisição (HTTP {status}): {message}")]
    Blocked {
        status: u16,
        code: Option<String>,
        message: String,
    },
    #[error("OKX retornou erro {code}: {message}")]
    ApiError { code: String, message: String },
    #[error("falha de rede ao consultar OKX: {0}")]
    Http(String),
    #[error("falha ao interpretar resposta da OKX: {0}")]
    Decode(String),
}

/// Remove caracteres de controle, redige eventuais segredos ecoados por resposta externa e trunca o texto.
pub fn sanitize_external_text(input: &str, max_chars: usize, redact: &[&str]) -> String {
    let mut text = input.to_string();
    for secret in redact {
        let trimmed = secret.trim();
        if !trimmed.is_empty() {
            text = text.replace(trimmed, "[REDACTED]");
        }
    }

    let mut cleaned = String::with_capacity(text.len().min(max_chars + 3));
    let mut prev_space = false;
    for ch in text.chars() {
        let normalized = if ch == '\n' || ch == '\r' || ch == '\t' {
            ' '
        } else if ch.is_control() {
            continue;
        } else {
            ch
        };

        if normalized == ' ' {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push(' ');
                prev_space = true;
            }
        } else {
            cleaned.push(normalized);
            prev_space = false;
        }
    }

    let trimmed = cleaned.trim_end();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }

    let mut truncated: String = trimmed.chars().take(max_chars).collect();
    truncated.push_str("...");
    truncated
}
