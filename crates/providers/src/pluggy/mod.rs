//! Contrato da API de dados da Pluggy. Apenas autenticação e Connect usam POST.
mod types;
pub use types::*;

use crate::{
    ProviderError as Error,
    http::{self, Response, Url},
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json, value::RawValue};
use std::{fmt, future::Future, time::Duration};

pub trait Transport {
    fn send(
        &self,
        url: Url,
        key: Option<&str>,
        body: Option<&Value>,
    ) -> impl Future<Output = Result<Response<Vec<u8>>, Error>> + Send;
}

pub struct Client<T> {
    transport: T,
    client_id: String,
    secret: String,
    key: Option<String>,
}

impl<T> fmt::Debug for Client<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PluggyClient([REDACTED])")
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectToken {
    access_token: String,
}

#[derive(Clone, Copy)]
enum Endpoint<'a> {
    Auth,
    ConnectToken,
    Connectors,
    Items,
    Item(&'a str),
    Accounts,
    Transactions,
    Bills,
    Investments,
}

impl Endpoint<'_> {
    fn url(self) -> Result<Url, Error> {
        use Endpoint::*;
        let path: &[&str] = match self {
            Auth => &["auth"],
            ConnectToken => &["connect_token"],
            Connectors => &["connectors"],
            Items => &["v2", "items"],
            Item(id) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') => &["items", id],
            Item(_) => return Err(Error::Url),
            Accounts => &["accounts"],
            Transactions => &["v2", "transactions"],
            Bills => &["bills"],
            Investments => &["v2", "investments"],
        };
        http::endpoint("https://api.pluggy.ai", path)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    results: Vec<T>,
    page: u32,
    total_pages: u32,
}

#[derive(Deserialize)]
struct Cursor<T> {
    results: Vec<T>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    next: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Snapshot {
    pub item_id: String,
    pub accounts: Vec<AccountSnapshot>,
    #[serde(default)]
    pub investments: Vec<Box<RawValue>>,
}

#[derive(Serialize, Deserialize)]
pub struct AccountSnapshot {
    pub account: Box<RawValue>,
    #[serde(default)]
    pub transactions: Vec<Box<RawValue>>,
    #[serde(default)]
    pub bills: Vec<Box<RawValue>>,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T, client_id: String, secret: String) -> Self {
        Self {
            transport,
            client_id,
            secret,
            key: None,
        }
    }

    pub async fn connect_token(
        &mut self,
        item_id: Option<&str>,
        oauth_return: Option<String>,
    ) -> Result<ConnectToken, Error> {
        let mut body = json!({"options":{}});
        if let Some(id) = item_id {
            body["itemId"] = json!(id);
        } else {
            body["options"]["products"] = json!([
                "ACCOUNTS",
                "CREDIT_CARDS",
                "TRANSACTIONS",
                "PAYMENT_DATA",
                "INVESTMENTS"
            ]);
        }
        if let Some(url) = oauth_return {
            body["options"]["oauthRedirectUri"] = json!(url);
        }
        self.request(Endpoint::ConnectToken.url()?, Some(&body)).await
    }

    pub async fn connector_ids(&mut self) -> Result<Vec<u64>, Error> {
        let mut url = Endpoint::Connectors.url()?;
        url.query_pairs_mut().append_pair("isOpenFinance", "true");
        let page: Page<Connector> = self.request(url, None).await?;
        let ids: Vec<_> = page
            .results
            .into_iter()
            .filter(|c| c.is_open_finance)
            .map(|c| c.id)
            .collect();
        if ids.is_empty() {
            return Err(Error::Decode("sem conectores Open Finance"));
        }
        Ok(ids)
    }

    pub async fn item(&mut self, id: &str) -> Result<Item, Error> {
        let item: Item = self.request(Endpoint::Item(id).url()?, None).await?;
        if item.id != id {
            return Err(Error::Decode("item divergente"));
        }
        Ok(item)
    }

    pub async fn items(&mut self) -> Result<Vec<Item>, Error> {
        self.cursor(Endpoint::Items, None).await
    }

    pub async fn accounts(&mut self, item_id: &str) -> Result<Vec<Account>, Error> {
        self.pages(Endpoint::Accounts, "itemId", item_id).await
    }

    pub async fn transactions(&mut self, account_id: &str) -> Result<Vec<Transaction>, Error> {
        self.cursor(Endpoint::Transactions, Some(("accountId", account_id)))
            .await
    }

    pub async fn bills(&mut self, account_id: &str) -> Result<Vec<Bill>, Error> {
        self.pages(Endpoint::Bills, "accountId", account_id).await
    }

    pub async fn investments(&mut self, item_id: &str) -> Result<Vec<Investment>, Error> {
        self.cursor(Endpoint::Investments, Some(("itemId", item_id))).await
    }

    // Preserva campos ainda desconhecidos e os decimais originais para a conciliação.
    pub async fn snapshot(&mut self, item_id: &str) -> Result<Snapshot, Error> {
        let raw: Vec<Box<RawValue>> = self.pages(Endpoint::Accounts, "itemId", item_id).await?;
        let mut accounts = Vec::new();
        for account in raw {
            let data: Account = serde_json::from_str(account.get()).map_err(|_| Error::Decode("conta inválida"))?;
            let transactions = self
                .cursor(Endpoint::Transactions, Some(("accountId", &data.id)))
                .await?;
            let bills = if data.kind == AccountType::Credit {
                self.pages(Endpoint::Bills, "accountId", &data.id).await?
            } else {
                vec![]
            };
            accounts.push(AccountSnapshot {
                account,
                transactions,
                bills,
            });
        }
        let investments = self.cursor(Endpoint::Investments, Some(("itemId", item_id))).await?;
        Ok(Snapshot {
            item_id: item_id.to_owned(),
            accounts,
            investments,
        })
    }

    async fn pages<R: DeserializeOwned>(
        &mut self,
        endpoint: Endpoint<'_>,
        field: &str,
        id: &str,
    ) -> Result<Vec<R>, Error> {
        let mut results = Vec::new();
        for number in 1..=10000 {
            let mut url = endpoint.url()?;
            url.query_pairs_mut()
                .append_pair(field, id)
                .append_pair("pageSize", "500")
                .append_pair("page", &number.to_string());
            let page: Page<R> = self.request(url, None).await?;
            if page.page != number {
                return Err(Error::Decode("página divergente"));
            }
            results.extend(page.results);
            if number >= page.total_pages {
                return Ok(results);
            }
        }
        Err(Error::Decode("excesso de páginas"))
    }

    async fn cursor<R: DeserializeOwned>(
        &mut self,
        endpoint: Endpoint<'_>,
        filter: Option<(&str, &str)>,
    ) -> Result<Vec<R>, Error> {
        let mut url = endpoint.url()?;
        if let Some((name, value)) = filter {
            url.query_pairs_mut().append_pair(name, value);
        }
        let mut results = Vec::new();
        for _ in 0..10000 {
            let page: Cursor<R> = self.request(url.clone(), None).await?;
            results.extend(page.results);
            let Some(next) = page.next else { return Ok(results) };
            // O cursor v2 já inclui a query completa. Nunca pode substituir a origem ou o caminho.
            let query = next
                .strip_prefix('?')
                .filter(|v| !v.is_empty() && Some(*v) != url.query())
                .ok_or(Error::Decode("cursor inválido"))?;
            url.set_query(Some(query));
        }
        Err(Error::Decode("excesso de páginas"))
    }

    async fn request<R: DeserializeOwned>(&mut self, url: Url, body: Option<&Value>) -> Result<R, Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Auth {
            api_key: String,
        }
        for attempt in 0..=1 {
            if self.key.is_none() {
                let credentials = json!({"clientId":self.client_id,"clientSecret":self.secret});
                let auth: Auth = self.send(Endpoint::Auth.url()?, Some(&credentials)).await?;
                self.key = Some(auth.api_key);
            }
            match self.send(url.clone(), body).await {
                Err(Error::Unauthorized) if attempt == 0 => self.key = None,
                result => return result,
            }
        }
        Err(Error::Unauthorized)
    }

    async fn send<R: DeserializeOwned>(&self, url: Url, body: Option<&Value>) -> Result<R, Error> {
        for attempt in 0..=2 {
            let response = self.transport.send(url.clone(), self.key.as_deref(), body).await?;
            match http::status(&response) {
                Err(Error::RateLimited) if attempt < 2 => {
                    let now = Timestamp::now();
                    let wait = http::retry_at(response.headers(), now)
                        .map(|at| Duration::try_from(at.duration_since(now)).unwrap_or_default())
                        .unwrap_or(Duration::from_secs(1 << attempt));
                    if wait > Duration::from_secs(60) {
                        return Err(Error::RateLimited);
                    }
                    tokio::time::sleep(wait).await;
                }
                other => {
                    other?;
                    return http::json(&response);
                }
            }
        }
        Err(Error::RateLimited)
    }
}
