use std::collections::BTreeMap;

use jiff::civil::{Date, DateTime};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::ProviderError;
use crate::http::{self, Transport};

pub const BASE_URL: &str = "https://olinda.bcb.gov.br/olinda/servico/PTAX/versao/v1/odata";

pub struct PtaxClient<T> {
    pub transport: T,
    pub base_url: String,
}

impl<T: Transport> PtaxClient<T> {
    pub async fn usd_brl(&self, from: Date, to: Date) -> Result<BTreeMap<Date, Decimal>, ProviderError> {
        let mut url = http::endpoint(
            &self.base_url,
            &["CotacaoDolarPeriodo(dataInicial=@dataInicial,dataFinalCotacao=@dataFinalCotacao)"],
        )?;
        url.query_pairs_mut()
            .append_pair("@dataInicial", &olinda_date(from))
            .append_pair("@dataFinalCotacao", &olinda_date(to))
            .append_pair("$format", "json");
        let response = self.transport.get(url, &[]).await?;
        http::status(&response)?;
        let payload: Payload = http::json(&response)?;
        let mut rows = payload.value;
        rows.sort_by_key(|row| row.data_hora_cotacao);
        Ok(rows
            .into_iter()
            .filter(|row| row.cotacao_venda > Decimal::ZERO)
            .map(|row| (row.data_hora_cotacao.date(), row.cotacao_venda))
            .filter(|(day, _)| *day >= from && *day <= to)
            .collect())
    }
}

fn olinda_date(date: Date) -> String {
    format!("'{:02}-{:02}-{:04}'", date.month(), date.day(), date.year())
}

#[derive(Deserialize)]
struct Payload {
    value: Vec<Rate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rate {
    #[serde(deserialize_with = "http::exact_decimal")]
    cotacao_venda: Decimal,
    data_hora_cotacao: DateTime,
}
