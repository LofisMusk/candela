//! Net positions and fill math.

use candela_model::{Symbol, TimestampMs};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::order::Side;

/// A net position in one symbol (one per symbol: fills net against each other).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    /// Symbol.
    pub symbol: Symbol,
    /// Signed quantity: positive = long, negative = short. Never zero (flat
    /// positions are removed).
    pub quantity: Decimal,
    /// Average entry price of the open quantity.
    pub average_price: Decimal,
    /// Time the position was opened (or flipped).
    pub opened_at: TimestampMs,
}

impl Position {
    /// Unrealized P&L at `mark`.
    pub fn unrealized_pnl(&self, mark: Decimal, multiplier: Decimal) -> Decimal {
        self.quantity * (mark - self.average_price) * multiplier
    }

    /// Absolute notional value at `mark`.
    pub fn notional(&self, mark: Decimal, multiplier: Decimal) -> Decimal {
        self.quantity.abs() * mark * multiplier
    }
}

/// Result of applying a fill to a net position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FillEffect {
    /// Signed quantity after the fill.
    pub quantity: Decimal,
    /// Average price after the fill (zero when flat).
    pub average_price: Decimal,
    /// P&L realized by the closed part.
    pub realized_pnl: Decimal,
}

/// Nets a fill of `fill_qty` (`> 0`) at `price` into a position of signed
/// `qty` at `avg`.
///
/// * Increasing: the average is the quantity-weighted mean.
/// * Reducing: the closed part realizes `closed * (price - avg) * sign * multiplier`;
///   the average of the rest is unchanged.
/// * Flipping: the whole old position is closed and the remainder opens at `price`.
pub(crate) fn fill_effect(
    qty: Decimal,
    avg: Decimal,
    side: Side,
    fill_qty: Decimal,
    price: Decimal,
    multiplier: Decimal,
) -> FillEffect {
    let delta = side.sign() * fill_qty;
    let new_qty = qty + delta;
    if qty.is_zero() || qty.is_sign_positive() == delta.is_sign_positive() {
        let total = new_qty.abs();
        let average_price = if total.is_zero() {
            Decimal::ZERO
        } else {
            (qty.abs() * avg + fill_qty * price)
                .checked_div(total)
                .unwrap_or(price)
        };
        return FillEffect {
            quantity: new_qty,
            average_price,
            realized_pnl: Decimal::ZERO,
        };
    }
    let closed = fill_qty.min(qty.abs());
    let direction = if qty.is_sign_positive() {
        Decimal::ONE
    } else {
        Decimal::NEGATIVE_ONE
    };
    let realized_pnl = closed * (price - avg) * direction * multiplier;
    let average_price = if new_qty.is_zero() {
        Decimal::ZERO
    } else if new_qty.is_sign_positive() == qty.is_sign_positive() {
        avg
    } else {
        price
    };
    FillEffect {
        quantity: new_qty,
        average_price,
        realized_pnl,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn netting_math() {
        let one = dec!(1);
        // open long
        let e = fill_effect(dec!(0), dec!(0), Side::Buy, dec!(10), dec!(100), one);
        assert_eq!(
            (e.quantity, e.average_price, e.realized_pnl),
            (dec!(10), dec!(100), dec!(0))
        );
        // add: (10*100 + 30*104) / 40 = 103
        let e = fill_effect(dec!(10), dec!(100), Side::Buy, dec!(30), dec!(104), one);
        assert_eq!((e.quantity, e.average_price), (dec!(40), dec!(103)));
        // partial close of a long
        let e = fill_effect(dec!(40), dec!(103), Side::Sell, dec!(15), dec!(110), one);
        assert_eq!(
            (e.quantity, e.average_price, e.realized_pnl),
            (dec!(25), dec!(103), dec!(105))
        );
        // flip long 10 @ 100 to short 5 @ 90
        let e = fill_effect(dec!(10), dec!(100), Side::Sell, dec!(15), dec!(90), one);
        assert_eq!(
            (e.quantity, e.average_price, e.realized_pnl),
            (dec!(-5), dec!(90), dec!(-100))
        );
        // cover short at a profit, with a multiplier of 50
        let e = fill_effect(
            dec!(-2),
            dec!(4000),
            Side::Buy,
            dec!(2),
            dec!(3990.25),
            dec!(50),
        );
        assert_eq!(
            (e.quantity, e.average_price, e.realized_pnl),
            (dec!(0), dec!(0), dec!(975.00))
        );
    }
}
