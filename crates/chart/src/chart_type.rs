//! The chart types of the main series and their settings.
//!
//! Most types draw the symbol's bars as they are. Heikin Ashi recalculates each bar, and
//! Renko, line break, Kagi and point & figure make their own bars, which do not follow
//! time; both are built by [`candela_ta::charttypes`] (see `displayed.rs` for how they
//! are kept up to date and `series.rs` for how every type is drawn).

use candela_ta::charttypes::{Built, Size};
use serde::{Deserialize, Serialize};

/// Longest ATR, most lines and most reversal boxes a setting may ask for.
const MAX_SETTING: u32 = 500;

/// Size of a Renko or point & figure box, or of a Kagi reversal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BoxSize {
    /// The Average True Range over `length` bars, rounded to the tick size.
    Atr {
        /// Length of the ATR.
        length: u32,
    },
    /// A price distance.
    Fixed {
        /// The distance, above zero.
        value: f64,
    },
}

impl Default for BoxSize {
    fn default() -> Self {
        Self::Atr { length: 14 }
    }
}

impl BoxSize {
    fn sanitized(self) -> Self {
        match self {
            Self::Atr { length } => Self::Atr {
                length: length.clamp(1, MAX_SETTING),
            },
            Self::Fixed { value } if value.is_finite() && value > 0.0 => self,
            Self::Fixed { .. } => Self::default(),
        }
    }

    fn size(self) -> Size {
        match self {
            Self::Atr { length } => Size::Atr(length as usize),
            Self::Fixed { value } => Size::Fixed(value),
        }
    }
}

fn three() -> u32 {
    3
}

fn half() -> f64 {
    50.0
}

fn yes() -> bool {
    true
}

/// How the main series is drawn. The JSON form is `{ "type": "renko", ... }` with the
/// settings of that type; missing settings use the defaults.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChartType {
    /// Candles, coloured by close against open.
    #[default]
    Candles,
    /// Candles that are hollow when they close above their open, coloured by the close
    /// against the previous close.
    HollowCandles,
    /// Open, high, low, close bars.
    Bars,
    /// A line through the closes.
    Line,
    /// A line through the closes with a dot on every bar.
    LineMarkers,
    /// A line through the closes that only moves at the bars.
    StepLine,
    /// A line through the closes with the area below it filled.
    Area,
    /// A line through the closes, coloured by its side of a level.
    Baseline {
        /// The level in percent of the pane's height, from the bottom.
        #[serde(default = "half")]
        level: f64,
    },
    /// A block from the low to the high of each bar.
    HighLow,
    /// Columns up to the close, coloured by the close against the previous close.
    Columns,
    /// Heikin Ashi candles.
    HeikinAshi,
    /// Bricks of one size.
    Renko {
        /// Size of a brick.
        #[serde(default)]
        size: BoxSize,
        /// Whether bricks show how far the price went against them.
        #[serde(default = "yes")]
        wicks: bool,
    },
    /// A new line for every close beyond the last lines.
    LineBreak {
        /// How many of the last lines a reversal has to break.
        #[serde(default = "three")]
        lines: u32,
    },
    /// One line that turns when the price reverses by an amount.
    Kagi {
        /// The amount.
        #[serde(default)]
        reversal: BoxSize,
    },
    /// Columns of X (rising) and O (falling).
    PointFigure {
        /// Size of a box.
        #[serde(default)]
        size: BoxSize,
        /// How many boxes start a new column.
        #[serde(default = "three")]
        reversal: u32,
    },
}

/// How the displayed bars come from the symbol's bars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Transform {
    /// They are the same.
    Plain,
    /// One Heikin Ashi bar per bar.
    HeikinAshi,
    /// Bars that do not follow time.
    Built(Built),
}

impl ChartType {
    /// The type with every setting inside its limits (a size that is not above zero
    /// becomes the default).
    pub fn sanitized(self) -> Self {
        match self {
            Self::Baseline { level } => Self::Baseline {
                level: if level.is_finite() {
                    level.clamp(0.0, 100.0)
                } else {
                    half()
                },
            },
            Self::Renko { size, wicks } => Self::Renko {
                size: size.sanitized(),
                wicks,
            },
            Self::LineBreak { lines } => Self::LineBreak {
                lines: lines.clamp(1, MAX_SETTING),
            },
            Self::Kagi { reversal } => Self::Kagi {
                reversal: reversal.sanitized(),
            },
            Self::PointFigure { size, reversal } => Self::PointFigure {
                size: size.sanitized(),
                reversal: reversal.clamp(1, MAX_SETTING),
            },
            other => other,
        }
    }

    pub(crate) fn transform(self) -> Transform {
        match self {
            Self::HeikinAshi => Transform::HeikinAshi,
            Self::Renko { size, wicks } => Transform::Built(Built::Renko {
                size: size.size(),
                wicks,
                ohlc: false,
            }),
            Self::LineBreak { lines } => Transform::Built(Built::LineBreak {
                lines: lines as usize,
            }),
            Self::Kagi { reversal } => Transform::Built(Built::Kagi {
                reversal: reversal.size(),
            }),
            Self::PointFigure { size, reversal } => Transform::Built(Built::PointFigure {
                size: size.size(),
                high_low: true,
                reversal: reversal as usize,
            }),
            _ => Transform::Plain,
        }
    }

    /// Whether the bars on the chart do not follow time (Renko, line break, Kagi, point &
    /// figure): one bar of the symbol makes several of them or none.
    pub fn is_timeless(self) -> bool {
        matches!(self.transform(), Transform::Built(_))
    }

    /// Whether only the closes are drawn, so that auto-scale follows them alone.
    pub(crate) fn closes_only(self) -> bool {
        matches!(
            self,
            Self::Line
                | Self::LineMarkers
                | Self::StepLine
                | Self::Area
                | Self::Baseline { .. }
                | Self::Columns
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_form_and_defaults() {
        let parse = |s: &str| serde_json::from_str::<ChartType>(s);
        assert_eq!(
            parse(r#"{"type":"candles"}"#).unwrap(),
            ChartType::default()
        );
        assert_eq!(
            parse(r#"{"type":"renko"}"#).unwrap(),
            ChartType::Renko {
                size: BoxSize::Atr { length: 14 },
                wicks: true
            }
        );
        let t = ChartType::PointFigure {
            size: BoxSize::Fixed { value: 2.5 },
            reversal: 3,
        };
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(
            json,
            r#"{"type":"pointFigure","size":{"kind":"fixed","value":2.5},"reversal":3}"#
        );
        assert_eq!(parse(&json).unwrap(), t);
        assert!(parse(r#"{"type":"nope"}"#).is_err());
    }

    #[test]
    fn settings_are_limited() {
        assert_eq!(
            ChartType::Kagi {
                reversal: BoxSize::Fixed { value: -1.0 }
            }
            .sanitized(),
            ChartType::Kagi {
                reversal: BoxSize::default()
            }
        );
        assert_eq!(
            ChartType::LineBreak { lines: 0 }.sanitized(),
            ChartType::LineBreak { lines: 1 }
        );
        assert_eq!(
            ChartType::Baseline { level: 140.0 }.sanitized(),
            ChartType::Baseline { level: 100.0 }
        );
    }
}
