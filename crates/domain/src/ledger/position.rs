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
    #[error("saída de {requested} maior que a posição de {held}")]
    TransferExceedsPosition { held: Decimal, requested: Decimal },
    #[error("informe o custo de aquisição")]
    MissingAcquisitionCost,
    #[error("{0} precisa ser maior que zero")]
    NonPositive(&'static str),
    #[error("{0} não pode ser negativo")]
    Negative(&'static str),
}

impl Position {
    pub fn empty() -> Self {
        Self::default()
    }

    pub(super) fn from_balance(qty: Decimal, avg_price: Decimal) -> Result<Self, LedgerError> {
        non_negative(qty, "quantidade")?;
        non_negative(avg_price, "preço médio")?;
        Ok(Self {
            qty,
            total_cost: qty * avg_price,
        })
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
            non_negative(fees, "custos")?;
            let next = Position {
                qty: pos.qty + qty,
                total_cost: pos.total_cost + qty * unit_price + fees,
            };
            Ok((next, None))
        }
        LedgerEvent::Sell { qty, unit_price, fees } => {
            positive(qty, "quantidade")?;
            positive(unit_price, "preço")?;
            non_negative(fees, "custos")?;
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
            non_negative(unit_cost, "custo unitário")?;
            positive(qty, "quantidade")?;
            Ok((
                Position {
                    qty: pos.qty + qty,
                    total_cost: pos.total_cost + qty * unit_cost,
                },
                None,
            ))
        }
        LedgerEvent::TransferIn { qty, unit_cost } => {
            positive(qty, "quantidade")?;
            let unit_cost = match unit_cost {
                Some(cost) => {
                    non_negative(cost, "custo de aquisição")?;
                    if cost.is_zero() {
                        return Err(LedgerError::MissingAcquisitionCost);
                    }
                    cost
                }
                None => return Err(LedgerError::MissingAcquisitionCost),
            };
            Ok((
                Position {
                    qty: pos.qty + qty,
                    total_cost: pos.total_cost + qty * unit_cost,
                },
                None,
            ))
        }
        LedgerEvent::InheritedIn { qty, total_cost } => {
            positive(qty, "quantidade")?;
            non_negative(total_cost, "custo herdado")?;
            Ok((
                Position {
                    qty: pos.qty + qty,
                    total_cost: pos.total_cost + total_cost,
                },
                None,
            ))
        }
        LedgerEvent::TransferOut { qty } => {
            positive(qty, "quantidade")?;
            if qty > pos.qty {
                return Err(LedgerError::TransferExceedsPosition {
                    held: pos.qty,
                    requested: qty,
                });
            }
            let remaining = pos.qty - qty;
            let cost = if remaining.is_zero() {
                pos.total_cost
            } else {
                qty * pos.avg_price()
            };
            Ok((
                Position {
                    qty: remaining,
                    total_cost: pos.total_cost - cost,
                },
                None,
            ))
        }
        LedgerEvent::SetPosition { qty, avg_price } => Ok((Position::from_balance(qty, avg_price)?, None)),
    }
}

fn non_negative(value: Decimal, field: &'static str) -> Result<(), LedgerError> {
    if value < Decimal::ZERO {
        return Err(LedgerError::Negative(field));
    }
    Ok(())
}

fn positive(value: Decimal, field: &'static str) -> Result<(), LedgerError> {
    if value > Decimal::ZERO {
        Ok(())
    } else {
        Err(LedgerError::NonPositive(field))
    }
}
