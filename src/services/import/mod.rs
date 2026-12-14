//! Importação da B3 em três passos: prévia (nada muda nos lançamentos) → confirmação → revisão.
//!
//! - `candidate`: linha da planilha → lançamento candidato (ou motivo para ir à revisão);
//! - `classify`: candidato × lançamento existente → novo, alterado, duplicado, conflito manual...;
//! - `preview`: lê o arquivo e grava `import_batches`/`import_rows`;
//! - `confirm`: aplica a prévia numa transação e despacha o recálculo;
//! - `review`: resolve à mão as linhas que o sistema não reconheceu.

pub mod candidate;
pub mod classify;
pub mod confirm;
pub mod preview;
pub mod review;

mod assets;
pub mod divergence;
