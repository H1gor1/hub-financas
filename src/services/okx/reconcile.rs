//! Conciliação somente leitura: compara saldos reais da OKX (trading + funding + Simple Earn)
//! com as posições/saldos calculados no livro-razão local. Nunca altera o banco de dados.

use std::collections::{BTreeMap, BTreeSet};

use laravel::db;
use laravel::numeric::Decimal as FrameworkDecimal;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::client::VerifiedOkxClient;
use super::types::{OkxError, OpenPosition};
use crate::models::{Account, Asset, PositionDaily};
use crate::services::balances;

/// Tolerância para diferenças residuais de arredondamento em cripto (1 satoshi = 1e-8).
const MATCH_TOLERANCE: Decimal = Decimal::from_parts(1, 0, 0, false, 8);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OkxBalanceBreakdown {
    pub trading: String,
    pub funding: String,
    pub savings: String,
    pub total: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SuggestedAdjustment {
    BalanceAdjustment { delta: String },
    PositionAdjustment { target_quantity: String, delta: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurrencyDivergence {
    pub currency: String,
    pub okx: OkxBalanceBreakdown,
    pub computed_quantity: String,
    pub difference: String,
    pub matches: bool,
    pub suggestion: Option<SuggestedAdjustment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconciliationReport {
    /// `None` quando ainda não existe conta OKX local (leitura ao vivo sem escrita no banco).
    pub account_id: Option<i64>,
    pub total_valuation_usd: Option<String>,
    pub currencies: Vec<CurrencyDivergence>,
    pub divergences_count: usize,
    pub open_positions: Vec<OpenPosition>,
}

#[derive(Debug, thiserror::Error)]
pub enum ReconcileError {
    #[error(transparent)]
    Okx(#[from] OkxError),
    #[error("{0}")]
    App(laravel::Error),
}

impl From<laravel::Error> for ReconcileError {
    fn from(error: laravel::Error) -> Self {
        Self::App(error)
    }
}

/// Consulta saldos (trading, funding, earn), avaliação total e posições abertas na OKX
/// e devolve divergências como sugestões — sem gravar nada no banco.
pub async fn check(
    client: &VerifiedOkxClient,
    account: Option<&Account>,
) -> Result<ReconciliationReport, ReconcileError> {
    let trading = client.trading_balances().await?;
    let funding = client.funding_balances().await?;
    let savings = client.savings_balances().await?;
    let valuation = client.asset_valuation(Some("USD")).await?;
    let open_positions = client.positions().await?;

    let mut okx_by_ccy: BTreeMap<String, (Decimal, Decimal, Decimal)> = BTreeMap::new();

    for acct in trading {
        for detail in acct.details {
            let amount = parse_decimal(&detail.eq)
                .or_else(|| detail.cash_bal.as_deref().and_then(parse_decimal))
                .unwrap_or(Decimal::ZERO);
            if amount.is_zero() {
                continue;
            }
            let entry = okx_by_ccy.entry(normalize_symbol(&detail.ccy)).or_default();
            entry.0 += amount;
        }
    }

    for item in funding {
        let amount = parse_decimal(&item.bal).unwrap_or(Decimal::ZERO);
        if amount.is_zero() {
            continue;
        }
        let entry = okx_by_ccy.entry(normalize_symbol(&item.ccy)).or_default();
        entry.1 += amount;
    }

    for item in savings {
        let amount = parse_decimal(&item.amt).unwrap_or(Decimal::ZERO);
        if amount.is_zero() {
            continue;
        }
        let entry = okx_by_ccy.entry(normalize_symbol(&item.ccy)).or_default();
        entry.2 += amount;
    }

    let (local_positions, local_brl_cash) = match account {
        Some(account) => (
            local_asset_positions(account.id).await?,
            to_rust(&balances::balance(account.id).await?),
        ),
        None => (BTreeMap::new(), Decimal::ZERO),
    };

    let mut all_currencies: BTreeSet<String> = okx_by_ccy.keys().cloned().collect();
    all_currencies.extend(local_positions.keys().cloned());
    if !local_brl_cash.is_zero() {
        all_currencies.insert("BRL".to_string());
    }

    let mut currencies = Vec::new();
    for ccy in all_currencies {
        let (tr, fn_bal, sv) = okx_by_ccy.get(&ccy).copied().unwrap_or_default();
        let okx_total = (tr + fn_bal + sv).normalize();

        // Caixa da conta em `services::balances` é sempre BRL (`asset_id IS NULL`);
        // demais moedas/criptos (`BTC`, `USDT`, `USD`...) vêm das posições de ativos.
        let (computed, is_cash) = if ccy == "BRL" {
            (local_brl_cash, true)
        } else {
            (local_positions.get(&ccy).copied().unwrap_or(Decimal::ZERO), false)
        };

        if okx_total.is_zero() && computed.is_zero() {
            continue;
        }

        let diff = (okx_total - computed).normalize();
        let matches = diff.abs() <= MATCH_TOLERANCE;
        let suggestion = if matches {
            None
        } else if is_cash {
            Some(SuggestedAdjustment::BalanceAdjustment {
                delta: diff.to_string(),
            })
        } else {
            Some(SuggestedAdjustment::PositionAdjustment {
                target_quantity: okx_total.to_string(),
                delta: diff.to_string(),
            })
        };

        currencies.push(CurrencyDivergence {
            currency: ccy,
            okx: OkxBalanceBreakdown {
                trading: tr.normalize().to_string(),
                funding: fn_bal.normalize().to_string(),
                savings: sv.normalize().to_string(),
                total: okx_total.to_string(),
            },
            computed_quantity: computed.normalize().to_string(),
            difference: diff.to_string(),
            matches,
            suggestion,
        });
    }

    let divergences_count = currencies.iter().filter(|item| !item.matches).count();
    let total_valuation_usd = valuation
        .into_iter()
        .next()
        .map(|entry| entry.total_bal)
        .filter(|value| !value.trim().is_empty());

    Ok(ReconciliationReport {
        account_id: account.map(|acc| acc.id),
        total_valuation_usd,
        currencies,
        divergences_count,
        open_positions,
    })
}

/// Posição atual por ativo na conta, sempre referenciada pela última data consolidada (`account_id IS NULL`)
/// para não ressuscitar saldos antigos quando o ativo foi zerado nessa conta.
async fn local_asset_positions(account_id: i64) -> laravel::Result<BTreeMap<String, Decimal>> {
    let rows = db::query!(
        "WITH latest AS ( \
             SELECT DISTINCT ON (asset_id) asset_id, on_date \
             FROM positions_daily \
             WHERE account_id IS NULL \
             ORDER BY asset_id, on_date DESC \
         ) \
         SELECT upper(a.symbol) AS symbol, p.quantity \
         FROM latest l \
         JOIN positions_daily p \
           ON p.asset_id = l.asset_id \
          AND p.on_date = l.on_date \
          AND p.account_id = {account_id} \
         JOIN assets a ON a.id = l.asset_id \
         WHERE a.deleted_at IS NULL"
    )
    .select()
    .await?;

    let mut positions = BTreeMap::new();
    for row in rows {
        let symbol: String = row.try_get("symbol")?;
        let qty: FrameworkDecimal = row.try_get("quantity")?;
        let qty = to_rust(&qty);
        if !qty.is_zero() {
            positions.insert(symbol, qty);
        }
    }

    // Garante que `Asset` e `PositionDaily` continuem alinhados com o schema.
    let _ = (Asset::symbol, PositionDaily::quantity);

    Ok(positions)
}

fn normalize_symbol(symbol: &str) -> String {
    symbol.trim().to_uppercase()
}

fn parse_decimal(value: &str) -> Option<Decimal> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<Decimal>().ok().map(|number| number.normalize())
}

fn to_rust(value: &FrameworkDecimal) -> Decimal {
    value
        .to_string()
        .parse::<Decimal>()
        .unwrap_or(Decimal::ZERO)
        .normalize()
}
