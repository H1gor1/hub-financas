//! `Book`: preço médio no CPF somando contas, com a quantidade de cada conta à parte.

use domain::ledger::{Book, LedgerError, LedgerEvent};
use rust_decimal_macros::dec;

fn buy(qty: rust_decimal::Decimal, price: rust_decimal::Decimal) -> LedgerEvent {
    LedgerEvent::Buy {
        qty,
        unit_price: price,
        fees: dec!(0),
    }
}

#[test]
fn avg_price_spans_accounts() {
    let mut book = Book::default();
    book.apply(1, &buy(dec!(100), dec!(10))).unwrap();
    book.apply(2, &buy(dec!(100), dec!(20))).unwrap();

    assert_eq!(book.position().qty, dec!(200));
    assert_eq!(book.position().avg_price(), dec!(15));
    assert_eq!(book.account_qty(1), dec!(100));
    assert_eq!(book.account_qty(2), dec!(100));
}

#[test]
fn sell_uses_cpf_average_and_reduces_only_that_account() {
    let mut book = Book::default();
    book.apply(1, &buy(dec!(100), dec!(10))).unwrap();
    book.apply(2, &buy(dec!(100), dec!(20))).unwrap();

    let gain = book
        .apply(
            1,
            &LedgerEvent::Sell {
                qty: dec!(50),
                unit_price: dec!(18),
                fees: dec!(0),
            },
        )
        .unwrap()
        .expect("venda gera resultado");

    assert_eq!(gain.cost, dec!(750));
    assert_eq!(gain.result, dec!(150));
    assert_eq!(book.account_qty(1), dec!(50));
    assert_eq!(book.account_qty(2), dec!(100));
    assert_eq!(book.position().avg_price(), dec!(15));
}

#[test]
fn selling_more_than_the_account_holds_is_an_error() {
    let mut book = Book::default();
    book.apply(1, &buy(dec!(10), dec!(10))).unwrap();
    book.apply(2, &buy(dec!(100), dec!(10))).unwrap();

    let err = book
        .apply(
            1,
            &LedgerEvent::Sell {
                qty: dec!(20),
                unit_price: dec!(10),
                fees: dec!(0),
            },
        )
        .unwrap_err();

    assert_eq!(
        err,
        LedgerError::SellExceedsPosition {
            held: dec!(10),
            sold: dec!(20)
        }
    );
    assert_eq!(book.position().qty, dec!(110), "erro não altera a posição");
}

#[test]
fn split_scales_every_account() {
    let mut book = Book::default();
    book.apply(1, &buy(dec!(10), dec!(10))).unwrap();
    book.apply(2, &buy(dec!(30), dec!(10))).unwrap();
    book.apply(1, &LedgerEvent::Split { factor: dec!(2) }).unwrap();

    assert_eq!(book.account_qty(1), dec!(20));
    assert_eq!(book.account_qty(2), dec!(60));
    assert_eq!(book.position().avg_price(), dec!(5));
}

#[test]
fn set_position_replaces_only_that_account() {
    let mut book = Book::default();
    book.apply(1, &buy(dec!(100), dec!(10))).unwrap();
    book.apply(
        2,
        &LedgerEvent::SetPosition {
            qty: dec!(100),
            avg_price: dec!(20),
        },
    )
    .unwrap();

    assert_eq!(book.position().qty, dec!(200));
    assert_eq!(book.position().total_cost, dec!(3000));

    book.apply(
        2,
        &LedgerEvent::SetPosition {
            qty: dec!(50),
            avg_price: dec!(20),
        },
    )
    .unwrap();
    assert_eq!(book.position().qty, dec!(150));
    // Sai o saldo antigo da conta ao PM do CPF (100 × 15) e entra o novo (50 × 20)...
    assert_eq!(book.position().total_cost, dec!(2500));
}

#[test]
fn transfer_in_and_out_adjust_account_and_cost_without_realized_gain() {
    let mut book = Book::default();
    let gain_in = book
        .apply(
            1,
            &LedgerEvent::TransferIn {
                qty: dec!(2),
                unit_cost: Some(dec!(100)),
            },
        )
        .unwrap();
    assert!(gain_in.is_none());
    assert_eq!(book.account_qty(1), dec!(2));
    assert_eq!(book.position().total_cost, dec!(200));

    let gain_out = book.apply(1, &LedgerEvent::TransferOut { qty: dec!(0.5) }).unwrap();
    assert!(gain_out.is_none());
    assert_eq!(book.account_qty(1), dec!(1.5));
    assert_eq!(book.position().total_cost, dec!(150));

    let err = book.apply(1, &LedgerEvent::TransferOut { qty: dec!(2) }).unwrap_err();
    assert_eq!(
        err,
        LedgerError::TransferExceedsPosition {
            held: dec!(1.5),
            requested: dec!(2),
        }
    );
}

#[test]
fn external_transfer_in_requires_acquisition_cost() {
    let mut book = Book::default();
    book.apply(1, &buy(dec!(10), dec!(50))).unwrap();
    let before = book.position().clone();

    for missing in [None, Some(dec!(0))] {
        let err = book
            .apply(
                1,
                &LedgerEvent::TransferIn {
                    qty: dec!(5),
                    unit_cost: missing,
                },
            )
            .unwrap_err();
        assert_eq!(err, LedgerError::MissingAcquisitionCost);
        assert_eq!(book.position(), &before, "erro não deve alterar posição nem PM");
        assert_eq!(book.account_qty(1), dec!(10));
    }

    let neg_err = book
        .apply(
            1,
            &LedgerEvent::TransferIn {
                qty: dec!(5),
                unit_cost: Some(dec!(-1)),
            },
        )
        .unwrap_err();
    assert!(matches!(neg_err, LedgerError::Negative(_)));
    assert_eq!(book.position(), &before);
}

#[test]
fn internal_transfer_moves_account_qty_preserving_cpf_average_price() {
    let mut book = Book::default();
    book.apply(1, &buy(dec!(100), dec!(30))).unwrap();
    book.apply(2, &buy(dec!(100), dec!(50))).unwrap();

    // Posição consolidada: 200 ações, custo 8000, PM 40.
    assert_eq!(book.position().qty, dec!(200));
    assert_eq!(book.position().total_cost, dec!(8000));
    assert_eq!(book.position().avg_price(), dec!(40));

    book.transfer(1, 2, dec!(100)).unwrap();

    assert_eq!(book.account_qty(1), dec!(0));
    assert_eq!(book.account_qty(2), dec!(200));
    assert_eq!(book.position().qty, dec!(200));
    assert_eq!(book.position().total_cost, dec!(8000));
    assert_eq!(book.position().avg_price(), dec!(40));

    let err = book.transfer(1, 2, dec!(1)).unwrap_err();
    assert_eq!(
        err,
        LedgerError::TransferExceedsPosition {
            held: dec!(0),
            requested: dec!(1),
        }
    );
    assert_eq!(book.account_qty(2), dec!(200));
    assert_eq!(book.position().total_cost, dec!(8000));
}

#[test]
fn inherited_in_adds_quantity_with_the_cost_that_left_even_zero() {
    let mut book = Book::default();
    book.apply(
        1,
        &LedgerEvent::InheritedIn {
            qty: dec!(0.15),
            total_cost: dec!(0.52),
        },
    )
    .unwrap();
    book.apply(
        1,
        &LedgerEvent::InheritedIn {
            qty: dec!(0.6),
            total_cost: dec!(0),
        },
    )
    .unwrap();

    assert_eq!(book.account_qty(1), dec!(0.75));
    assert_eq!(book.position().total_cost, dec!(0.52));
}
