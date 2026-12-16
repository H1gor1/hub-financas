//! Cliente HTTP da OKX API v5 estritamente somente leitura.
//!
//! Garantias estruturais:
//! 1. Só aceita `base_url` HTTPS em hosts oficiais da OKX (e `okx.test` apenas em `testing`) e
//!    desativa redirecionamentos (`Policy::none()` + recusa de qualquer 3xx) para jamais encaminhar
//!    cabeçalhos `OK-ACCESS-*` a outro destino.
//! 2. Só existe uma lista fechada de endpoints `GET` de leitura (`ReadOnlyEndpoint`); não há
//!    nenhum método `POST`/`PUT`/`PATCH`/`DELETE` nem método genérico para caminhos arbitrários.
//! 3. Todos os métodos de consulta de saldo, posições e histórico vivem em `VerifiedOkxClient`,
//!    obtido apenas após `GET /api/v5/account/config` retornar exatamente 1 registro com `perm == "read_only"`.
//! 4. Usa `laravel::http::client::Client`, portanto `client::fake()` intercepta todas as chamadas nos testes.

use std::fmt;

use laravel::config::app::Environment;
use laravel::http::client::{self, Client, reqwest};
use laravel::prelude::*;
use serde::de::DeserializeOwned;

use super::signing::{format_timestamp, sign_get, validate_read_only_perm};
use super::types::{
    AccountConfig, AssetValuation, Bill, ConvertTrade, Deposit, FiatOrder, Fill, FundingBalance, FundingBill,
    OkxEnvelope, OkxError, OpenPosition, Paginated, SavingsBalance, TradingBalanceAccount, Withdrawal,
    sanitize_external_text,
};
use crate::config::services::{Okx, OkxCredentials};

pub const MAX_PAGES: usize = 20;
const PAGE_LIMIT: usize = 100;
const MAX_RATE_LIMIT_ATTEMPTS: usize = 3;
const MAX_MESSAGE_LEN: usize = 160;
const MAX_CODE_LEN: usize = 32;

/// Hosts oficiais documentados pela OKX API v5.
const ALLOWED_OKX_HOSTS: [&str; 5] = ["www.okx.com", "aws.okx.com", "my.okx.com", "app.okx.com", "eea.okx.com"];

/// Host sintético aceito exclusivamente no ambiente `testing` para `client::fake()`.
const TEST_FAKE_HOST: &str = "okx.test";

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
    FundingBillsHistory,
    ConvertHistory,
    FiatDepositOrders,
    FiatWithdrawalOrders,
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
            Self::FundingBillsHistory => "/api/v5/asset/bills-history",
            Self::ConvertHistory => "/api/v5/asset/convert/history",
            Self::FiatDepositOrders => "/api/v5/fiat/deposit-order-history",
            Self::FiatWithdrawalOrders => "/api/v5/fiat/withdrawal-order-history",
        }
    }

    /// Pausa mínima entre chamadas paginadas fora de `testing` para respeitar os rate limits da OKX v5.
    fn pacing_ms(self) -> u64 {
        match self {
            // asset-valuation e asset/bills-history: 1 req/s (folga conservadora).
            Self::AssetValuation | Self::FundingBillsHistory => 1_100,
            // fiat/*-order-history: 3 req/s.
            Self::FiatDepositOrders | Self::FiatWithdrawalOrders => 400,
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

/// Cliente já validado contra `/api/v5/account/config` com exatamente 1 registro e `perm == "read_only"`.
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
        Self::new(&config.base_url, credentials)
    }

    pub fn new(base_url: &str, credentials: OkxCredentials) -> Result<Self, OkxError> {
        let validated_base = validate_base_url(base_url)?;
        // Desativa redirecionamentos para nunca encaminhar cabeçalhos OK-ACCESS-* para outro host.
        let http = Client::new()
            .connect_timeout(10.seconds())
            .timeout(20.seconds())
            .user_agent("Patrimonio/0.1 (okx-read-only)")
            .configure_transport(|transport| transport.redirect(reqwest::redirect::Policy::none()));

        Ok(Self {
            http,
            base_url: validated_base,
            credentials,
        })
    }

    /// Trava obrigatória antes de qualquer leitura: consulta `GET /api/v5/account/config`,
    /// exige exatamente 1 registro e recusa a chave se `perm` não for exatamente `"read_only"`.
    pub async fn verify_read_only(self) -> Result<VerifiedOkxClient, OkxError> {
        let configs: Vec<AccountConfig> = self.get_json(ReadOnlyEndpoint::AccountConfig, &[]).await?;
        let [account_config] = <[AccountConfig; 1]>::try_from(configs).map_err(|items| {
            OkxError::Decode(format!(
                "esperava exatamente 1 registro em /api/v5/account/config, recebido {}",
                items.len()
            ))
        })?;

        let secrets = self.secret_values();
        validate_read_only_perm(&account_config.perm, &secrets)?;

        Ok(VerifiedOkxClient {
            inner: self,
            config: account_config,
        })
    }

    fn secret_values(&self) -> [&str; 3] {
        [
            self.credentials.api_key.as_str(),
            self.credentials.secret_key.as_str(),
            self.credentials.passphrase.as_str(),
        ]
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        endpoint: ReadOnlyEndpoint,
        query: &[(&str, &str)],
    ) -> Result<Vec<T>, OkxError> {
        let request_path = build_request_path(endpoint.path(), query);
        let url = format!("{}{}", self.base_url, request_path);
        let secrets = self.secret_values();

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
                .map_err(|error| OkxError::Http(sanitize_http_error(&error, &secrets)))?;

            let status = response.status().as_u16();
            if response.redirect() || (300..400).contains(&status) {
                return Err(OkxError::Blocked {
                    status,
                    code: None,
                    message: "redirecionamento HTTP recusado por segurança".to_string(),
                });
            }

            if status == 429 {
                let message = extract_error_message(&response.text(), &secrets);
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
                let (code, message) = extract_code_and_message(&response.text(), &secrets);
                return Err(OkxError::Blocked { status, code, message });
            }

            if !response.successful() {
                let (_, message) = extract_code_and_message(&response.text(), &secrets);
                return Err(OkxError::Http(format!("HTTP {status}: {message}")));
            }

            let envelope: OkxEnvelope<T> = response.json().map_err(|error| {
                OkxError::Decode(sanitize_external_text(&error.to_string(), MAX_MESSAGE_LEN, &secrets))
            })?;

            if envelope.code == "0" {
                return Ok(envelope.data);
            }

            let safe_code = sanitize_external_text(&envelope.code, MAX_CODE_LEN, &secrets);
            let safe_msg = non_empty_sanitized(&envelope.msg, "erro sem mensagem", &secrets);

            if envelope.code == "50011" {
                if attempt < MAX_RATE_LIMIT_ATTEMPTS {
                    backoff_before_retry(attempt, None).await;
                    continue;
                }
                return Err(OkxError::RateLimited {
                    code: safe_code,
                    message: safe_msg,
                });
            }

            if is_auth_or_access_block(&envelope.code) {
                return Err(OkxError::Blocked {
                    status,
                    code: Some(safe_code),
                    message: safe_msg,
                });
            }

            return Err(OkxError::ApiError {
                code: safe_code,
                message: safe_msg,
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
    pub async fn fills_history(&self) -> Result<Paginated<Fill>, OkxError> {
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
    pub async fn bills(&self) -> Result<Paginated<Bill>, OkxError> {
        self.fetch_paginated(ReadOnlyEndpoint::Bills, &[], |bill: &Bill| {
            (!bill.bill_id.is_empty()).then(|| bill.bill_id.clone())
        })
        .await
    }

    /// Arquivo de movimentos da conta nos últimos 3 meses (paginação reversa por `billId`).
    pub async fn bills_archive(&self) -> Result<Paginated<Bill>, OkxError> {
        self.fetch_paginated(ReadOnlyEndpoint::BillsArchive, &[], |bill: &Bill| {
            (!bill.bill_id.is_empty()).then(|| bill.bill_id.clone())
        })
        .await
    }

    /// Histórico de depósitos (paginação reversa por `ts`).
    pub async fn deposit_history(&self) -> Result<Paginated<Deposit>, OkxError> {
        self.fetch_paginated(ReadOnlyEndpoint::DepositHistory, &[], |deposit: &Deposit| {
            (!deposit.ts.is_empty()).then(|| deposit.ts.clone())
        })
        .await
    }

    /// Histórico de saques (paginação reversa por `ts`).
    pub async fn withdrawal_history(&self) -> Result<Paginated<Withdrawal>, OkxError> {
        self.fetch_paginated(ReadOnlyEndpoint::WithdrawalHistory, &[], |withdrawal: &Withdrawal| {
            (!withdrawal.ts.is_empty()).then(|| withdrawal.ts.clone())
        })
        .await
    }

    /// Movimentos da conta funding desde 2021 (paginação reversa por `billId` com `pagingType=2`).
    pub async fn funding_bills(&self) -> Result<Paginated<FundingBill>, OkxError> {
        self.fetch_paginated(
            ReadOnlyEndpoint::FundingBillsHistory,
            &[("pagingType", "2")],
            |bill: &FundingBill| (!bill.bill_id.is_empty()).then(|| bill.bill_id.clone()),
        )
        .await
    }

    /// Conversões ("Converter" / compra rápida) com os dois lados da troca (paginação reversa por `ts`).
    pub async fn convert_history(&self) -> Result<Paginated<ConvertTrade>, OkxError> {
        self.fetch_paginated(ReadOnlyEndpoint::ConvertHistory, &[], |trade: &ConvertTrade| {
            (!trade.ts.is_empty()).then(|| trade.ts.clone())
        })
        .await
    }

    /// Depósitos em moeda fiduciária (PIX). A OKX filtra por intervalo, não por cursor:
    /// lemos a página mais recente (até 100 ordens) e sinalizamos se ela veio cheia.
    pub async fn fiat_deposits(&self) -> Result<Paginated<FiatOrder>, OkxError> {
        self.single_page(ReadOnlyEndpoint::FiatDepositOrders).await
    }

    /// Saques em moeda fiduciária (PIX), com a mesma limitação de `fiat_deposits`.
    pub async fn fiat_withdrawals(&self) -> Result<Paginated<FiatOrder>, OkxError> {
        self.single_page(ReadOnlyEndpoint::FiatWithdrawalOrders).await
    }

    async fn single_page<T: DeserializeOwned>(&self, endpoint: ReadOnlyEndpoint) -> Result<Paginated<T>, OkxError> {
        let limit = PAGE_LIMIT.to_string();
        let items: Vec<T> = self.inner.get_json(endpoint, &[("limit", &limit)]).await?;
        let truncated = items.len() >= PAGE_LIMIT;
        Ok(Paginated { items, truncated })
    }

    async fn fetch_paginated<T: DeserializeOwned>(
        &self,
        endpoint: ReadOnlyEndpoint,
        base_query: &[(&str, &str)],
        cursor_of: impl Fn(&T) -> Option<String>,
    ) -> Result<Paginated<T>, OkxError> {
        let mut items = Vec::new();
        let mut after: Option<String> = None;
        let mut truncated = false;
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
            items.extend(batch);

            if batch_len < PAGE_LIMIT {
                break;
            }
            if next_cursor.is_none() || next_cursor == after {
                truncated = true;
                break;
            }
            if page + 1 == MAX_PAGES {
                truncated = true;
                break;
            }
            after = next_cursor;
        }

        Ok(Paginated { items, truncated })
    }
}

/// Valida `base_url`: exige HTTPS, sem credenciais/porta/caminho/query/fragmento e host na allowlist da OKX.
/// Em `Environment::Testing`, libera também `https://okx.test` para interceptação por `client::fake()`.
pub fn validate_base_url(raw: &str) -> Result<String, OkxError> {
    let trimmed = raw.trim();
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| OkxError::InvalidBaseUrl("URL malformada".to_string()))?;

    if parsed.scheme() != "https" {
        return Err(OkxError::InvalidBaseUrl("esquema deve ser https".to_string()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(OkxError::InvalidBaseUrl(
            "credenciais na URL não são permitidas".to_string(),
        ));
    }
    if parsed.port().is_some() {
        return Err(OkxError::InvalidBaseUrl(
            "porta customizada não é permitida".to_string(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(OkxError::InvalidBaseUrl(
            "query ou fragmento não são permitidos".to_string(),
        ));
    }
    if !matches!(parsed.path(), "" | "/") {
        return Err(OkxError::InvalidBaseUrl("caminho base não é permitido".to_string()));
    }

    let host = parsed
        .host_str()
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| OkxError::InvalidBaseUrl("host ausente".to_string()))?;

    let is_testing = matches!(laravel::config().app.env, Environment::Testing);
    let allowed = ALLOWED_OKX_HOSTS.contains(&host.as_str()) || (is_testing && host == TEST_FAKE_HOST);
    if !allowed {
        return Err(OkxError::InvalidBaseUrl(format!(
            "host '{}' não está na lista oficial da OKX",
            sanitize_external_text(&host, 64, &[])
        )));
    }

    Ok(format!("https://{host}"))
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

fn extract_code_and_message(body: &str, redact: &[&str]) -> (Option<String>, String) {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
        let code = value["code"]
            .as_str()
            .map(|text| sanitize_external_text(text, MAX_CODE_LEN, redact))
            .filter(|text| !text.is_empty());
        let msg = value["msg"]
            .as_str()
            .map(|text| non_empty_sanitized(text, "erro sem mensagem", redact))
            .unwrap_or_else(|| "erro sem mensagem".to_string());
        return (code, msg);
    }

    (None, extract_error_message(body, redact))
}

fn extract_error_message(body: &str, redact: &[&str]) -> String {
    non_empty_sanitized(body, "sem detalhes", redact)
}

fn non_empty_sanitized(input: &str, fallback: &str, redact: &[&str]) -> String {
    let safe = sanitize_external_text(input, MAX_MESSAGE_LEN, redact);
    if safe.is_empty() { fallback.to_string() } else { safe }
}

fn sanitize_http_error(error: &client::Error, redact: &[&str]) -> String {
    match error {
        client::Error::Connection(inner) if inner.is_timeout() => "tempo limite excedido".to_string(),
        client::Error::Connection(_) => "não foi possível conectar ao servidor da OKX".to_string(),
        client::Error::Status(response) => format!("HTTP {}", response.status().as_u16()),
        client::Error::Decode(_) => "falha ao decodificar resposta HTTP".to_string(),
        client::Error::Invalid(reason) => sanitize_external_text(&reason.to_string(), MAX_MESSAGE_LEN, redact),
        _ => "falha inesperada ao consultar OKX".to_string(),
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
