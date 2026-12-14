//! Hashes da importação idempotente.
//!
//! `key_hash` identifica a linha; `content_hash` identifica linha + valores.
//! Linhas idênticas legítimas (duas compras iguais no mesmo dia) recebem um número de
//! ocorrência (1, 2…) na ordem do arquivo, para não virarem uma só.

use std::collections::HashMap;

use sha2::{Digest, Sha256};

pub(crate) fn sha256(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// Conta quantas vezes cada chave base já apareceu no arquivo.
#[derive(Default)]
pub(crate) struct Occurrences(HashMap<String, u32>);

impl Occurrences {
    /// Devolve (key_hash, content_hash) para a linha.
    pub fn hashes(&mut self, key_parts: &[String], value_parts: &[String]) -> (String, String) {
        let base = key_parts.join("|");
        let n = self.0.entry(base.clone()).and_modify(|n| *n += 1).or_insert(1);
        let key_hash = sha256(&format!("{base}#{n}"));
        let content_hash = sha256(&format!("{key_hash}|{}", value_parts.join("|")));
        (key_hash, content_hash)
    }
}
