//! Leitura das planilhas da B3 (Área do Investidor).
//!
//! Este crate só transforma bytes de planilha em linhas tipadas, com hashes para a importação
//! idempotente. Decidir o que é novo/duplicado/alterado e gravar no banco é papel do app.

pub mod b3;
mod hash;
pub mod normalize;
pub mod statements;
mod xlsx;

use std::collections::BTreeMap;
use thiserror::Error;

/// Uma linha lida da planilha, com o resultado da interpretação (ok ou erro só dessa linha).
#[derive(Debug, Clone)]
pub struct ParsedRow<T> {
    /// Número da linha como aparece no Excel (o cabeçalho é a linha 1).
    pub line: usize,
    /// Identidade da linha (data, tipo, produto, entrada/saída e ocorrência). Igual = mesma linha.
    pub key_hash: String,
    /// Identidade + valores. Mesmo `key_hash` com `content_hash` diferente = linha alterada.
    pub content_hash: String,
    /// Cabeçalho → texto da célula, para mostrar na prévia e guardar em `import_rows.raw`.
    pub raw: BTreeMap<String, String>,
    pub result: Result<T, RowError>,
}

/// Erro que invalida o arquivo inteiro.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ImportError {
    #[error("não foi possível ler a planilha: {0}")]
    Unreadable(String),
    #[error("coluna obrigatória ausente: {0}")]
    MissingColumn(String),
    #[error("a planilha não tem nenhuma aba")]
    NoSheet,
    #[error("nenhuma aba de Posição B3 com cabeçalho válido. Abas ignoradas: {0}")]
    NoPositionSheet(String),
}

/// Erro que invalida só uma linha (as demais continuam).
#[derive(Debug, Clone, PartialEq, Error)]
pub enum RowError {
    #[error("data inválida: {0}")]
    InvalidDate(String),
    #[error("número inválido em {column}: {value}")]
    InvalidNumber { column: String, value: String },
    #[error("entrada/saída inválida: {0}")]
    InvalidDirection(String),
    #[error("campo obrigatório vazio: {0}")]
    Missing(String),
}
