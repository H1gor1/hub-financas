//! Conversão USD→BRL para os lançamentos importados pela OKX.

use std::future::Future;
use std::pin::Pin;

use laravel::time::civil::Date;

use crate::services::quotes::ptax;

pub type PtaxFuture<'a> = Pin<Box<dyn Future<Output = laravel::Result<Option<rust_decimal::Decimal>>> + Send + 'a>>;

/// Interface de consulta da taxa PTAX (BRL por 1 USD) para a data de um lançamento.
pub trait PtaxProvider: Send + Sync {
    fn usd_brl_on<'a>(&'a self, date: Date) -> PtaxFuture<'a>;
}

/// Usa a PTAX de venda mais recente na data do lançamento ou antes dela.
#[derive(Clone, Copy, Debug, Default)]
pub struct DatabasePtaxProvider;

impl PtaxProvider for DatabasePtaxProvider {
    fn usd_brl_on<'a>(&'a self, date: Date) -> PtaxFuture<'a> {
        Box::pin(async move {
            ptax::usd_brl_on(date)
                .await?
                .map(|rate| rate.normalized().to_string().parse::<rust_decimal::Decimal>())
                .transpose()
                .map_err(Into::into)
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
