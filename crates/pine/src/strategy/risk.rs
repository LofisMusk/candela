//! The `strategy.risk.*` rules that stop trading: `max_drawdown`,
//! `max_intraday_loss`, `max_intraday_filled_orders` and
//! `max_cons_loss_days`.
//!
//! This module only keeps the limits and the numbers they are compared with;
//! the broker cancels the orders and closes the position when
//! [`RiskRules::breached`] (or a new day) says so.

/// A loss limit in money or in percent of the highest equity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LossLimit {
    Cash(f64),
    Percent(f64),
}

impl LossLimit {
    /// The equity at which the limit is reached, coming from `peak`.
    fn floor(self, peak: f64) -> f64 {
        match self {
            LossLimit::Cash(x) => peak - x,
            LossLimit::Percent(x) => peak * (1.0 - x / 100.0),
        }
    }
}

/// How long orders are refused after a rule was broken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Block {
    #[default]
    None,
    /// Until the next trading day.
    Day,
    /// For the rest of the run.
    Forever,
}

/// A rule that was broken: how long it blocks and the text on the closing fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Breach {
    pub block: Block,
    pub reason: &'static str,
}

/// The limits set by the script and the state they are checked against.
#[derive(Clone, Debug)]
pub(crate) struct RiskRules {
    pub max_drawdown: Option<LossLimit>,
    pub max_intraday_loss: Option<LossLimit>,
    pub max_filled_orders: Option<u32>,
    pub max_loss_days: Option<u32>,
    block: Block,
    /// Highest equity of the run and of the day.
    peak: f64,
    day_peak: f64,
    /// Equity at the start of the day.
    day_start: f64,
    day: Option<i64>,
    filled_today: u32,
    loss_days: u32,
}

impl RiskRules {
    pub fn new(equity: f64) -> Self {
        Self {
            max_drawdown: None,
            max_intraday_loss: None,
            max_filled_orders: None,
            max_loss_days: None,
            block: Block::None,
            peak: equity,
            day_peak: equity,
            day_start: equity,
            day: None,
            filled_today: 0,
            loss_days: 0,
        }
    }

    /// No order may be placed now.
    pub fn blocked(&self) -> bool {
        self.block != Block::None
    }

    /// The script set a rule that is checked along the bar.
    pub fn active(&self) -> bool {
        self.max_drawdown.is_some()
            || self.max_intraday_loss.is_some()
            || self.max_filled_orders.is_some()
    }

    pub fn block(&mut self, block: Block) {
        self.block = self.block.max(block);
    }

    pub fn count_fill(&mut self) {
        self.filled_today += 1;
    }

    /// A bar of trading day `day` starts with `equity` (the previous close).
    /// Returns the breach of `max_cons_loss_days` by the days that ended.
    pub fn start_bar(&mut self, day: i64, equity: f64) -> Option<Breach> {
        self.peak = self.peak.max(equity);
        if self.day == Some(day) {
            return None;
        }
        if self.day.is_some() {
            if equity < self.day_start {
                self.loss_days += 1;
            } else {
                self.loss_days = 0;
            }
        }
        self.day = Some(day);
        self.day_start = equity;
        self.day_peak = equity;
        self.filled_today = 0;
        if self.block == Block::Day {
            self.block = Block::None;
        }
        (!self.blocked() && self.max_loss_days.is_some_and(|n| self.loss_days >= n)).then_some(
            Breach {
                block: Block::Forever,
                reason: "Max consecutive loss days",
            },
        )
    }

    /// Takes the current equity into account and returns the first rule it
    /// (or the number of fills) breaks.
    pub fn breached(&mut self, equity: f64) -> Option<Breach> {
        self.peak = self.peak.max(equity);
        self.day_peak = self.day_peak.max(equity);
        if self.blocked() {
            return None;
        }
        let hit = |limit: Option<LossLimit>, peak: f64| {
            limit.is_some_and(|l| equity <= l.floor(peak) + 1e-9 * peak.abs())
        };
        if hit(self.max_drawdown, self.peak) {
            return Some(Breach {
                block: Block::Forever,
                reason: "Max drawdown",
            });
        }
        if hit(self.max_intraday_loss, self.day_peak) {
            let gone =
                equity <= 0.0 && matches!(self.max_intraday_loss, Some(LossLimit::Percent(_)));
            return Some(Breach {
                block: if gone { Block::Forever } else { Block::Day },
                reason: "Max intraday loss",
            });
        }
        if self
            .max_filled_orders
            .is_some_and(|n| self.filled_today >= n)
        {
            return Some(Breach {
                block: Block::Day,
                reason: "Max intraday filled orders",
            });
        }
        None
    }

    /// The highest equity at which a loss rule closes the position.
    pub fn stop_equity(&self) -> Option<f64> {
        if self.blocked() {
            return None;
        }
        let a = self.max_drawdown.map(|l| l.floor(self.peak));
        let b = self.max_intraday_loss.map(|l| l.floor(self.day_peak));
        match (a, b) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawdown_is_measured_from_the_highest_equity() {
        let mut r = RiskRules::new(1000.0);
        r.max_drawdown = Some(LossLimit::Percent(10.0));
        assert_eq!(r.breached(1200.0), None);
        assert_eq!(r.stop_equity(), Some(1080.0));
        assert_eq!(r.breached(1081.0), None);
        let b = r.breached(1080.0).unwrap();
        assert_eq!(b.block, Block::Forever);
        r.block(b.block);
        assert_eq!(r.breached(0.0), None);
        assert_eq!(r.start_bar(5, 0.0), None);
        assert!(r.blocked());
    }

    #[test]
    fn intraday_rules_reset_on_a_new_day() {
        let mut r = RiskRules::new(1000.0);
        r.max_intraday_loss = Some(LossLimit::Cash(100.0));
        r.max_filled_orders = Some(2);
        r.start_bar(1, 1000.0);
        r.count_fill();
        assert_eq!(r.breached(950.0), None);
        r.count_fill();
        assert_eq!(
            r.breached(950.0).unwrap().reason,
            "Max intraday filled orders"
        );
        r.block(Block::Day);
        r.start_bar(2, 950.0);
        assert!(!r.blocked());
        assert_eq!(r.breached(851.0), None);
        assert_eq!(r.breached(850.0).unwrap().reason, "Max intraday loss");
    }

    #[test]
    fn a_flat_or_winning_day_ends_the_losing_streak() {
        let mut r = RiskRules::new(1000.0);
        r.max_loss_days = Some(2);
        assert_eq!(r.start_bar(1, 1000.0), None);
        assert_eq!(r.start_bar(2, 990.0), None); // day 1 lost
        assert_eq!(r.start_bar(3, 990.0), None); // day 2 flat
        assert_eq!(r.start_bar(4, 980.0), None); // day 3 lost
        assert_eq!(r.start_bar(5, 970.0).unwrap().block, Block::Forever); // day 4 lost
    }
}
