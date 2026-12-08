//! Conversions from `f64` market data to `Decimal`, and tick rounding.

use rust_decimal::prelude::FromPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};

use crate::{Error, MAX_AMOUNT};

/// How to round a price to the tick grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickRounding {
    /// Nearest tick, midpoints away from zero.
    Nearest,
    /// Next tick up (towards +inf).
    Up,
    /// Next tick down (towards -inf).
    Down,
}

/// Converts an `f64` price (chart/Pine/market-data side) into a `Decimal`.
///
/// This is the only place where floats enter the ledger. The value is taken
/// as its shortest decimal representation and, if `tick_size` is given,
/// rounded to the nearest tick.
pub fn price_from_f64(value: f64, tick_size: Option<Decimal>) -> Result<Decimal, Error> {
    if !value.is_finite() {
        return Err(Error::InvalidPrice(value.to_string()));
    }
    let d = Decimal::from_f64(value).ok_or_else(|| Error::InvalidPrice(value.to_string()))?;
    Ok(match tick_size {
        Some(t) => round_to_tick(d, t, TickRounding::Nearest),
        None => d,
    })
}

/// Rounds `price` to a multiple of `tick`. A non-positive tick leaves the price unchanged.
pub fn round_to_tick(price: Decimal, tick: Decimal, mode: TickRounding) -> Decimal {
    if tick <= Decimal::ZERO {
        return price;
    }
    let Some(steps) = price.checked_div(tick) else {
        return price;
    };
    let steps = match mode {
        TickRounding::Nearest => {
            steps.round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
        }
        TickRounding::Up => steps.ceil(),
        TickRounding::Down => steps.floor(),
    };
    steps.checked_mul(tick).unwrap_or(price)
}

/// Converts a non-negative `f64` volume into a `Decimal`, capped at
/// [`MAX_AMOUNT`]; NaN and negative values become zero.
pub(crate) fn volume_from_f64(value: f64) -> Decimal {
    if value.is_nan() || value <= 0.0 {
        return Decimal::ZERO;
    }
    Decimal::from_f64(value).map_or(MAX_AMOUNT, |v| v.min(MAX_AMOUNT))
}

/// Rounds to `dp` decimal places in the given direction (used when no tick size is known).
pub(crate) fn round_dp(price: Decimal, dp: u32, mode: TickRounding) -> Decimal {
    let strategy = match mode {
        TickRounding::Nearest => RoundingStrategy::MidpointAwayFromZero,
        TickRounding::Up => RoundingStrategy::ToPositiveInfinity,
        TickRounding::Down => RoundingStrategy::ToNegativeInfinity,
    };
    price.round_dp_with_strategy(dp, strategy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn f64_conversion_uses_shortest_representation() {
        assert_eq!(price_from_f64(100.12, None).unwrap(), dec!(100.12));
        assert_eq!(price_from_f64(0.1, None).unwrap(), dec!(0.1));
        assert_eq!(
            price_from_f64(0.1 + 0.2, Some(dec!(0.01))).unwrap(),
            dec!(0.30)
        );
        assert_eq!(
            price_from_f64(100.126, Some(dec!(0.01))).unwrap(),
            dec!(100.13)
        );
        assert_eq!(
            price_from_f64(100.125, Some(dec!(0.25))).unwrap(),
            dec!(100.25)
        );
        assert!(price_from_f64(f64::NAN, None).is_err());
        assert!(price_from_f64(f64::INFINITY, None).is_err());
    }

    #[test]
    fn tick_rounding_modes() {
        let t = dec!(0.05);
        assert_eq!(
            round_to_tick(dec!(10.024), t, TickRounding::Nearest),
            dec!(10.00)
        );
        assert_eq!(
            round_to_tick(dec!(10.025), t, TickRounding::Nearest),
            dec!(10.05)
        );
        assert_eq!(round_to_tick(dec!(10.01), t, TickRounding::Up), dec!(10.05));
        assert_eq!(
            round_to_tick(dec!(10.04), t, TickRounding::Down),
            dec!(10.00)
        );
        assert_eq!(
            round_to_tick(dec!(10.04), dec!(0), TickRounding::Down),
            dec!(10.04)
        );
    }
}
