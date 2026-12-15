//! Integração OKX API v5 estritamente somente leitura.
//!
//! - `signing`: assinatura HMAC-SHA256 (`GET` apenas) e validação estrita de `perm == "read_only"`;
//! - `types`: modelos de resposta da OKX v5 e erros sem vazar segredos;
//! - `client`: cliente HTTP construído sobre `laravel::http::client` com lista fechada de endpoints `GET`;
//! - `fx`: ponto de integração para taxa USD→BRL via PTAX (preenchida pelo worker de cotações);
//! - `reconcile`: comparação somente leitura de saldos/posições OKX × livro-razão local;
//! - `sync`: importação idempotente (`origin = import_okx`) respeitando `locked_fields` e `deleted_at`.

pub mod client;
pub mod fx;
pub mod reconcile;
pub mod signing;
pub mod sync;
pub mod types;
