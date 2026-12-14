//! Livro-razão de um ativo: aplica eventos (compra, venda, desdobramento…) sobre a posição.
//!
//! Regra da Receita Federal:
//! - compra recalcula o preço médio ponderado, somando os custos (corretagem, emolumentos);
//! - venda reduz a quantidade, NÃO altera o preço médio e gera lucro realizado;
//! - desdobramento/grupamento mudam quantidade e preço médio, mas não o custo total;
//! - bonificação entra com o custo atribuído pela empresa.
//!
//! O preço médio é por ativo no CPF: `Book` soma os eventos de todas as contas e guarda a quantidade de cada uma.

mod book;
mod event;
mod position;
mod realized;

pub use book::Book;
pub use event::LedgerEvent;
pub use position::{LedgerError, Position, apply};
pub use realized::RealizedGain;
