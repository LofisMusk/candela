//! Text layout for Pine objects: font sizes, multi-line blocks, word wrapping and placing a
//! block in a rectangle. Sizes are logical px; the renderer draws one text run per line.

use candela_pine::drawing::{HAlign, TextSize, VAlign};

use crate::layout::{Rect, text_width};
use crate::scene::{TextAlign, TextPrim};
use crate::theme::Color;

/// Line height as a multiple of the font size (must match the renderer).
pub(crate) const LINE_HEIGHT: f64 = 1.25;
/// Largest font size `size.auto` grows to inside a box.
const AUTO_MAX: f64 = 40.0;
/// Smallest font size worth drawing.
const MIN_SIZE: f64 = 4.0;

/// Font size of `size.*` (logical px). `size.auto` is `size.normal` where there is
/// nothing to fit (labels, table cells).
pub(crate) fn font_size(size: TextSize) -> f64 {
    match size {
        TextSize::Tiny => 8.0,
        TextSize::Small => 10.0,
        TextSize::Auto | TextSize::Normal => 12.0,
        TextSize::Large => 16.0,
        TextSize::Huge => 22.0,
        TextSize::Points(n) => f64::from(n),
    }
}

/// A laid-out block of text lines.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextBlock {
    /// Lines, top to bottom.
    pub lines: Vec<String>,
    /// Width of each line.
    pub widths: Vec<f64>,
    /// Font size.
    pub size: f64,
    /// Widest line.
    pub width: f64,
    /// All lines.
    pub height: f64,
}

impl TextBlock {
    /// Lays out `text` (`\n` separates lines). With `wrap`, lines longer than it are broken
    /// at spaces (a single word longer than `wrap` stays on its own line).
    pub(crate) fn new(text: &str, size: f64, wrap: Option<f64>) -> Self {
        let mut lines = Vec::new();
        if !text.is_empty() {
            for raw in text.split('\n') {
                match wrap {
                    Some(w) if w > 0.0 && text_width(raw, size) > w => {
                        wrap_line(raw, size, w, &mut lines)
                    }
                    _ => lines.push(raw.to_owned()),
                }
            }
        }
        let widths: Vec<f64> = lines.iter().map(|l| text_width(l, size)).collect();
        let width = widths.iter().copied().fold(0.0, f64::max);
        let height = lines.len() as f64 * size * LINE_HEIGHT;
        Self {
            lines,
            widths,
            size,
            width,
            height,
        }
    }

    /// The largest block (up to [`AUTO_MAX`]) whose text fits `w` x `h`; `None` when even
    /// [`MIN_SIZE`] does not fit. Text widths scale linearly with the font size.
    pub(crate) fn fit(text: &str, w: f64, h: f64, wrap: bool) -> Option<Self> {
        if text.is_empty() || w <= 0.0 || h <= 0.0 {
            return None;
        }
        let mut size = AUTO_MAX;
        // A few rounds: wrapping changes the line count, which changes the height.
        for _ in 0..8 {
            let b = Self::new(text, size, wrap.then_some(w));
            let unit_w = b.width / size;
            let unit_h = b.height / size;
            let fit_w = if unit_w > 0.0 { w / unit_w } else { AUTO_MAX };
            let fit_h = if unit_h > 0.0 { h / unit_h } else { AUTO_MAX };
            let next = fit_w.min(fit_h).min(AUTO_MAX).floor();
            if next >= size {
                return Some(b);
            }
            if next < MIN_SIZE {
                return None;
            }
            size = next;
        }
        let b = Self::new(text, size, wrap.then_some(w));
        (b.width <= w + 0.5 && b.height <= h + 0.5).then_some(b)
    }

    /// Text runs for the block placed inside `area` (logical px) by `h`/`v`, in physical
    /// px (`s` = scale factor), clipped to `clip` (logical).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit(
        &self,
        out: &mut Vec<TextPrim>,
        s: f64,
        area: Rect,
        h: HAlign,
        v: VAlign,
        color: Color,
        clip: Rect,
    ) {
        if self.size < MIN_SIZE || color.a <= 0.0 || clip.w <= 0.0 || clip.h <= 0.0 {
            return;
        }
        let top = match v {
            VAlign::Top => area.y,
            VAlign::Center => area.y + (area.h - self.height) / 2.0,
            VAlign::Bottom => area.bottom() - self.height,
        };
        let (x, align) = match h {
            HAlign::Left => (area.x, TextAlign::Left),
            HAlign::Center => (area.x + area.w / 2.0, TextAlign::Center),
            HAlign::Right => (area.right(), TextAlign::Right),
        };
        let lh = self.size * LINE_HEIGHT;
        let clip_px = [
            (clip.x * s) as f32,
            (clip.y * s) as f32,
            (clip.right() * s) as f32,
            (clip.bottom() * s) as f32,
        ];
        for (k, line) in self.lines.iter().enumerate() {
            let y = top + (k as f64 + 0.5) * lh;
            if line.trim().is_empty() || y + lh / 2.0 < clip.y || y - lh / 2.0 > clip.bottom() {
                continue;
            }
            out.push(TextPrim {
                text: line.clone(),
                x: (x * s) as f32,
                y: (y * s) as f32,
                size: (self.size * s) as f32,
                color,
                align,
                clip: Some(clip_px),
            });
        }
    }
}

/// Greedy word wrap of one line.
fn wrap_line(line: &str, size: f64, w: f64, out: &mut Vec<String>) {
    let mut cur = String::new();
    for word in line.split(' ') {
        let candidate = if cur.is_empty() {
            word.to_owned()
        } else {
            format!("{cur} {word}")
        };
        if !cur.is_empty() && text_width(&candidate, size) > w {
            out.push(std::mem::take(&mut cur));
            cur = word.to_owned();
        } else {
            cur = candidate;
        }
    }
    out.push(cur);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_split_lines_and_measure() {
        let b = TextBlock::new("ab\nabcd", 12.0, None);
        assert_eq!(b.lines, ["ab", "abcd"]);
        assert_eq!(b.width, text_width("abcd", 12.0));
        assert_eq!(b.height, 2.0 * 12.0 * LINE_HEIGHT);
        assert!(TextBlock::new("", 12.0, None).lines.is_empty());
    }

    #[test]
    fn wrapping_breaks_at_spaces() {
        let w = text_width("aa aa", 12.0) + 1.0;
        let b = TextBlock::new("aa aa aa aa a", 12.0, Some(w));
        assert_eq!(b.lines, ["aa aa", "aa aa", "a"]);
        // a long word stays whole
        let b = TextBlock::new("abcdefghijkl", 12.0, Some(5.0));
        assert_eq!(b.lines, ["abcdefghijkl"]);
    }

    #[test]
    fn auto_size_fits_the_box() {
        let b = TextBlock::fit("Hello", 100.0, 20.0, false).unwrap();
        assert!(b.width <= 100.0 && b.height <= 20.0);
        assert!(b.size >= 12.0, "{}", b.size);
        assert!(TextBlock::fit("Hello", 2.0, 2.0, false).is_none());
        let big = TextBlock::fit("x", 1000.0, 1000.0, false).unwrap();
        assert_eq!(big.size, AUTO_MAX);
    }
}
