//! Ponto de integração USD→BRL via PTAX (Banco Central).
//!
//! A sincronização das taxas PTAX é responsabilidade do worker de cotações.
//! Este módulo apenas consulta a tabela disponível no banco (`fx_rates` ou `prices` para `USD`)
//! e devolve `None` quando a taxa ainda não existir, sem depender diretamente do módulo de cotações.

use std::future::Future;
use std::pin::Pin;

use laravel::db;
use laravel::numeric::Decimal;
use laravel::time::civil::Date;

pub type PtaxFuture<'a> = Pin<Box<dyn Future<Output = laravel::Result<Option<rust_decimal::Decimal>>> + Send + 'a>>;

/// Interface de consulta da taxa PTAX (BRL por 1 USD) para a data de um lançamento.
pub trait PtaxProvider: Send + Sync {
    fn usd_brl_on<'a>(&'a self, date: Date) -> PtaxFuture<'a>;
}

/// Consulta PTAX no banco quando a tabela de câmbio (`fx_rates`) ou de preços (`prices` + ativo `USD`)
/// já tiver sido criada e populada pelo módulo de cotações.
#[derive(Clone, Copy, Debug, Default)]
pub struct DatabasePtaxProvider;

impl PtaxProvider for DatabasePtaxProvider {
    fn usd_brl_on<'a>(&'a self, date: Date) -> PtaxFuture<'a> {
        Box::pin(async move {
            if let Some(rate) = lookup_fx_rates(date).await? {
                return Ok(Some(rate));
            }
            lookup_usd_price(date).await
        })
    }
}

/// Provedor fixo útil em testes automatizados para validar a conversão USD→BRL sem internet.
#[derive(Clone, Debug)]
pub struct FixedPtaxProvider {
    pub rate: Option<rust_decimal::Decimal>,
}

impl PtaxProvider for FixedPtaxProvider {
    fn usd_brl_on<'a>(&'a self, _date: Date) -> PtaxFuture<'a> {
        let rate = self.rate;
        Box::pin(async move { Ok(rate) })
    }
}

async fn lookup_fx_rates(date: Date) -> laravel::Result<Option<rust_decimal::Decimal>> {
    if !table_exists("fx_rates").await? {
        return Ok(None);
    }

    let row = db::query!(
        "SELECT rate FROM fx_rates \
         WHERE upper(base_currency) = 'USD' AND upper(quote_currency) = 'BRL' AND on_date <= {date} \
         ORDER BY on_date DESC LIMIT 1"
    )
    .select_one()
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    let rate: Decimal = row.try_get("rate")?;
    Ok(parse_positive(&rate.to_string()))
}

async fn lookup_usd_price(date: Date) -> laravel::Result<Option<rust_decimal::Decimal>> {
    if !table_exists("prices").await? {
        return Ok(None);
    }

    let row = db::query!(
        "SELECT p.close FROM prices p \
         JOIN assets a ON a.id = p.asset_id \
         WHERE upper(a.symbol) = 'USD' AND a.deleted_at IS NULL \
           AND upper(p.currency) = 'BRL' AND p.on_date <= {date} \
         ORDER BY p.on_date DESC, \
           CASE p.source \
             WHEN 'manual' THEN 1 \
             WHEN 'ptax' THEN 2 \
             WHEN 'bcb' THEN 2 \
             WHEN 'brapi' THEN 3 \
             WHEN 'coingecko' THEN 4 \
             ELSE 5 \
           END ASC \
         LIMIT 1"
    )
    .select_one()
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    let close: Decimal = row.try_get("close")?;
    Ok(parse_positive(&close.to_string()))
}

async fn table_exists(name: &str) -> laravel::Result<bool> {
    let qualified = format!("public.{name}");
    let row = db::query!("SELECT to_regclass({qualified})::text AS reg")
        .select_one()
        .await?;

    let exists = row
        .and_then(|row| row.try_get::<Option<String>>("reg").ok())
        .flatten()
        .is_some();
    Ok(exists)
}

fn parse_positive(text: &str) -> Option<rust_decimal::Decimal> {
    let value = text.parse::<rust_decimal::Decimal>().ok()?.normalize();
    (value > rust_decimal::Decimal::ZERO).then_some(value)
}
