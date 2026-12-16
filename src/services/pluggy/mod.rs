//! Integração Pluggy Open Finance: cliente HTTP, sincronização idempotente para o modelo
//! de extratos/faturas e conferência contra dumps locais (`pluggy:dump`).

pub mod matching;
pub mod reconcile;
pub mod sync;

use crate::config::services::Pluggy;
use laravel::{http::client, prelude::*};
use providers::{
    ProviderError,
    http::{Response, Url},
    pluggy::{Client, Transport},
};
use serde_json::Value;

struct Http(client::Client);

pub fn client(config: &Pluggy) -> Option<Client<impl Transport>> {
    let http = client::Client::new().configure_transport(|transport| {
        transport
            .connect_timeout(std::time::Duration::from_secs(8))
            .redirect(client::reqwest::redirect::Policy::none())
    });
    config.client(Http(http))
}

impl Transport for Http {
    async fn send(
        &self,
        url: Url,
        key: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Response<Vec<u8>>, ProviderError> {
        let mut request = match body {
            Some(data) => self.0.post(url.as_str()).json(data),
            None => self.0.get(url.as_str()),
        };
        if let Some(key) = key {
            request = request.header("X-API-KEY", key);
        }
        let response = request
            .timeout(20.seconds())
            .await
            .map_err(|_| ProviderError::Transport)?;
        let mut wire = Response::new(response.bytes().to_vec());
        *wire.status_mut() = response.status();
        *wire.headers_mut() = response.headers().clone();
        Ok(wire)
    }
}
