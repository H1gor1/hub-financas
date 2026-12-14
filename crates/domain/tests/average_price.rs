//! Preço médio pela regra da Receita Federal, com valores conhecidos calculados à mão.

use domain::ledger::{LedgerError, LedgerEvent, Position, apply};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

/// Posição depois de: compra 100 @ 10,00 (+5,00) e compra 50 @ 13,00 (+2,50).
fn after_two_buys() -> Position {
    let p = Position::empty();
    let (p, _) = apply(
        &p,
        &LedgerEvent::Buy {
            qty: dec!(100),
            unit_price: dec!(10),
            fees: dec!(5),
        },
    )
    .unwrap();
    let (p, _) = apply(
        &p,
        &LedgerEvent::Buy {
            qty: dec!(50),
            unit_price: dec!(13),
            fees: dec!(2.5),
        },
    )
    .unwrap();
    p
}

/// Depois de vender 60 @ 15,00 (−3,00): 90 ações a PM 11,05.
fn after_sell() -> Position {
    let sell = LedgerEvent::Sell {
        qty: dec!(60),
        unit_price: dec!(15),
        fees: dec!(3),
    };
    apply(&after_two_buys(), &sell).unwrap().0
}

#[test]
fn buy_includes_fees_in_weighted_average() {
    let p = Position::empty();
    let (p, gain) = apply(
        &p,
        &LedgerEvent::Buy {
            qty: dec!(100),
            unit_price: dec!(10),
            fees: dec!(5),
        },
    )
    .unwrap();
    assert_eq!(p.avg_price(), dec!(10.05));
    assert!(gain.is_none());

    let p = after_two_buys();
    assert_eq!(p.qty, dec!(150));
    assert_eq!(p.total_cost, dec!(1657.5));
    assert_eq!(p.avg_price(), dec!(11.05));
}

#[test]
fn sell_keeps_average_and_realizes_gain() {
    let sell = LedgerEvent::Sell {
        qty: dec!(60),
        unit_price: dec!(15),
        fees: dec!(3),
    };
    let (p, gain) = apply(&after_two_buys(), &sell).unwrap();
    let gain = gain.expect("venda gera lucro realizado");
    assert_eq!(gain.qty, dec!(60));
    assert_eq!(gain.net_proceeds, dec!(897));
    assert_eq!(gain.cost, dec!(663));
    assert_eq!(gain.result, dec!(234));
    assert_eq!(p.qty, dec!(90));
    assert_eq!(p.avg_price(), dec!(11.05));
}

#[test]
fn split_scales_qty_and_price_keeping_total_cost() {
    let (p, _) = apply(&after_sell(), &LedgerEvent::Split { factor: dec!(2) }).unwrap();
    assert_eq!(p.qty, dec!(180));
    assert_eq!(p.avg_price(), dec!(5.525));
    assert_eq!(p.total_cost, dec!(994.5));
}

#[test]
fn reverse_split() {
    let (p, _) = apply(&after_sell(), &LedgerEvent::Split { factor: dec!(2) }).unwrap();
    let (p, _) = apply(&p, &LedgerEvent::ReverseSplit { factor: dec!(0.1) }).unwrap();
    assert_eq!(p.qty, dec!(18));
    assert_eq!(p.avg_price(), dec!(55.25));
}

#[test]
fn bonus_adds_qty_at_attributed_cost() {
    let (p, _) = apply(&after_sell(), &LedgerEvent::Split { factor: dec!(2) }).unwrap();
    let (p, _) = apply(
        &p,
        &LedgerEvent::Bonus {
            qty: dec!(18),
            unit_cost: dec!(4),
        },
    )
    .unwrap();
    assert_eq!(p.qty, dec!(198));
    assert_eq!(p.total_cost, dec!(1066.5));
    assert_eq!(p.avg_price(), dec!(1066.5) / dec!(198));
}

#[test]
fn sell_more_than_held_is_error() {
    let sell = LedgerEvent::Sell {
        qty: dec!(200),
        unit_price: dec!(15),
        fees: Decimal::ZERO,
    };
    let err = apply(&after_sell(), &sell).unwrap_err();
    assert_eq!(
        err,
        LedgerError::SellExceedsPosition {
            held: dec!(90),
            sold: dec!(200)
        }
    );
}

#[test]
fn set_position_overrides() {
    let (p, gain) = apply(
        &after_sell(),
        &LedgerEvent::SetPosition {
            qty: dec!(10),
            avg_price: dec!(20),
        },
    )
    .unwrap();
    assert_eq!(p.qty, dec!(10));
    assert_eq!(p.total_cost, dec!(200));
    assert!(gain.is_none());
}

#[test]
fn selling_everything_zeroes_position() {
    let sell = LedgerEvent::Sell {
        qty: dec!(90),
        unit_price: dec!(12),
        fees: Decimal::ZERO,
    };
    let (p, _) = apply(&after_sell(), &sell).unwrap();
    assert_eq!(p.qty, Decimal::ZERO);
    assert_eq!(p.total_cost, Decimal::ZERO);
    assert_eq!(p.avg_price(), Decimal::ZERO);
}

#[test]
fn non_positive_buy_is_error() {
    let buy = LedgerEvent::Buy {
        qty: dec!(0),
        unit_price: dec!(10),
        fees: Decimal::ZERO,
    };
    assert!(matches!(
        apply(&Position::empty(), &buy),
        Err(LedgerError::NonPositive(_))
    ));
}

#[test]
fn negative_balances_costs_and_fees_leave_the_book_unchanged() {
    let mut book = domain::ledger::Book::default();
    book.apply(
        1,
        &LedgerEvent::SetPosition {
            qty: dec!(5),
            avg_price: dec!(10),
        },
    )
    .unwrap();
    let before = book.position().clone();
    for event in [
        LedgerEvent::SetPosition {
            qty: dec!(-1),
            avg_price: dec!(10),
        },
        LedgerEvent::SetPosition {
            qty: dec!(1),
            avg_price: dec!(-10),
        },
        LedgerEvent::Buy {
            qty: dec!(1),
            unit_price: dec!(10),
            fees: dec!(-1),
        },
        LedgerEvent::Sell {
            qty: dec!(1),
            unit_price: dec!(10),
            fees: dec!(-1),
        },
        LedgerEvent::Bonus {
            qty: dec!(1),
            unit_cost: dec!(-1),
        },
    ] {
        assert!(matches!(apply(&before, &event), Err(LedgerError::Negative(_))));
        assert!(matches!(book.apply(1, &event), Err(LedgerError::Negative(_))));
        assert_eq!(book.position(), &before);
        assert_eq!(book.account_qty(1), dec!(5));
    }
    book.apply(
        1,
        &LedgerEvent::SetPosition {
            qty: dec!(0),
            avg_price: dec!(0),
        },
    )
    .unwrap();
    assert_eq!(book.position(), &Position::empty());
}
