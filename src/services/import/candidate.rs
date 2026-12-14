//! Tradução de uma linha da Movimentação B3 para um lançamento candidato.

use importers::b3::{Direction, MovementKind, MovementRow};
use serde::{Deserialize, Serialize};

use crate::models::TransactionKind;

/// O que a linha da planilha diz, já no vocabulário do livro-razão. Fica em `import_rows.parsed`.
/// Decimais como texto (ex.: "10.5") para não perder dígitos no JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// `None` = tipo que o sistema não sabe tratar sozinho (vai para a revisão).
    pub kind: Option<TransactionKind>,
    pub ticker: Option<String>,
    pub product: String,
    pub raw_kind: String,
    pub trade_date: String,
    pub quantity: Option<String>,
    pub unit_price: Option<String>,
    pub gross_amount: Option<String>,
}

impl Candidate {
    pub fn from_movement(row: &MovementRow) -> Candidate {
        Candidate {
            kind: kind_of(row),
            ticker: row.ticker.clone(),
            product: row.product.clone(),
            raw_kind: row.raw_kind.clone(),
            trade_date: row.date.format("%Y-%m-%d").to_string(),
            quantity: row.qty.map(|v| v.normalize().to_string()),
            unit_price: row.unit_price.map(|v| v.normalize().to_string()),
            gross_amount: row.amount.map(|v| v.normalize().to_string()),
        }
    }

    /// Por que a linha precisa de revisão manual (`None` = pode ser lançada direto).
    pub fn needs_review(&self) -> Option<String> {
        if self.kind.is_none() {
            return Some(format!(
                "Tipo \"{}\" não reconhecido: escolha o tipo ou ignore.",
                self.raw_kind
            ));
        }
        if self.ticker.is_none() {
            return Some(format!(
                "\"{}\" não tem código de negociação: escolha o ativo.",
                self.product
            ));
        }
        None
    }
}

fn kind_of(row: &MovementRow) -> Option<TransactionKind> {
    match (&row.kind, row.direction) {
        (MovementKind::Settlement, Direction::In) => Some(TransactionKind::Buy),
        (MovementKind::Settlement, Direction::Out) => Some(TransactionKind::Sell),
        (MovementKind::Dividend, _) => Some(TransactionKind::Dividend),
        (MovementKind::Jcp, _) => Some(TransactionKind::Jcp),
        (MovementKind::FiiIncome, _) => Some(TransactionKind::FiiIncome),
        // A B3 informa quantas ações novas entraram, não o fator: o recálculo trata como
        // ações a custo zero, que dá o mesmo custo total e quantidade de um desdobramento...
        (MovementKind::Split, _) => Some(TransactionKind::Split),
        // Custo atribuído vem do fato relevante; fica zero até o usuário editar...
        (MovementKind::Bonus, _) => Some(TransactionKind::Bonus),
        // Grupamento precisa do fator, que a planilha não traz...
        (MovementKind::ReverseSplit, _) | (MovementKind::Unknown(_), _) => None,
    }
}
