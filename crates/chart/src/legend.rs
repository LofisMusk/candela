//! Indicator status lines ("legend") and price-axis value labels, renderer-independent.
//!
//! Every indicator gets one status line: overlay indicators below the main series status
//! line in the main pane, pane indicators at the top of their pane. A line shows the short
//! title, the inputs summary and the value of every output shown in the status line at the
//! hovered bar (or the latest bar), each in the output's colour at that bar. Hosts can hit
//! test the lines ([`Chart::indicator_at`]) to show eye/settings/remove buttons.

use crate::chart::Chart;
use crate::indicator::{Indicator, IndicatorId, OutputSpec};
use crate::layout::{Rect, STATUS_FONT_SIZE, text_width};
use crate::theme::Color;

/// Left inset and top inset of status lines (logical px).
pub const STATUS_INSET: f64 = 8.0;
/// Vertical distance between status lines (logical px).
pub const STATUS_ROW_HEIGHT: f64 = 20.0;

/// Title of the volume overlay's status line.
pub const VOLUME_TITLE: &str = "Volume";

/// The status line of the volume overlay, below the main series line.
#[derive(Debug, Clone, PartialEq)]
pub struct VolumeLegend {
    /// Area covered by the line (logical px), for hit testing.
    pub rect: Rect,
    /// Vertical centre of the text.
    pub y: f64,
    /// Volume of the hovered (or latest) bar; empty while hidden.
    pub value: String,
    /// Colour of the value (that bar's direction).
    pub color: Color,
    /// Whether the overlay is shown.
    pub visible: bool,
}

/// One coloured value in a status line.
#[derive(Debug, Clone, PartialEq)]
pub struct LegendValue {
    /// Formatted value (`—` for `na`).
    pub text: String,
    /// Colour of the output at that bar (secondary text colour when it has none).
    pub color: Color,
}

/// The status line of one indicator.
#[derive(Debug, Clone, PartialEq)]
pub struct LegendEntry {
    /// The indicator.
    pub indicator: IndicatorId,
    /// Pane it is drawn in.
    pub pane: usize,
    /// Area covered by the line (logical px), for hit testing.
    pub rect: Rect,
    /// Vertical centre of the text.
    pub y: f64,
    /// Short title.
    pub title: String,
    /// Inputs summary (may be empty).
    pub inputs: String,
    /// Values (empty when hidden).
    pub values: Vec<LegendValue>,
    /// Runtime error message, if the script stopped.
    pub error: Option<String>,
    /// Status while the script waits for requested data (`Loading X (1D)…`).
    pub status: Option<String>,
    /// Whether the indicator is visible.
    pub visible: bool,
}

/// A value label on a pane's price axis (latest value of an output).
#[derive(Debug, Clone, PartialEq)]
pub struct AxisValueLabel {
    /// Pane.
    pub pane: usize,
    /// Y of the value (logical px, absolute).
    pub y: f64,
    /// Text.
    pub label: String,
    /// Background colour (the output's colour).
    pub color: Color,
}

/// Converts a Pine colour (`0xRRGGBBAA`) to a [`Color`].
pub fn pine_color(c: u32) -> Color {
    Color {
        r: ((c >> 24) & 0xFF) as f32 / 255.0,
        g: ((c >> 16) & 0xFF) as f32 / 255.0,
        b: ((c >> 8) & 0xFF) as f32 / 255.0,
        a: (c & 0xFF) as f32 / 255.0,
    }
}

impl Chart {
    /// Bar whose values the status lines show: the hovered bar, else the latest (in a
    /// window of history: the last one on screen).
    pub fn status_index(&self) -> Option<usize> {
        let last = self.bars.len().checked_sub(1)?;
        Some(
            self.crosshair
                .as_ref()
                .map(|c| c.bar_index)
                .or_else(|| self.linked_bar().map(|(index, _)| index))
                .and_then(|i| usize::try_from(i).ok())
                .filter(|&i| i <= last)
                .unwrap_or_else(|| match self.time.visible_range() {
                    Some((_, end)) if self.windowed() => end.min(last),
                    _ => last,
                }),
        )
    }

    /// Area of the title on the first status line (logical px). `None` without a title.
    pub fn title_rect(&self) -> Option<Rect> {
        let pane = self.layout.panes.first()?.rect;
        if self.title.is_empty() {
            return None;
        }
        let y = pane.y + STATUS_INSET + STATUS_FONT_SIZE / 2.0;
        Some(Rect::new(
            STATUS_INSET - 4.0,
            y - STATUS_ROW_HEIGHT / 2.0,
            (text_width(&self.title, STATUS_FONT_SIZE) + 8.0).min(pane.w),
            STATUS_ROW_HEIGHT,
        ))
    }

    /// Whether a press at (x, y) is for the title: not while a tool draws or the start of a
    /// replay is picked, and not on a drawing or a trading line that crosses it. Hosts open
    /// the symbol search when such a press ends as a click; ask before
    /// [`Chart::pointer_down`], which may end a drawing.
    pub fn title_at(&self, x: f64, y: f64) -> bool {
        self.title_rect().is_some_and(|r| r.contains(x, y))
            && !self.picking_replay
            && !self.drawing_engaged(false)
            && self.hit_trading(x, y, false).is_none()
            && self.hit_drawing(x, y, false).is_none()
    }

    /// The volume overlay's status line, unless it was removed from the chart.
    pub fn volume_legend(&self) -> Option<VolumeLegend> {
        if !self.volume_listed {
            return None;
        }
        let pane = self.layout.panes.first()?.rect;
        let bar = self.status_index().map(|i| self.bars[i]);
        let value = match bar {
            Some(b) if self.volume_visible => crate::chart::format_compact(b.volume),
            _ => String::new(),
        };
        let mut width = text_width(VOLUME_TITLE, STATUS_FONT_SIZE);
        if !value.is_empty() {
            width += STATUS_FONT_SIZE * 0.602 + text_width(&value, STATUS_FONT_SIZE);
        }
        let y = pane.y + STATUS_INSET + STATUS_FONT_SIZE / 2.0 + STATUS_ROW_HEIGHT;
        Some(VolumeLegend {
            rect: Rect::new(
                STATUS_INSET - 4.0,
                y - STATUS_ROW_HEIGHT / 2.0,
                (width + 8.0).min(pane.w),
                STATUS_ROW_HEIGHT,
            ),
            y,
            value,
            color: match bar {
                Some(b) if b.close < b.open => self.theme.series_down,
                _ => self.theme.series_up,
            },
            visible: self.volume_visible,
        })
    }

    /// Status lines of all indicators, top to bottom per pane.
    pub fn legend(&self) -> Vec<LegendEntry> {
        let mut out = Vec::with_capacity(self.indicators.len());
        // Row 0 is the main series, then the volume overlay and compared symbols.
        let mut overlay_row = if self.volume_listed { 2.0 } else { 1.0 };
        overlay_row += self.compared_main_rows() as f64;
        for ind in &self.indicators {
            let Some(pane) = self.indicator_pane(ind.id()) else {
                continue;
            };
            let Some(rect) = self.layout.panes.get(pane).map(|p| p.rect) else {
                continue;
            };
            let row = if pane == 0 {
                let r = overlay_row;
                overlay_row += 1.0;
                r
            } else {
                0.0
            };
            let y = rect.y + STATUS_INSET + STATUS_FONT_SIZE / 2.0 + row * STATUS_ROW_HEIGHT;
            let mut entry = LegendEntry {
                indicator: ind.id(),
                pane,
                rect: Rect::default(),
                y,
                title: ind.info().shorttitle.clone(),
                inputs: ind.inputs_summary(),
                values: Vec::new(),
                error: ind.error().map(|e| e.message.clone()),
                status: ind.loading(),
                visible: ind.visible(),
            };
            if ind.visible() {
                entry.values = self.legend_values(ind);
            }
            let width = legend_width(&entry);
            entry.rect = Rect::new(
                STATUS_INSET - 4.0,
                y - STATUS_ROW_HEIGHT / 2.0,
                (width + 8.0).min(rect.w),
                STATUS_ROW_HEIGHT,
            );
            out.push(entry);
        }
        out
    }

    fn legend_values(&self, ind: &Indicator) -> Vec<LegendValue> {
        let Some(i) = self.status_index() else {
            return Vec::new();
        };
        let format = self.indicator_format(ind);
        let mut values = Vec::new();
        for (desc, data) in ind.outputs().iter().zip(ind.data()) {
            if !desc.display.status_line || !matches!(desc.spec, OutputSpec::Plot { .. }) {
                continue;
            }
            let j = ind.data_index(desc, i);
            let v = j.map_or(f64::NAN, |j| data.value(0, j));
            let c = j.map_or(0, |j| data.color(0, j));
            values.push(LegendValue {
                text: self.format_value(v, format),
                color: if c & 0xFF == 0 {
                    self.theme.text_secondary
                } else {
                    pine_color(c).with_alpha(1.0)
                },
            });
        }
        values
    }

    /// The indicator whose status line contains (x, y), if any.
    pub fn indicator_at(&self, x: f64, y: f64) -> Option<IndicatorId> {
        self.legend()
            .into_iter()
            .find(|e| e.rect.contains(x, y))
            .map(|e| e.indicator)
    }

    /// Price-axis labels with the latest value of every visible plot whose `display`
    /// includes the price scale.
    pub fn indicator_axis_labels(&self) -> Vec<AxisValueLabel> {
        let mut out = Vec::new();
        let Some(last) = self.bars.len().checked_sub(1) else {
            return out;
        };
        for ind in self.indicators.iter().filter(|i| i.visible()) {
            let Some(pane) = self.indicator_pane(ind.id()) else {
                continue;
            };
            let (Some(scale), Some(l)) = (self.pane_price_scale(pane), self.layout.panes.get(pane))
            else {
                continue;
            };
            let format = if pane == 0 {
                None
            } else {
                Some(self.indicator_format(ind))
            };
            for (desc, data) in ind.outputs().iter().zip(ind.data()) {
                if !desc.display.price_scale
                    || !desc.display.pane
                    || !matches!(desc.spec, OutputSpec::Plot { .. })
                {
                    continue;
                }
                let Some(j) = ind.data_index(desc, last) else {
                    continue;
                };
                let (v, c) = (data.value(0, j), data.color(0, j));
                if !v.is_finite() || c & 0xFF == 0 {
                    continue;
                }
                let y = l.rect.y + scale.price_to_y(v);
                if !(l.rect.y..=l.rect.bottom()).contains(&y) {
                    continue;
                }
                let label = match format {
                    None => self.format_axis_price(v),
                    Some(f) => self.format_value(v, f),
                };
                out.push(AxisValueLabel {
                    pane,
                    y,
                    label,
                    color: pine_color(c).with_alpha(1.0),
                });
            }
        }
        out
    }
}

/// Width of a status line's text (logical px).
pub(crate) fn legend_width(e: &LegendEntry) -> f64 {
    let size = STATUS_FONT_SIZE;
    let gap = size * 0.602;
    let mut w = text_width(&e.title, size);
    if !e.inputs.is_empty() {
        w += gap + text_width(&e.inputs, size);
    }
    for v in &e.values {
        w += gap + text_width(&v.text, size);
    }
    if let Some(err) = &e.error {
        w += gap + text_width(err, size);
    }
    if let Some(st) = &e.status {
        w += gap + text_width(st, size);
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::tests::chart;
    use std::collections::BTreeMap;

    const OVERLAY: &str = "//@version=6\nindicator(\"Avg\", \"AVG\", overlay = true)\nlen = input.int(5, \"L\")\nplot(ta.sma(close, len), \"A\", color = #FF0000)\nplot(close, \"Hidden\", display = display.none)\n";
    const PANE: &str = "//@version=6\nindicator(\"Osc\", precision = 1)\nplot(ta.rsi(close, 14), \"R\", color = #00FF0080)\n";

    #[test]
    fn a_press_on_the_title() {
        use crate::drawings::ToolKind;
        use crate::input::Cursor;
        let mut c = chart(300);
        c.set_title("");
        assert_eq!(c.title_rect(), None);
        assert!(!c.title_at(20.0, 14.0));
        c.set_title("ES1! 5m CME");
        let r = c.title_rect().unwrap();
        assert!(c.title_at(20.0, 14.0));
        assert_eq!(c.cursor_at(20.0, 14.0), Cursor::Pointer);
        // Neither the prices after it nor the volume below.
        assert!(!c.title_at(r.right() + 5.0, 14.0));
        let volume = c.volume_legend().unwrap().rect;
        assert!(volume.y >= r.bottom() && !c.title_at(20.0, volume.y + 5.0));
        // A tool draws there, a replay starts there.
        c.set_drawing_tool(Some(ToolKind::Measure));
        assert!(!c.title_at(20.0, 14.0));
        c.set_drawing_tool(None);
        c.set_picking_replay(true);
        assert!(!c.title_at(20.0, 14.0));
        c.set_picking_replay(false);
        assert!(c.title_at(20.0, 14.0));
    }

    /// Indicator values use the same thousands grouping as prices (`46 418.66`), both for
    /// overlays (price format) and for scripts with an explicit precision.
    #[test]
    fn legend_values_group_thousands() {
        let mut c = chart(0);
        let bars: Vec<_> = crate::chart::tests::sample_bars(50)
            .into_iter()
            .map(|mut b| {
                for v in [&mut b.open, &mut b.high, &mut b.low, &mut b.close] {
                    *v *= 500.0;
                }
                b
            })
            .collect();
        c.set_bars(bars);
        c.add_indicator(OVERLAY, BTreeMap::new()).unwrap();
        let fixed = "//@version=6\nindicator(\"F\", precision = 2)\nplot(close * 10)\n";
        c.add_indicator(fixed, BTreeMap::new()).unwrap();
        let legend = c.legend();
        for row in &legend {
            let text = &row.values[0].text;
            assert!(text.contains('\u{2009}'), "{:?} should be grouped", text);
        }
    }

    #[test]
    fn legend_rows_values_and_hit_testing() {
        let mut c = chart(200);
        let a = c.add_indicator(OVERLAY, BTreeMap::new()).unwrap();
        let b = c.add_indicator(PANE, BTreeMap::new()).unwrap();
        let legend = c.legend();
        assert_eq!(legend.len(), 2);
        let (la, lb) = (&legend[0], &legend[1]);
        assert_eq!((la.pane, lb.pane), (0, 1));
        assert_eq!(la.title, "AVG");
        assert_eq!(la.inputs, "5");
        assert_eq!(la.values.len(), 1, "display.none is not in the status line");
        assert_eq!(la.values[0].color, Color::hex(0xFF0000));
        let closes: Vec<f64> = c.bars().iter().map(|b| b.close).collect();
        let sma = candela_ta::sma(&closes, 5);
        assert_eq!(la.values[0].text, c.format_price(sma[199]));
        assert!(la.y > STATUS_ROW_HEIGHT, "below the main status line");
        let pane1 = c.layout().panes[1].rect;
        assert!(lb.y > pane1.y && lb.y < pane1.y + STATUS_ROW_HEIGHT);
        assert_eq!(lb.values[0].text.split('.').nth(1).map(str::len), Some(1));
        assert_eq!(c.indicator_at(la.rect.x + 2.0, la.y), Some(a));
        assert_eq!(c.indicator_at(lb.rect.x + 2.0, lb.y), Some(b));
        assert_eq!(c.indicator_at(700.0, la.y), None);

        // hovering an older bar shows its values
        let x = c.time_to_x(c.bars()[150].time).unwrap();
        c.set_crosshair(x, 100.0);
        assert_eq!(c.legend()[0].values[0].text, c.format_price(sma[150]));

        // hidden: no values
        c.set_indicator_visible(a, false);
        assert!(c.legend()[0].values.is_empty());
        assert!(!c.legend()[0].visible);
    }

    #[test]
    fn volume_line_can_be_hidden_and_removed() {
        let mut c = chart(200);
        c.add_indicator(OVERLAY, BTreeMap::new()).unwrap();
        let v = c.volume_legend().unwrap();
        assert!(v.visible && !v.value.is_empty());
        let below = c.legend()[0].y;
        assert!((below - v.y - STATUS_ROW_HEIGHT).abs() < 1e-9);

        c.set_volume_visible(false);
        let hidden = c.volume_legend().unwrap();
        assert!(!hidden.visible && hidden.value.is_empty());

        c.set_volume_listed(false);
        assert_eq!(c.volume_legend(), None);
        assert_eq!(c.legend()[0].y, v.y, "the next line moves up");
    }

    #[test]
    fn axis_labels_for_latest_values() {
        let mut c = chart(200);
        c.add_indicator(OVERLAY, BTreeMap::new()).unwrap();
        c.add_indicator(PANE, BTreeMap::new()).unwrap();
        let labels = c.indicator_axis_labels();
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0].pane, 0);
        assert_eq!(labels[1].pane, 1);
        assert_eq!(labels[1].color, Color::hex(0x00FF00), "labels are opaque");
        let p1 = c.layout().panes[1].rect;
        assert!(labels[1].y >= p1.y && labels[1].y <= p1.bottom());
    }

    #[test]
    fn pine_colors() {
        assert_eq!(pine_color(0xFF000080).to_rgba8(), [255, 0, 0, 128]);
    }
}
