//! Decide o que fazer com uma linha comparando com o lançamento que já existe (mesmo `key_hash`).
//! Função pura: fácil de testar e de ler.

use laravel::numeric::Decimal;

use super::candidate::Candidate;
use crate::models::{RowAction, Transaction};

/// Decisão para uma linha, com os detalhes que a prévia mostra.
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    New,
    Changed {
        fields: Vec<&'static str>,
    },
    Duplicate {
        note: Option<String>,
    },
    Unrecognized(String),
    Error(String),
    /// Mudou um campo que o usuário editou à mão: esse campo fica como está.
    ManualConflict {
        fields: Vec<&'static str>,
        locked: Vec<&'static str>,
    },
}

impl Decision {
    pub fn action(&self) -> RowAction {
        match self {
            Decision::New => RowAction::New,
            Decision::Changed { .. } => RowAction::Changed,
            Decision::Duplicate { .. } => RowAction::Duplicate,
            Decision::Unrecognized(_) => RowAction::Unrecognized,
            Decision::Error(_) => RowAction::Error,
            Decision::ManualConflict { .. } => RowAction::ManualConflict,
        }
    }

    pub fn message(&self) -> Option<String> {
        match self {
            Decision::New => None,
            Decision::Changed { fields } => Some(format!("Alterado: {}", fields.join(", "))),
            Decision::Duplicate { note } => note.clone(),
            Decision::Unrecognized(why) | Decision::Error(why) => Some(why.clone()),
            Decision::ManualConflict { fields, locked } => Some(format!(
                "Alterado: {}. Mantido o valor editado à mão em: {}",
                fields.join(", "),
                locked.join(", ")
            )),
        }
    }
}

pub fn classify(candidate: &Candidate, content_hash: &str, existing: Option<&Transaction>) -> Decision {
    if let Some(note) = &candidate.informational {
        return Decision::Duplicate {
            note: Some(note.clone()),
        };
    }
    let Some(existing) = existing else {
        return match candidate.needs_review() {
            Some(why) => Decision::Unrecognized(why),
            None => Decision::New,
        };
    };

    if existing.deleted_at.is_some() {
        return Decision::Duplicate {
            note: Some("Lançamento excluído à mão; não será recriado.".into()),
        };
    }
    if existing.import_content_hash.as_deref() == Some(content_hash) {
        return Decision::Duplicate { note: None };
    }

    let fields = changed_fields(candidate, existing);
    if fields.is_empty() {
        return Decision::Duplicate { note: None };
    }

    let locked: Vec<&'static str> = fields
        .iter()
        .copied()
        .filter(|field| existing.locked_fields.0.iter().any(|l| l == field))
        .collect();
    if locked.is_empty() {
        Decision::Changed { fields }
    } else {
        Decision::ManualConflict { fields, locked }
    }
}

/// Campos de valor que a planilha traz e que diferem do lançamento gravado.
pub fn changed_fields(candidate: &Candidate, existing: &Transaction) -> Vec<&'static str> {
    [
        ("quantity", &candidate.quantity, &existing.quantity),
        ("unit_price", &candidate.unit_price, &existing.unit_price),
        ("gross_amount", &candidate.gross_amount, &existing.gross_amount),
    ]
    .into_iter()
    .filter(|(_, new, old)| !same(new.as_deref(), old.as_ref()))
    .map(|(field, _, _)| field)
    .collect()
}

/// Compara pelo valor ("10.5" = 10.50000000).
fn same(new: Option<&str>, old: Option<&Decimal>) -> bool {
    let as_number = |text: &str| text.parse::<rust_decimal::Decimal>().ok();
    match (new, old) {
        (None, None) => true,
        (Some(new), Some(old)) => as_number(new) == as_number(&old.to_string()),
        _ => false,
    }
}
