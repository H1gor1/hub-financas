use std::collections::BTreeMap;

use rust_decimal::Decimal;

use super::{LedgerError, LedgerEvent, Position, RealizedGain, apply};

/// Livro de um ativo no CPF: a posição consolidada (de onde sai o preço médio, regra da Receita)
/// e a quantidade de cada conta (para mostrar onde o ativo está e validar vendas).
#[derive(Debug, Clone, Default)]
pub struct Book {
    position: Position,
    by_account: BTreeMap<i64, Decimal>,
}

impl Book {
    pub fn position(&self) -> &Position {
        &self.position
    }

    pub fn account_qty(&self, account: i64) -> Decimal {
        self.by_account.get(&account).copied().unwrap_or_default()
    }

    /// Quantidade por conta, só das contas que ainda têm o ativo.
    pub fn accounts(&self) -> impl Iterator<Item = (i64, Decimal)> + '_ {
        self.by_account
            .iter()
            .filter(|(_, qty)| !qty.is_zero())
            .map(|(account, qty)| (*account, *qty))
    }

    /// Aplica um evento ocorrido em `account`. Em caso de erro, nada muda.
    pub fn apply(&mut self, account: i64, event: &LedgerEvent) -> Result<Option<RealizedGain>, LedgerError> {
        let held = self.account_qty(account);

        match *event {
            LedgerEvent::Sell { qty, .. } if qty > held => Err(LedgerError::SellExceedsPosition { held, sold: qty }),
            LedgerEvent::TransferOut { qty } if qty > held => {
                Err(LedgerError::TransferExceedsPosition { held, requested: qty })
            }
            LedgerEvent::SetPosition { qty, avg_price } => {
                // Ajuste vale para a conta: tira o que ela tinha (ao PM atual) e põe o novo saldo...
                let replacement = Position::from_balance(qty, avg_price)?;
                let removed_cost = held * self.position.avg_price();
                let next_qty = self.position.qty - held + qty;
                let next_cost = if next_qty.is_zero() {
                    Decimal::ZERO
                } else {
                    self.position.total_cost - removed_cost + replacement.total_cost
                };
                self.position = Position {
                    qty: next_qty,
                    total_cost: next_cost,
                };
                self.by_account.insert(account, qty);
                Ok(None)
            }
            _ => {
                let (position, gain) = apply(&self.position, event)?;
                self.position = position;
                self.move_account_qty(account, event);
                Ok(gain)
            }
        }
    }

    /// Transferência interna entre contas do mesmo CPF: move apenas a quantidade em `by_account`,
    /// preservando quantidade consolidada, custo total e preço médio. Em caso de erro, nada muda.
    pub fn transfer(&mut self, from_account: i64, to_account: i64, qty: Decimal) -> Result<(), LedgerError> {
        if qty <= Decimal::ZERO {
            return Err(LedgerError::NonPositive("quantidade"));
        }
        let held = self.account_qty(from_account);
        if qty > held {
            return Err(LedgerError::TransferExceedsPosition { held, requested: qty });
        }
        *self.by_account.entry(from_account).or_default() -= qty;
        *self.by_account.entry(to_account).or_default() += qty;
        Ok(())
    }

    fn move_account_qty(&mut self, account: i64, event: &LedgerEvent) {
        match *event {
            LedgerEvent::Buy { qty, .. }
            | LedgerEvent::Bonus { qty, .. }
            | LedgerEvent::TransferIn { qty, .. }
            | LedgerEvent::InheritedIn { qty, .. } => {
                *self.by_account.entry(account).or_default() += qty;
            }
            LedgerEvent::Sell { qty, .. } | LedgerEvent::TransferOut { qty } => {
                *self.by_account.entry(account).or_default() -= qty;
            }
            LedgerEvent::Split { factor } | LedgerEvent::ReverseSplit { factor } => {
                for qty in self.by_account.values_mut() {
                    *qty *= factor;
                }
            }
            LedgerEvent::SetPosition { .. } => {}
        }
    }
}
