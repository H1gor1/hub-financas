//! Assinatura HMAC-SHA256 da OKX API v5 (exclusivamente `GET`) e validação de permissão somente leitura.
//!
//! Referência oficial: https://www.okx.com/docs-v5/en/#overview-rest-authentication-signature

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use laravel::time::{Dates, Timestamp};
use sha2::Sha256;

use super::types::OkxError;

type HmacSha256 = Hmac<Sha256>;

/// Formata um instante UTC no padrão ISO-8601 com milissegundos exigido por `OK-ACCESS-TIMESTAMP`.
pub fn format_timestamp(timestamp: Timestamp) -> String {
    let millis = timestamp.subsec_nanosecond().div_euclid(1_000_000);
    format!("{}.{:03}Z", timestamp.format("%Y-%m-%dT%H:%M:%S"), millis)
}

/// Gera `OK-ACCESS-SIGN` para requisições `GET` sem corpo:
/// `Base64(HMAC-SHA256(secret_key, timestamp + "GET" + request_path))`.
///
/// O método é fixado em `"GET"` e o corpo é sempre vazio para impedir assinatura de escrita.
pub fn sign_get(secret_key: &str, timestamp: &str, request_path: &str) -> String {
    let prehash = format!("{timestamp}GET{request_path}");
    let mut mac =
        HmacSha256::new_from_slice(secret_key.as_bytes()).expect("HMAC-SHA256 aceita chaves de qualquer tamanho");
    mac.update(prehash.as_bytes());
    STANDARD.encode(mac.finalize().into_bytes())
}

/// Recusa qualquer chave cuja lista de permissões em `/api/v5/account/config`
/// não seja estritamente `read_only` (rejeita `trade`, `withdraw`, vazio ou desconhecido).
pub fn validate_read_only_perm(perm: &str) -> Result<(), OkxError> {
    let permissions: Vec<&str> = perm
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .collect();

    if permissions.is_empty() || permissions.iter().any(|entry| *entry != "read_only") {
        return Err(OkxError::UnsafeKeyPermissions(perm.trim().to_string()));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_get_request_with_known_hmac_sha256_vector() {
        // Vetor calculado de forma independente:
        // Base64(HMAC-SHA256("secret-key-example", "2020-12-08T09:08:57.715ZGET/api/v5/account/balance?ccy=BTC"))
        let signature = sign_get(
            "secret-key-example",
            "2020-12-08T09:08:57.715Z",
            "/api/v5/account/balance?ccy=BTC",
        );

        assert_eq!(signature, "KT0967Gq5wRPV1rV+6JL7QGAbzlg3mm08jpD96vodyY=");
    }

    #[test]
    fn formats_iso8601_utc_timestamp_with_milliseconds() {
        let timestamp: Timestamp = "2020-12-08T09:08:57.715Z".parse().unwrap();
        assert_eq!(format_timestamp(timestamp), "2020-12-08T09:08:57.715Z");
    }

    #[test]
    fn accepts_only_strict_read_only_permission() {
        assert_eq!(validate_read_only_perm("read_only"), Ok(()));
        assert_eq!(validate_read_only_perm(" read_only "), Ok(()));

        for unsafe_perm in [
            "",
            "   ",
            "trade",
            "withdraw",
            "read_only,trade",
            "read_only,withdraw",
            "read_only, trade, withdraw",
            "READ_ONLY",
            "other",
        ] {
            assert!(
                matches!(
                    validate_read_only_perm(unsafe_perm),
                    Err(OkxError::UnsafeKeyPermissions(_))
                ),
                "esperava recusa para permissão '{unsafe_perm}'"
            );
        }
    }
}
