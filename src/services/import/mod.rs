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

use laravel::db;

use self::classify::Decision;
use crate::models::{ImportRow, ReviewStatus, Transaction};

// Confirmação e revisão disputam chaves para as quais ainda não há lançamento a bloquear.
async fn lock_imports(tx: &mut db::Transaction<'_>) -> laravel::Result<()> {
    db::query!(tx, "SELECT pg_advisory_xact_lock(hashtext('patrimonio.import'))")
        .statement()
        .await?;
    Ok(())
}

/// Inclui lançamentos excluídos para não recriar o que o usuário apagou à mão.
async fn find_by_key(key_hash: &str) -> laravel::Result<Option<Transaction>> {
    Transaction::query()
        .filter(Transaction::import_key_hash.eq(key_hash))
        .order_by(Transaction::deleted_at.desc())
        .first()
        .await
}

async fn check_pending_review(key_hash: &str, decision: Decision) -> laravel::Result<Decision> {
    if !matches!(decision, Decision::Unrecognized(_) | Decision::Error(_)) {
        return Ok(decision);
    }

    let pending = ImportRow::query()
        .filter(ImportRow::key_hash.eq(key_hash) & ImportRow::review_status.eq(ReviewStatus::Pending))
        .exists()
        .await?;
    if pending {
        return Ok(Decision::Duplicate {
            note: Some("Linha já pendente de revisão.".into()),
        });
    }
    Ok(decision)
}
