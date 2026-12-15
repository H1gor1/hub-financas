use std::future::Future;

pub use http::{HeaderMap, Response};
use jiff::{SignedDuration, Timestamp};
use serde::de::DeserializeOwned;
pub use url::Url;

use crate::ProviderError;

pub trait Transport {
    fn get(
        &self,
        url: Url,
        headers: &[(&str, &str)],
    ) -> impl Future<Output = Result<Response<Vec<u8>>, ProviderError>> + Send;
}

pub(crate) fn endpoint(base: &str, segments: &[&str]) -> Result<Url, ProviderError> {
    let mut url = Url::parse(base).map_err(|_| ProviderError::Url)?;
    let local_http = url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if (url.scheme() != "https" && !local_http)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ProviderError::Url);
    }
    url.path_segments_mut()
        .map_err(|()| ProviderError::Url)?
        .pop_if_empty()
        .extend(segments.iter().copied());
    Ok(url)
}

pub(crate) fn status(response: &Response<Vec<u8>>) -> Result<(), ProviderError> {
    match response.status().as_u16() {
        200..=299 => Ok(()),
        401 => Err(ProviderError::Unauthorized),
        402 => Err(ProviderError::QuotaExceeded),
        404 => Err(ProviderError::NotFound),
        429 => Err(ProviderError::RateLimited),
        code => Err(ProviderError::Http(code)),
    }
}

pub(crate) fn json<T: DeserializeOwned>(response: &Response<Vec<u8>>) -> Result<T, ProviderError> {
    serde_json::from_slice(response.body()).map_err(|_| ProviderError::Decode("JSON inesperado"))
}

pub(crate) fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

pub(crate) fn retry_at(headers: &HeaderMap, now: Timestamp) -> Option<Timestamp> {
    let value = header(headers, "retry-after")?;
    if let Ok(seconds) = value.parse::<u64>() {
        return now
            .checked_add(SignedDuration::from_secs(i64::try_from(seconds).ok()?))
            .ok();
    }
    Timestamp::try_from(httpdate::parse_http_date(value).ok()?).ok()
}

pub(crate) fn exact_decimal<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<rust_decimal::Decimal, D::Error> {
    let raw = <Box<serde_json::value::RawValue> as serde::Deserialize>::deserialize(deserializer)?;
    let value = raw.get().trim_matches('"');
    rust_decimal::Decimal::from_str_exact(value)
        .or_else(|_| rust_decimal::Decimal::from_scientific(value))
        .map_err(serde::de::Error::custom)
}

pub(crate) fn optional_decimal<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<rust_decimal::Decimal>, D::Error> {
    let value = <Option<ExactDecimal> as serde::Deserialize>::deserialize(deserializer)?;
    Ok(value.map(|decimal| decimal.0))
}

#[derive(serde::Deserialize)]
pub(crate) struct ExactDecimal(#[serde(deserialize_with = "exact_decimal")] pub rust_decimal::Decimal);
