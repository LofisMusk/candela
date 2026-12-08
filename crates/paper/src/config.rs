//! Account configuration: commission, leverage, margin and fill settings.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{Error, MAX_AMOUNT};

/// Commission charged per order. All parts are added up, then clamped to
/// `[minimum, maximum]` **per order** (not per fill).
///
/// With partial fills the engine charges, on each fill, the difference between
/// the order's total commission after and before that fill. So `per_order` and
/// `minimum` are charged with the first fill, and an order that never fills
/// costs nothing.
///
/// Commission is kept exact (no rounding to cents), in the account currency.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommissionModel {
    /// Fixed amount per order.
    #[serde(default)]
    pub per_order: Decimal,
    /// Amount per unit (share, coin or contract) filled.
    #[serde(default)]
    pub per_unit: Decimal,
    /// Percent of filled notional (`quantity * price * multiplier`); `0.1` means 0.1 %.
    #[serde(default)]
    pub percent: Decimal,
    /// Minimum commission per order that has at least one fill.
    #[serde(default)]
    pub minimum: Decimal,
    /// Optional cap per order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum: Option<Decimal>,
}

impl CommissionModel {
    /// No commission.
    pub fn free() -> Self {
        Self::default()
    }

    /// Fixed amount per order.
    pub fn per_order(amount: Decimal) -> Self {
        Self {
            per_order: amount,
            ..Self::default()
        }
    }

    /// Amount per unit filled.
    pub fn per_unit(amount: Decimal) -> Self {
        Self {
            per_unit: amount,
            ..Self::default()
        }
    }

    /// Percent of notional (`0.1` = 0.1 %).
    pub fn percent(percent: Decimal) -> Self {
        Self {
            percent,
            ..Self::default()
        }
    }

    /// Sets the per-order minimum.
    pub fn with_minimum(mut self, minimum: Decimal) -> Self {
        self.minimum = minimum;
        self
    }

    /// Sets the per-order maximum.
    pub fn with_maximum(mut self, maximum: Decimal) -> Self {
        self.maximum = Some(maximum);
        self
    }

    /// Total commission of an order that has filled `quantity` units for a
    /// total notional of `notional`. Zero when nothing has filled.
    pub fn order_total(&self, quantity: Decimal, notional: Decimal) -> Decimal {
        if quantity <= Decimal::ZERO {
            return Decimal::ZERO;
        }
        let raw = self.per_order
            + self.per_unit * quantity
            + self.percent / Decimal::ONE_HUNDRED * notional;
        let c = raw.max(self.minimum);
        match self.maximum {
            Some(max) => c.min(max),
            None => c,
        }
    }

    fn validate(&self) -> Result<(), Error> {
        let parts = [self.per_order, self.per_unit, self.percent, self.minimum];
        if parts
            .iter()
            .any(|v| v.is_sign_negative() || *v > MAX_AMOUNT)
        {
            return Err(Error::InvalidConfig(
                "commission values must be between 0 and 1e15".into(),
            ));
        }
        if let Some(max) = self.maximum
            && (max < self.minimum || max > MAX_AMOUNT)
        {
            return Err(Error::InvalidConfig(
                "commission maximum must be >= minimum".into(),
            ));
        }
        Ok(())
    }
}

/// Price slippage applied against the trader on market and stop fills
/// (never on limit fills).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Slippage {
    /// No slippage.
    #[default]
    None,
    /// A number of ticks of the symbol's tick size (ignored for symbols without a tick size).
    Ticks {
        /// Ticks of slippage.
        ticks: u32,
    },
    /// Percent of the price (`0.05` = 0.05 %), rounded to the tick size against the trader.
    Percent {
        /// Percent of the price.
        percent: Decimal,
    },
}

/// Settings of one paper account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountConfig {
    /// Account currency code, e.g. `USD`. All instruments are treated as
    /// quoted in this currency (no FX conversion).
    pub currency: String,
    /// Balance at opening and after a reset.
    pub starting_balance: Decimal,
    /// Commission model.
    #[serde(default)]
    pub commission: CommissionModel,
    /// Leverage, `>= 1`. Initial margin of a position = notional / leverage.
    #[serde(default = "one")]
    pub leverage: Decimal,
    /// Maintenance margin as a fraction of the used (initial) margin, in
    /// `[0, 1)`. The account is liquidated when equity `<=` margin used x this
    /// fraction (a "stop-out level"; `0.5` = liquidate at a 50 % margin level).
    #[serde(default = "half")]
    pub maintenance_margin: Decimal,
    /// Whether short positions may be opened.
    #[serde(default = "yes")]
    pub allow_short: bool,
    /// Slippage on market and stop fills.
    #[serde(default)]
    pub slippage: Slippage,
    /// Optional partial-fill model: one order fills at most this fraction
    /// (`(0, 1]`) of the volume of each bar or tick. `None` fills completely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_limit: Option<Decimal>,
}

fn one() -> Decimal {
    Decimal::ONE
}

fn half() -> Decimal {
    Decimal::new(5, 1)
}

fn yes() -> bool {
    true
}

impl AccountConfig {
    /// A cash-like account: no commission, leverage 1, maintenance 50 %, shorts allowed.
    pub fn new(currency: impl Into<String>, starting_balance: Decimal) -> Self {
        Self {
            currency: currency.into(),
            starting_balance,
            commission: CommissionModel::default(),
            leverage: one(),
            maintenance_margin: half(),
            allow_short: true,
            slippage: Slippage::None,
            volume_limit: None,
        }
    }

    /// Checks value ranges.
    pub fn validate(&self) -> Result<(), Error> {
        if self.currency.trim().is_empty() {
            return Err(Error::InvalidConfig("currency is empty".into()));
        }
        if self.starting_balance.is_sign_negative() || self.starting_balance > MAX_AMOUNT {
            return Err(Error::InvalidConfig(
                "starting balance must be between 0 and 1e15".into(),
            ));
        }
        if self.leverage < Decimal::ONE || self.leverage > Decimal::from(1000) {
            return Err(Error::InvalidConfig(
                "leverage must be between 1 and 1000".into(),
            ));
        }
        if self.maintenance_margin.is_sign_negative() || self.maintenance_margin >= Decimal::ONE {
            return Err(Error::InvalidConfig(
                "maintenance margin must be in [0, 1)".into(),
            ));
        }
        if let Slippage::Percent { percent } = self.slippage
            && (percent.is_sign_negative() || percent >= Decimal::ONE_HUNDRED)
        {
            return Err(Error::InvalidConfig(
                "slippage percent must be in [0, 100)".into(),
            ));
        }
        if let Some(v) = self.volume_limit
            && (v <= Decimal::ZERO || v > Decimal::ONE)
        {
            return Err(Error::InvalidConfig(
                "volume limit must be in (0, 1]".into(),
            ));
        }
        self.commission.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn commission_parts_add_up_and_clamp() {
        let c = CommissionModel::per_order(dec!(1));
        assert_eq!(c.order_total(dec!(10), dec!(1000)), dec!(1));
        assert_eq!(c.order_total(dec!(0), dec!(0)), dec!(0));

        let c = CommissionModel::per_unit(dec!(0.005))
            .with_minimum(dec!(1))
            .with_maximum(dec!(5));
        assert_eq!(c.order_total(dec!(100), dec!(10000)), dec!(1)); // 0.50 -> min 1
        assert_eq!(c.order_total(dec!(300), dec!(30000)), dec!(1.500));
        assert_eq!(c.order_total(dec!(2000), dec!(200000)), dec!(5)); // 10 -> max 5

        let c = CommissionModel::percent(dec!(0.1));
        assert_eq!(c.order_total(dec!(3), dec!(12345.67)), dec!(12.34567));

        let c = CommissionModel {
            per_order: dec!(0.5),
            per_unit: dec!(0.01),
            percent: dec!(0.02),
            minimum: dec!(0),
            maximum: None,
        };
        // 0.5 + 0.01*200 + 0.0002*20000 = 0.5 + 2 + 4
        assert_eq!(c.order_total(dec!(200), dec!(20000)), dec!(6.5));
    }

    #[test]
    fn config_validation() {
        let ok = AccountConfig::new("USD", dec!(10000));
        assert!(ok.validate().is_ok());
        let mut c = ok.clone();
        c.leverage = dec!(0.5);
        assert!(c.validate().is_err());
        let mut c = ok.clone();
        c.maintenance_margin = dec!(1);
        assert!(c.validate().is_err());
        let mut c = ok.clone();
        c.commission = CommissionModel::per_order(dec!(-1));
        assert!(c.validate().is_err());
        let mut c = ok.clone();
        c.commission = CommissionModel::per_order(dec!(1))
            .with_minimum(dec!(2))
            .with_maximum(dec!(1));
        assert!(c.validate().is_err());
        let mut c = ok;
        c.volume_limit = Some(dec!(0));
        assert!(c.validate().is_err());
    }

    #[test]
    fn config_defaults_from_json() {
        let c: AccountConfig =
            serde_json::from_str(r#"{"currency":"USD","starting_balance":"1000"}"#).unwrap();
        assert_eq!(c, AccountConfig::new("USD", dec!(1000)));
    }
}
