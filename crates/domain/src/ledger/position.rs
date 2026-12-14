use rust_decimal::Decimal;
use thiserror::Error;

use super::{LedgerEvent, RealizedGain};

/// Posição de um ativo. Guardamos o custo total (e não o preço médio) para não acumular
/// erro de arredondamento: o preço médio é sempre `total_cost / qty`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Position {
    pub qty: Decimal,
    pub total_cost: Decimal,
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum LedgerError {
    #[error("venda de {sold} maior que a posição de {held}")]
    SellExceedsPosition { held: Decimal, sold: Decimal },
    #[error("{0} precisa ser maior que zero")]
    NonPositive(&'static str),
}

impl Position {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn avg_price(&self) -> Decimal {
        if self.qty.is_zero() {
            Decimal::ZERO
        } else {
            self.total_cost / self.qty
        }
    }
}

/// Aplica um evento e devolve a nova posição (e o lucro realizado, se for venda).
/// Não altera a posição recebida: é uma função pura.
pub fn apply(pos: &Position, ev: &LedgerEvent) -> Result<(Position, Option<RealizedGain>), LedgerError> {
    match *ev {
        LedgerEvent::Buy { qty, unit_price, fees } => {
            positive(qty, "quantidade")?;
            positive(unit_price, "preço")?;
            let next = Position {
                qty: pos.qty + qty,
                total_cost: pos.total_cost + qty * unit_price + fees,
            };
            Ok((next, None))
        }
        LedgerEvent::Sell { qty, unit_price, fees } => {
            positive(qty, "quantidade")?;
            positive(unit_price, "preço")?;
            if qty > pos.qty {
                return Err(LedgerError::SellExceedsPosition {
                    held: pos.qty,
                    sold: qty,
                });
            }
            let remaining = pos.qty - qty;
            // Vendeu tudo: zera o custo exatamente (evita resíduo de divisão).
            let cost = if remaining.is_zero() {
                pos.total_cost
            } else {
                qty * pos.avg_price()
            };
            let net_proceeds = qty * unit_price - fees;
            let gain = RealizedGain {
                qty,
                net_proceeds,
                cost,
                result: net_proceeds - cost,
            };
            Ok((
                Position {
                    qty: remaining,
                    total_cost: pos.total_cost - cost,
                },
                Some(gain),
            ))
        }
        LedgerEvent::Split { factor } | LedgerEvent::ReverseSplit { factor } => {
            positive(factor, "fator")?;
            Ok((
                Position {
                    qty: pos.qty * factor,
                    total_cost: pos.total_cost,
                },
                None,
            ))
        }
        LedgerEvent::Bonus { qty, unit_cost } => {
            positive(qty, "quantidade")?;
            Ok((
                Position {
                    qty: pos.qty + qty,
                    total_cost: pos.total_cost + qty * unit_cost,
                },
                None,
            ))
        }
        LedgerEvent::SetPosition { qty, avg_price } => Ok((
            Position {
                qty,
                total_cost: qty * avg_price,
            },
            None,
        )),
    }
}

fn positive(value: Decimal, field: &'static str) -> Result<(), LedgerError> {
    if value > Decimal::ZERO {
        Ok(())
    } else {
        Err(LedgerError::NonPositive(field))
    }
}
