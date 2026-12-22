//! Bars that are calculated from the bars of a symbol: Heikin Ashi, and the
//! chart types that do not follow time (Renko, line break, Kagi and point &
//! figure). The chart (`candela-chart`) and Pine's `ticker.*` functions both use
//! this module, so a Renko chart and `ticker.renko` show the same bricks.
//!
//! [`Builder`] is fed with the *confirmed* bars of the plain symbol; the forming
//! bar never makes a new brick, so the result does not repaint. One source bar
//! can produce several bars or none; they get the source bar's open time plus
//! 0, 1, 2, … milliseconds. [`Builder::unfinished`] is what the next bar looks
//! like so far. The rules (sizes, grids, first bar) are written down in
//! `docs/pine.md`.

use candela_model::Bar;

use crate::{Atr, Indicator};

/// Heikin Ashi bar from a source bar and the previous Heikin Ashi (open, close)
/// (`None` for the first bar).
pub fn heikin_ashi(b: &Bar, prev: Option<(f64, f64)>) -> Bar {
    let close = (b.open + b.high + b.low + b.close) / 4.0;
    let open = match prev {
        Some((po, pc)) => (po + pc) / 2.0,
        None => (b.open + b.close) / 2.0,
    };
    Bar {
        time: b.time,
        open,
        high: b.high.max(open).max(close),
        low: b.low.min(open).min(close),
        close,
        volume: b.volume,
    }
}

/// More bars than this from one source bar means that the size is far too
/// small for the symbol.
const MAX_PER_BAR: usize = 2000;

/// How the size of a box or a reversal is given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// ATR of this length at the source bar, rounded to the tick size.
    Atr(usize),
    /// A price distance.
    Fixed(f64),
    /// Percent of the source bar's close.
    Percent(f64),
}

/// A chart type with its settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Built {
    /// Bricks of one size.
    Renko {
        /// Size of a brick.
        size: Size,
        /// Whether bricks have a wick against their direction.
        wicks: bool,
        /// Follow open, high, low and close instead of closes only.
        ohlc: bool,
    },
    /// Lines that need a new extreme of the last lines.
    LineBreak {
        /// How many of the last lines a reversal has to break.
        lines: usize,
    },
    /// Lines that run until the price turns by an amount.
    Kagi {
        /// The amount of a reversal.
        reversal: Size,
    },
    /// Columns of rising (X) or falling (O) boxes.
    PointFigure {
        /// Size of a box.
        size: Size,
        /// Use highs and lows instead of closes.
        high_low: bool,
        /// How many boxes a reversal takes.
        reversal: usize,
    },
}

impl Built {
    fn size(self) -> Option<Size> {
        match self {
            Built::Renko { size, .. } | Built::PointFigure { size, .. } => Some(size),
            Built::Kagi { reversal } => Some(reversal),
            Built::LineBreak { .. } => None,
        }
    }
}

/// Turns source bars into the bars of a chart type.
#[derive(Clone, Debug)]
pub struct Builder {
    kind: Built,
    mintick: f64,
    atr: Option<Atr>,
    /// Box or reversal size at the last source bar.
    size: Option<f64>,
    /// The last (open, close) of a brick, line or running column.
    last: Option<(f64, f64)>,
    /// Bodies of the last lines (line break), oldest first.
    lines: Vec<(f64, f64)>,
    /// Extremes and volume of the source since the last finished bar.
    high: f64,
    low: f64,
    volume: f64,
    /// Close of the last source bar.
    price: f64,
    out: Vec<Bar>,
}

impl Builder {
    /// A builder for `kind` that has seen no bars. `mintick` is the symbol's tick
    /// size: ATR sizes are rounded to it.
    pub fn new(kind: Built, mintick: f64) -> Builder {
        Builder {
            kind,
            mintick: if mintick > 0.0 { mintick } else { 0.01 },
            atr: match kind.size() {
                Some(Size::Atr(n)) => Some(Atr::new(n)),
                _ => None,
            },
            size: None,
            last: None,
            lines: Vec::new(),
            high: f64::NEG_INFINITY,
            low: f64::INFINITY,
            volume: 0.0,
            price: f64::NAN,
            out: Vec::new(),
        }
    }

    /// The box or reversal size at the last source bar (`None`: not known yet, or
    /// the type has none).
    pub fn size(&self) -> Option<f64> {
        self.size
    }

    /// The bars finished by a confirmed source bar. Fails when the size is far too
    /// small for the symbol; the builder is of no use after that.
    pub fn push(&mut self, src: &Bar) -> Result<Vec<Bar>, String> {
        if !(src.open.is_finite()
            && src.high.is_finite()
            && src.low.is_finite()
            && src.close.is_finite())
        {
            return Ok(Vec::new());
        }
        self.volume += if src.volume.is_finite() {
            src.volume
        } else {
            0.0
        };
        let size = self.step_size(src);
        self.size = size;
        self.price = src.close;
        match self.kind {
            Built::Renko { wicks, ohlc, .. } => {
                for p in self.path(src, ohlc) {
                    self.renko(p, size, wicks)?;
                }
            }
            Built::LineBreak { lines } => self.line_break(src.close, lines),
            Built::Kagi { .. } => self.kagi(src.close, size),
            Built::PointFigure {
                high_low, reversal, ..
            } => self.point_figure(src, size, high_low, reversal)?,
        }
        let mut out = std::mem::take(&mut self.out);
        for (i, b) in out.iter_mut().enumerate() {
            b.time = src.time + i as i64;
        }
        Ok(out)
    }

    /// The bar after the finished ones as it stands with `next`, the source bar that
    /// is still forming (`None`: as it was left by the last confirmed one). Always a
    /// single bar, whose time is not set:
    ///
    /// * Renko and line break: from the edge of the last brick or line to the
    ///   current price, however many bricks that is. Flat at the price while it is
    ///   inside the last brick or line, and while it does not break the lines.
    /// * Kagi and point & figure: the running line or column. A move with it extends
    ///   it at once, a reversal shows when the source bar closes.
    ///
    /// `None` before the first price (or, for sizes from the ATR, the first size).
    pub fn unfinished(&self, next: Option<&Bar>) -> Option<Bar> {
        let next = next.filter(|b| {
            b.open.is_finite() && b.high.is_finite() && b.low.is_finite() && b.close.is_finite()
        });
        let (a, b) = self.last?;
        let (top, bottom) = (a.max(b), a.min(b));
        let volume = self.volume
            + next
                .map(|b| b.volume)
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
        let made = |open: f64, close: f64, high: f64, low: f64| Bar {
            time: 0,
            open,
            high: high.max(open).max(close),
            low: low.min(open).min(close),
            close,
            volume,
        };
        match self.kind {
            Built::Renko { wicks, ohlc, .. } => {
                let price = next.map_or(self.price, |b| b.close);
                let open = price.clamp(bottom, top);
                if !wicks {
                    return Some(made(open, price, open, open));
                }
                let (mut high, mut low) = (self.high, self.low);
                for p in next.map(|b| self.path(b, ohlc)).unwrap_or_default() {
                    high = high.max(p);
                    low = low.min(p);
                }
                // As for finished bricks: only the wick against the direction.
                Some(match price.total_cmp(&open) {
                    std::cmp::Ordering::Greater => made(open, price, price, low),
                    std::cmp::Ordering::Less => made(open, price, high, price),
                    std::cmp::Ordering::Equal => made(open, price, open, open),
                })
            }
            Built::LineBreak { lines } => {
                let price = next.map_or(self.price, |b| b.close);
                let open = self.break_start(price, lines).unwrap_or(price);
                Some(made(open, price, open, open))
            }
            Built::Kagi { .. } => {
                let mut end = b;
                if let Some(n) = next
                    && (a == b || (b > a) == (n.close > b))
                {
                    end = n.close;
                }
                Some(made(a, end, a, a))
            }
            Built::PointFigure { high_low, .. } => {
                let mut end = b;
                if let (Some(n), Some(size)) = (next, self.size) {
                    let (hi, lo) = if high_low {
                        (n.high, n.low)
                    } else {
                        (n.close, n.close)
                    };
                    let up = ((hi - b) / size + 1e-9).floor();
                    let down = ((b - lo) / size + 1e-9).floor();
                    if b >= a && up >= 1.0 {
                        end = b + up * size;
                    } else if b <= a && down >= 1.0 {
                        end = b - down * size;
                    }
                }
                Some(made(a, end, a, a))
            }
        }
    }

    /// The box or reversal size at this bar (`None`: not known yet).
    fn step_size(&mut self, src: &Bar) -> Option<f64> {
        let raw = match self.kind.size()? {
            Size::Atr(_) => {
                let atr = self.atr.as_mut()?.update((src.high, src.low, src.close));
                // `max` would turn the `NaN` of the warm-up into one tick.
                if !atr.is_finite() {
                    return None;
                }
                (atr / self.mintick).round().max(1.0) * self.mintick
            }
            Size::Fixed(x) => x,
            Size::Percent(p) => src.close.abs() * p / 100.0,
        };
        (raw.is_finite() && raw > 0.0).then_some(raw)
    }

    /// The prices a source bar visits (the nearer extreme first).
    fn path(&self, src: &Bar, ohlc: bool) -> Vec<f64> {
        if !ohlc {
            return vec![src.close];
        }
        if src.high - src.open <= src.open - src.low {
            vec![src.open, src.high, src.low, src.close]
        } else {
            vec![src.open, src.low, src.high, src.close]
        }
    }

    /// Finishes a bar from `open` to `close`; it takes the volume collected
    /// since the previous one.
    fn emit(&mut self, open: f64, close: f64, high: f64, low: f64) {
        self.out.push(Bar {
            time: 0,
            open,
            high,
            low,
            close,
            volume: std::mem::take(&mut self.volume),
        });
    }

    /// `x` on the grid of multiples of `size` (nearest line).
    fn on_grid(x: f64, size: f64) -> f64 {
        (x / size).round() * size
    }

    fn check_count(&self) -> Result<(), String> {
        if self.out.len() >= MAX_PER_BAR {
            return Err(format!(
                "one bar makes more than {MAX_PER_BAR} boxes; use a larger box size"
            ));
        }
        Ok(())
    }

    fn renko(&mut self, price: f64, size: Option<f64>, wicks: bool) -> Result<(), String> {
        self.high = self.high.max(price);
        self.low = self.low.min(price);
        let Some(size) = size else { return Ok(()) };
        let Some((mut open, mut close)) = self.last else {
            // The first price only sets the grid.
            let base = Self::on_grid(price, size);
            self.last = Some((base, base));
            (self.high, self.low) = (price, price);
            return Ok(());
        };
        // Tolerance for grids such as 0.1 + 0.2.
        let eps = size * 1e-9;
        loop {
            let (top, bottom) = (open.max(close), open.min(close));
            let (o, c) = if price >= top + size - eps {
                (top, top + size)
            } else if price <= bottom - size + eps {
                (bottom, bottom - size)
            } else {
                break;
            };
            self.check_count()?;
            let (mut high, mut low) = (o.max(c), o.min(c));
            if wicks {
                // Only the wick against the brick: the other end is its close.
                if c > o {
                    low = low.min(self.low);
                } else {
                    high = high.max(self.high);
                }
            }
            self.emit(o, c, high, low);
            (open, close) = (o, c);
            (self.high, self.low) = (c, c);
        }
        self.high = self.high.max(price);
        self.low = self.low.min(price);
        self.last = Some((open, close));
        Ok(())
    }

    /// Where a line to `price` starts when it breaks the last `n` lines: up from the
    /// top of the last line, down from its bottom.
    fn break_start(&self, price: f64, n: usize) -> Option<f64> {
        let (open, close) = self.last?;
        let from = self.lines.len().saturating_sub(n);
        let (mut top, mut bottom) = (open.max(close), open.min(close));
        for (o, c) in &self.lines[from..] {
            top = top.max(o.max(*c));
            bottom = bottom.min(o.min(*c));
        }
        if price > top {
            Some(open.max(close))
        } else if price < bottom {
            Some(open.min(close))
        } else {
            None
        }
    }

    fn line_break(&mut self, price: f64, n: usize) {
        if self.last.is_none() {
            self.last = Some((price, price));
            return;
        }
        let Some(start) = self.break_start(price, n) else {
            return;
        };
        self.emit(start, price, start.max(price), start.min(price));
        let from = self.lines.len().saturating_sub(n);
        self.lines.drain(..from);
        self.lines.push((start, price));
        self.last = Some((start, price));
    }

    /// `last` is the running line; it is finished by a reversal.
    fn kagi(&mut self, price: f64, size: Option<f64>) {
        let Some((start, end)) = self.last else {
            self.last = Some((price, price));
            return;
        };
        if start == end {
            // No direction yet.
            self.last = Some((start, price));
            return;
        }
        let up = end > start;
        let extends = if up { price > end } else { price < end };
        if extends {
            self.last = Some((start, price));
            return;
        }
        let Some(size) = size else { return };
        if (price - end).abs() >= size * (1.0 - 1e-9) {
            self.emit(start, end, start.max(end), start.min(end));
            self.last = Some((end, price));
        }
    }

    /// `last` is the running column: (first box edge, last box edge).
    fn point_figure(
        &mut self,
        src: &Bar,
        size: Option<f64>,
        high_low: bool,
        reversal: usize,
    ) -> Result<(), String> {
        let Some(size) = size else { return Ok(()) };
        let (hi, lo) = if high_low {
            (src.high, src.low)
        } else {
            (src.close, src.close)
        };
        let Some((start, end)) = self.last else {
            let base = Self::on_grid(src.close, size);
            self.last = Some((base, base));
            return Ok(());
        };
        // Whole boxes from `from` to `to`.
        let boxes = |from: f64, to: f64| ((to - from) / size + 1e-9).floor();
        let up = boxes(end, hi);
        let down = boxes(lo, end);
        let turn = reversal as f64;
        if start == end {
            // The first column starts with the first full box.
            if up >= 1.0 {
                self.last = Some((start, end + up * size));
            } else if down >= 1.0 {
                self.last = Some((start, end - down * size));
            }
            return Ok(());
        }
        let rising = end > start;
        let (with, against) = if rising { (up, down) } else { (down, up) };
        let sign = if rising { 1.0 } else { -1.0 };
        if with >= 1.0 {
            self.last = Some((start, end + sign * with * size));
        } else if against >= turn {
            self.check_count()?;
            self.emit(start, end, start.max(end), start.min(end));
            // A new column starts one box away from the finished one.
            self.last = Some((end - sign * size, end - sign * against * size));
            if against == 1.0 {
                // A single box: the column needs two different edges.
                self.last = Some((end, end - sign * size));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(i: i64, open: f64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            time: i * 60_000,
            open,
            high,
            low,
            close,
            volume: 10.0,
        }
    }

    /// (time, open, high, low, close, volume) of the bars made from closes.
    type Row = (i64, f64, f64, f64, f64, f64);

    fn rows(kind: Built, bars: &[Bar]) -> Vec<Row> {
        let mut b = Builder::new(kind, 0.01);
        bars.iter()
            .flat_map(|x| b.push(x).unwrap())
            .map(|b| (b.time, b.open, b.high, b.low, b.close, b.volume))
            .collect()
    }

    fn closes(v: &[f64]) -> Vec<Bar> {
        v.iter()
            .enumerate()
            .map(|(i, c)| bar(i as i64, *c, *c, *c, *c))
            .collect()
    }

    fn renko(size: f64, wicks: bool, ohlc: bool) -> Built {
        Built::Renko {
            size: Size::Fixed(size),
            wicks,
            ohlc,
        }
    }

    #[test]
    fn renko_bricks() {
        // Grid at 100. 104 is no brick, 121 makes two; 111 is above 110 - 10; 95 falls
        // below 110 - 10, so one down brick from the bottom of the last one.
        let got = rows(
            renko(10.0, false, false),
            &closes(&[101.0, 104.0, 121.0, 111.0, 95.0]),
        );
        assert_eq!(
            got,
            [
                (120_000, 100.0, 110.0, 100.0, 110.0, 30.0),
                (120_001, 110.0, 120.0, 110.0, 120.0, 0.0),
                (240_000, 110.0, 110.0, 100.0, 100.0, 20.0),
            ]
        );
    }

    #[test]
    fn renko_wicks_and_ohlc() {
        // The dip to 93 before the first brick is its lower wick; the rise to 113 is above
        // the next brick's... a down brick from 100 with an upper wick.
        let got = rows(
            renko(10.0, true, false),
            &closes(&[100.0, 93.0, 111.0, 113.0, 89.0]),
        );
        assert_eq!(
            got,
            [
                (120_000, 100.0, 110.0, 93.0, 110.0, 30.0),
                (240_000, 100.0, 113.0, 90.0, 90.0, 20.0),
            ]
        );
        // Open 100, low 90 (nearer), high 115, close 100: one down brick, then up bricks from
        // its top.
        let got = rows(
            renko(10.0, false, true),
            &[bar(0, 100.0, 115.0, 90.0, 100.0)],
        );
        assert_eq!(
            got,
            [
                (0, 100.0, 100.0, 90.0, 90.0, 10.0),
                (1, 100.0, 110.0, 100.0, 110.0, 0.0),
            ]
        );
    }

    #[test]
    fn renko_sizes() {
        // Decimal grid: 0.1, 0.2, 0.3 without a rounding gap.
        let got = rows(renko(0.1, false, false), &closes(&[0.0, 0.1, 0.2, 0.3]));
        assert_eq!(got.len(), 3);
        // 10 % of the close: 100 -> size 10, base 100; 125 -> size 12.5, two bricks.
        let kind = Built::Renko {
            size: Size::Percent(10.0),
            wicks: false,
            ohlc: false,
        };
        let got = rows(kind, &closes(&[100.0, 125.0]));
        assert_eq!((got[0].4, got[1].4, got.len()), (112.5, 125.0, 2));
        // ATR(2) of a range of 4 is 4; nothing before it is known (bar 1).
        let kind = Built::Renko {
            size: Size::Atr(2),
            wicks: false,
            ohlc: false,
        };
        let bars: Vec<Bar> = [100.0, 100.0, 100.0, 102.0, 104.0]
            .iter()
            .enumerate()
            .map(|(i, c)| bar(i as i64, *c, c + 2.0, c - 2.0, *c))
            .collect();
        let got = rows(kind, &bars);
        assert_eq!(got, [(240_000, 100.0, 104.0, 100.0, 104.0, 50.0)]);
        // Moves before the first ATR make nothing, not bricks of one tick.
        let bars: Vec<Bar> = [100.0, 104.0, 108.0]
            .iter()
            .enumerate()
            .map(|(i, c)| bar(i as i64, *c, c + 2.0, c - 2.0, *c))
            .collect();
        let kind = Built::Renko {
            size: Size::Atr(4),
            wicks: false,
            ohlc: false,
        };
        assert_eq!(rows(kind, &bars), []);
        // A far too small box is an error, not an endless run.
        let mut b = Builder::new(renko(0.001, false, false), 0.01);
        b.push(&bars[0]).unwrap();
        assert!(b.push(&bars[2]).unwrap_err().contains("larger box size"));
    }

    #[test]
    fn line_break_lines() {
        // 10, up 11, 12, 13; 12.5 and 10.5 stay inside the last three lines (10..13); 9.5
        // breaks them: down from the bottom of the last line (12); 9 continues; 12.2 is
        // inside (top 13), 14 breaks up from the top of the last line (9.5).
        let got = rows(
            Built::LineBreak { lines: 3 },
            &closes(&[10.0, 11.0, 12.0, 13.0, 12.5, 10.5, 9.5, 9.0, 12.2, 14.0]),
        );
        let oc: Vec<_> = got.iter().map(|r| (r.0 / 60_000, r.1, r.4)).collect();
        assert_eq!(
            oc,
            [
                (1, 10.0, 11.0),
                (2, 11.0, 12.0),
                (3, 12.0, 13.0),
                (6, 12.0, 9.5),
                (7, 9.5, 9.0),
                (9, 9.5, 14.0),
            ]
        );
        assert_eq!(got[3].5, 30.0);
    }

    #[test]
    fn kagi_lines_finish_on_a_reversal() {
        // Up from 10 to 15; 13 is only 2 below; 12 reverses (3), so the line 10..15 is done.
        // Down to 11; 14 reverses again.
        let got = rows(
            Built::Kagi {
                reversal: Size::Fixed(3.0),
            },
            &closes(&[10.0, 12.0, 15.0, 13.0, 12.0, 11.0, 14.0]),
        );
        assert_eq!(
            got,
            [
                (240_000, 10.0, 15.0, 10.0, 15.0, 50.0),
                (360_000, 15.0, 15.0, 11.0, 11.0, 20.0),
            ]
        );
    }

    #[test]
    fn point_and_figure_columns() {
        // Box 1, reversal 3. X from 100 to 105, 103 is two boxes only, 101.5 is three: the X
        // column is done and O runs 104..102; down to 100, then 103.4 turns it.
        let kind = |high_low| Built::PointFigure {
            size: Size::Fixed(1.0),
            high_low,
            reversal: 3,
        };
        let got = rows(
            kind(false),
            &closes(&[100.0, 102.0, 105.2, 103.0, 101.5, 100.0, 103.4]),
        );
        let oc: Vec<_> = got.iter().map(|r| (r.0 / 60_000, r.1, r.4)).collect();
        assert_eq!(oc, [(4, 100.0, 105.0), (6, 104.0, 100.0)]);
        // Highs and lows: an extension wins over a reversal on the same bar.
        let got = rows(
            kind(true),
            &[
                bar(0, 100.0, 100.0, 100.0, 100.0),
                bar(1, 100.0, 103.0, 100.0, 101.0),
                bar(2, 101.0, 104.0, 100.0, 101.0),
                bar(3, 101.0, 102.0, 101.0, 101.0),
            ],
        );
        let oc: Vec<_> = got.iter().map(|r| (r.0 / 60_000, r.1, r.4)).collect();
        assert_eq!(oc, [(3, 100.0, 104.0)]);
    }

    #[test]
    fn missing_prices_are_skipped() {
        let mut b = Builder::new(Built::LineBreak { lines: 3 }, 0.01);
        assert!(b.push(&closes(&[f64::NAN])[0]).unwrap().is_empty());
        assert!(b.last.is_none());
    }

    /// (open, high, low, close, volume) of the unfinished bar after `v` with `next` forming.
    fn unfinished(kind: Built, v: &[f64], next: Option<Bar>) -> (f64, f64, f64, f64, f64) {
        let mut b = Builder::new(kind, 0.01);
        for x in closes(v) {
            b.push(&x).unwrap();
        }
        let u = b.unfinished(next.as_ref()).unwrap();
        (u.open, u.high, u.low, u.close, u.volume)
    }

    #[test]
    fn unfinished_renko_brick() {
        let next = |c: f64| Some(bar(9, c, c, c, c));
        let kind = renko(10.0, true, false);
        // One up brick 100..110, then the price dips to 107 and stands at 113.
        let v = [100.0, 111.0, 107.0];
        assert_eq!(
            unfinished(kind, &v, None),
            (107.0, 107.0, 107.0, 107.0, 10.0)
        );
        assert_eq!(
            unfinished(kind, &v, next(113.0)),
            (110.0, 113.0, 107.0, 113.0, 20.0)
        );
        // Down from the bottom of the last brick; the wick reaches the high since then (111).
        assert_eq!(
            unfinished(kind, &v, next(95.0)),
            (100.0, 111.0, 95.0, 95.0, 20.0)
        );
        // More than one brick stays one bar; without wicks it is a plain body.
        let plain = renko(10.0, false, false);
        assert_eq!(
            unfinished(plain, &v, next(134.0)),
            (110.0, 134.0, 110.0, 134.0, 20.0)
        );
        assert!(Builder::new(kind, 0.01).unfinished(None).is_none());
        // The forming bar changed nothing.
        let mut b = Builder::new(plain, 0.01);
        b.push(&closes(&[100.0])[0]).unwrap();
        b.unfinished(next(150.0).as_ref()).unwrap();
        assert_eq!(
            b.push(&bar(1, 112.0, 112.0, 112.0, 112.0)).unwrap().len(),
            1
        );
    }

    #[test]
    fn unfinished_lines_and_columns() {
        let next = |c: f64| Some(bar(9, c, c, c, c));
        let lb = Built::LineBreak { lines: 3 };
        let v = [10.0, 11.0, 12.0, 13.0];
        assert_eq!(unfinished(lb, &v, next(12.5)).0, 12.5);
        assert_eq!(unfinished(lb, &v, next(9.0)), (12.0, 12.0, 9.0, 9.0, 10.0));
        assert_eq!(
            unfinished(lb, &v, next(14.0)),
            (13.0, 14.0, 13.0, 14.0, 10.0)
        );

        let kagi = Built::Kagi {
            reversal: Size::Fixed(3.0),
        };
        let v = [10.0, 15.0];
        assert_eq!(unfinished(kagi, &v, None), (10.0, 15.0, 10.0, 15.0, 20.0));
        assert_eq!(unfinished(kagi, &v, next(16.0)).3, 16.0);
        // A reversal waits for the close of the source bar.
        assert_eq!(unfinished(kagi, &v, next(11.0)).3, 15.0);

        let pnf = Built::PointFigure {
            size: Size::Fixed(1.0),
            high_low: true,
            reversal: 3,
        };
        let v = [100.0, 102.0];
        assert_eq!(unfinished(pnf, &v, None).3, 102.0);
        assert_eq!(
            unfinished(pnf, &v, Some(bar(2, 102.0, 104.5, 102.0, 103.0))).3,
            104.0
        );
        assert_eq!(unfinished(pnf, &v, next(97.0)).3, 102.0);
    }

    #[test]
    fn unfinished_bar_closes_as_the_finished_one() {
        // Closing the forming bar gives the unfinished line when it makes exactly one.
        let forming = bar(9, 14.0, 14.0, 14.0, 14.0);
        let mut b = Builder::new(Built::LineBreak { lines: 3 }, 0.01);
        for x in closes(&[10.0, 11.0, 12.0]) {
            b.push(&x).unwrap();
        }
        let mut u = b.unfinished(Some(&forming)).unwrap();
        u.time = forming.time;
        assert_eq!(b.push(&forming).unwrap(), [u]);
    }
}
