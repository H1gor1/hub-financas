//! Cliente HTTP da OKX API v5 estritamente somente leitura.
//!
//! Garantias estruturais:
//! 1. Só existe uma lista fechada de endpoints `GET` de leitura (`ReadOnlyEndpoint`); não há
//!    nenhum método `POST`/`PUT`/`PATCH`/`DELETE` nem método genérico para caminhos arbitrários.
//! 2. Todos os métodos de consulta de saldo, posições e histórico vivem em `VerifiedOkxClient`,
//!    obtido apenas após `GET /api/v5/account/config` confirmar `perm == "read_only"`.
//! 3. Usa `laravel::http::client::Client`, portanto `client::fake()` intercepta todas as chamadas nos testes.

use std::fmt;

use laravel::config::app::Environment;
use laravel::http::client::{self, Client};
use laravel::prelude::*;
use serde::de::DeserializeOwned;

use super::signing::{format_timestamp, sign_get, validate_read_only_perm};
use super::types::{
    AccountConfig, AssetValuation, Bill, Deposit, Fill, FundingBalance, OkxEnvelope, OkxError, OpenPosition,
    SavingsBalance, TradingBalanceAccount, Withdrawal,
};
use crate::config::services::{Okx, OkxCredentials};

const MAX_PAGES: usize = 20;
const PAGE_LIMIT: usize = 100;
const MAX_RATE_LIMIT_ATTEMPTS: usize = 3;

/// Lista fechada dos únicos endpoints permitidos neste cliente (todos `GET` de leitura).
#[derive(Clone, Copy, Debug)]
enum ReadOnlyEndpoint {
    AccountConfig,
    TradingBalance,
    FundingBalances,
    SavingsBalances,
    AssetValuation,
    Positions,
    FillsHistory,
    Bills,
    BillsArchive,
    DepositHistory,
    WithdrawalHistory,
}

impl ReadOnlyEndpoint {
    fn path(self) -> &'static str {
        match self {
            Self::AccountConfig => "/api/v5/account/config",
            Self::TradingBalance => "/api/v5/account/balance",
            Self::FundingBalances => "/api/v5/asset/balances",
            Self::SavingsBalances => "/api/v5/finance/savings/balance",
            Self::AssetValuation => "/api/v5/asset/asset-valuation",
            Self::Positions => "/api/v5/account/positions",
            Self::FillsHistory => "/api/v5/trade/fills-history",
            Self::Bills => "/api/v5/account/bills",
            Self::BillsArchive => "/api/v5/account/bills-archive",
            Self::DepositHistory => "/api/v5/asset/deposit-history",
            Self::WithdrawalHistory => "/api/v5/asset/withdrawal-history",
        }
    }

    /// Pausa mínima entre chamadas paginadas fora de `testing` para respeitar os rate limits da OKX v5.
    fn pacing_ms(self) -> u64 {
        match self {
            // asset-valuation: 1 req/s (plano usa folga conservadora).
            Self::AssetValuation => 1_100,
            // bills / bills-archive: 5 req/2s.
            Self::Bills | Self::BillsArchive => 450,
            // fills-history / balances / deposits / withdrawals: 6–10 req/2s.
            _ => 250,
        }
    }
}

/// Cliente ainda não verificado: só expõe `verify_read_only()`.
pub struct OkxReadOnlyClient {
    http: Client,
    base_url: String,
    credentials: OkxCredentials,
}

/// Cliente já validado contra `/api/v5/account/config` com `perm == "read_only"`.
pub struct VerifiedOkxClient {
    inner: OkxReadOnlyClient,
    config: AccountConfig,
}

impl fmt::Debug for OkxReadOnlyClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OkxReadOnlyClient")
            .field("base_url", &self.base_url)
            .field("credentials", &self.credentials)
            .finish()
    }
}

impl fmt::Debug for VerifiedOkxClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedOkxClient")
            .field("inner", &self.inner)
            .field("perm", &self.config.perm)
            .finish()
    }
}

impl OkxReadOnlyClient {
    pub fn from_config(config: &Okx) -> Result<Self, OkxError> {
        let credentials = config.credentials().ok_or(OkxError::NotConfigured)?;
        Ok(Self::new(config.base_url.clone(), credentials))
    }

    pub fn new(base_url: String, credentials: OkxCredentials) -> Self {
        let http = Client::new()
            .connect_timeout(10.seconds())
            .timeout(20.seconds())
            .user_agent("Patrimonio/0.1 (okx-read-only)");

        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            credentials,
        }
    }

    /// Trava obrigatória antes de qualquer leitura: consulta `GET /api/v5/account/config`
    /// e recusa a chave se `perm` não for estritamente `"read_only"`.
    pub async fn verify_read_only(self) -> Result<VerifiedOkxClient, OkxError> {
        let configs: Vec<AccountConfig> = self.get_json(ReadOnlyEndpoint::AccountConfig, &[]).await?;
        let Some(account_config) = configs.into_iter().next() else {
            return Err(OkxError::Decode("resposta vazia de /api/v5/account/config".to_string()));
        };

        validate_read_only_perm(&account_config.perm)?;

        Ok(VerifiedOkxClient {
            inner: self,
            config: account_config,
        })
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        endpoint: ReadOnlyEndpoint,
        query: &[(&str, &str)],
    ) -> Result<Vec<T>, OkxError> {
        let request_path = build_request_path(endpoint.path(), query);
        let url = format!("{}{}", self.base_url, request_path);

        for attempt in 1..=MAX_RATE_LIMIT_ATTEMPTS {
            let timestamp = format_timestamp(laravel::now().timestamp());
            let signature = sign_get(&self.credentials.secret_key, &timestamp, &request_path);

            let response = self
                .http
                .get(&url)
                .accept_json()
                .header("OK-ACCESS-KEY", &self.credentials.api_key)
                .header("OK-ACCESS-SIGN", &signature)
                .header("OK-ACCESS-TIMESTAMP", &timestamp)
                .header("OK-ACCESS-PASSPHRASE", &self.credentials.passphrase)
                .await
                .map_err(|error| OkxError::Http(sanitize_http_error(&error)))?;

            let status = response.status().as_u16();
            if status == 429 {
                let message = extract_error_message(&response.text());
                if attempt < MAX_RATE_LIMIT_ATTEMPTS {
                    backoff_before_retry(attempt, response.header("retry-after")).await;
                    continue;
                }
                return Err(OkxError::RateLimited {
                    code: "429".to_string(),
                    message,
                });
            }

            if status == 401 || status == 403 {
                let (code, message) = extract_code_and_message(&response.text());
                return Err(OkxError::Blocked { status, code, message });
            }

            if !response.successful() {
                let (_, message) = extract_code_and_message(&response.text());
                return Err(OkxError::Http(format!("HTTP {status}: {message}")));
            }

            let envelope: OkxEnvelope<T> = response.json().map_err(|error| OkxError::Decode(error.to_string()))?;

            if envelope.code == "0" {
                return Ok(envelope.data);
            }

            if envelope.code == "50011" {
                if attempt < MAX_RATE_LIMIT_ATTEMPTS {
                    backoff_before_retry(attempt, None).await;
                    continue;
                }
                return Err(OkxError::RateLimited {
                    code: envelope.code,
                    message: envelope.msg,
                });
            }

            if is_auth_or_access_block(&envelope.code) {
                return Err(OkxError::Blocked {
                    status,
                    code: Some(envelope.code),
                    message: envelope.msg,
                });
            }

            return Err(OkxError::ApiError {
                code: envelope.code,
                message: envelope.msg,
            });
        }

        Err(OkxError::RateLimited {
            code: "50011".to_string(),
            message: "limite de tentativas excedido".to_string(),
        })
    }
}

impl VerifiedOkxClient {
    pub fn account_config(&self) -> &AccountConfig {
        &self.config
    }

    pub async fn trading_balances(&self) -> Result<Vec<TradingBalanceAccount>, OkxError> {
        self.inner.get_json(ReadOnlyEndpoint::TradingBalance, &[]).await
    }

    pub async fn funding_balances(&self) -> Result<Vec<FundingBalance>, OkxError> {
        self.inner.get_json(ReadOnlyEndpoint::FundingBalances, &[]).await
    }

    pub async fn savings_balances(&self) -> Result<Vec<SavingsBalance>, OkxError> {
        self.inner.get_json(ReadOnlyEndpoint::SavingsBalances, &[]).await
    }

    pub async fn asset_valuation(&self, ccy: Option<&str>) -> Result<Vec<AssetValuation>, OkxError> {
        let query = match ccy {
            Some(currency) => vec![("ccy", currency)],
            None => Vec::new(),
        };
        self.inner.get_json(ReadOnlyEndpoint::AssetValuation, &query).await
    }

    pub async fn positions(&self) -> Result<Vec<OpenPosition>, OkxError> {
        self.inner.get_json(ReadOnlyEndpoint::Positions, &[]).await
    }

    /// Execuções spot dos últimos 3 meses (paginação reversa por `billId`).
    pub async fn fills_history(&self) -> Result<Vec<Fill>, OkxError> {
        self.fetch_paginated(
            ReadOnlyEndpoint::FillsHistory,
            &[("instType", "SPOT")],
            |fill: &Fill| {
                fill.bill_id
                    .clone()
                    .filter(|id| !id.is_empty())
                    .or_else(|| Some(fill.ts.clone()))
            },
        )
        .await
    }

    /// Movimentos da conta nos últimos 7 dias (paginação reversa por `billId`).
    pub async fn bills(&self) -> Result<Vec<Bill>, OkxError> {
        self.fetch_paginated(ReadOnlyEndpoint::Bills, &[], |bill: &Bill| {
            (!bill.bill_id.is_empty()).then(|| bill.bill_id.clone())
        })
        .await
    }

    /// Arquivo de movimentos da conta nos últimos 3 meses (paginação reversa por `billId`).
    pub async fn bills_archive(&self) -> Result<Vec<Bill>, OkxError> {
        self.fetch_paginated(ReadOnlyEndpoint::BillsArchive, &[], |bill: &Bill| {
            (!bill.bill_id.is_empty()).then(|| bill.bill_id.clone())
        })
        .await
    }

    /// Histórico de depósitos (paginação reversa por `ts`).
    pub async fn deposit_history(&self) -> Result<Vec<Deposit>, OkxError> {
        self.fetch_paginated(ReadOnlyEndpoint::DepositHistory, &[], |deposit: &Deposit| {
            (!deposit.ts.is_empty()).then(|| deposit.ts.clone())
        })
        .await
    }

    /// Histórico de saques (paginação reversa por `ts`).
    pub async fn withdrawal_history(&self) -> Result<Vec<Withdrawal>, OkxError> {
        self.fetch_paginated(ReadOnlyEndpoint::WithdrawalHistory, &[], |withdrawal: &Withdrawal| {
            (!withdrawal.ts.is_empty()).then(|| withdrawal.ts.clone())
        })
        .await
    }

    async fn fetch_paginated<T: DeserializeOwned>(
        &self,
        endpoint: ReadOnlyEndpoint,
        base_query: &[(&str, &str)],
        cursor_of: impl Fn(&T) -> Option<String>,
    ) -> Result<Vec<T>, OkxError> {
        let mut all = Vec::new();
        let mut after: Option<String> = None;
        let limit = PAGE_LIMIT.to_string();

        for page in 0..MAX_PAGES {
            if page > 0 {
                pace(endpoint.pacing_ms()).await;
            }

            let mut query: Vec<(&str, &str)> = base_query.to_vec();
            query.push(("limit", &limit));
            if let Some(cursor) = after.as_deref() {
                query.push(("after", cursor));
            }

            let batch: Vec<T> = self.inner.get_json(endpoint, &query).await?;
            let batch_len = batch.len();
            let next_cursor = batch.last().and_then(&cursor_of);
            all.extend(batch);

            if batch_len < PAGE_LIMIT {
                break;
            }
            if next_cursor.is_none() || next_cursor == after {
                break;
            }
            after = next_cursor;
        }

        Ok(all)
    }
}

fn build_request_path(path: &str, query: &[(&str, &str)]) -> String {
    if query.is_empty() {
        return path.to_string();
    }

    let encoded: Vec<String> = query
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect();
    format!("{path}?{}", encoded.join("&"))
}

fn percent_encode(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                output.push(byte as char);
            }
            _ => {
                output.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    output
}

fn is_auth_or_access_block(code: &str) -> bool {
    // 50100–50120: chave inválida, timestamp expirado (50102), IP fora da whitelist (50110),
    // assinatura inválida (50113), passphrase inválida (50105), etc.
    matches!(code.parse::<u32>(), Ok(50100..=50120 | 50004 | 50005))
}

fn extract_code_and_message(body: &str) -> (Option<String>, String) {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
        let code = value["code"].as_str().map(str::to_string);
        let msg = value["msg"]
            .as_str()
            .filter(|text| !text.is_empty())
            .unwrap_or("erro sem mensagem")
            .to_string();
        return (code, msg);
    }

    (None, extract_error_message(body))
}

fn extract_error_message(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        "sem detalhes".to_string()
    } else {
        trimmed.chars().take(200).collect()
    }
}

fn sanitize_http_error(error: &client::Error) -> String {
    match error {
        client::Error::Connection(inner) if inner.is_timeout() => "tempo limite excedido".to_string(),
        client::Error::Connection(_) => "não foi possível conectar ao servidor da OKX".to_string(),
        other => other.to_string(),
    }
}

async fn pace(ms: u64) {
    if matches!(laravel::config().app.env, Environment::Testing) {
        return;
    }
    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
}

async fn backoff_before_retry(attempt: usize, retry_after: Option<&str>) {
    if matches!(laravel::config().app.env, Environment::Testing) {
        return;
    }
    let seconds = retry_after
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(|secs| secs.min(10))
        .unwrap_or(1u64 << attempt);
    tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;
}
