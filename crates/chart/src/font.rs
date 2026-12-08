//! The chart's font and its text metrics.
//!
//! The chart draws with Inter Regular (SIL Open Font License 1.1, see
//! `fonts/Inter-LICENSE.txt`), embedded so native and web builds look the same; wasm has
//! no system fonts. Inter is proportional, so the renderer turns on the OpenType `tnum`
//! feature: digits share one width and prices on the axes do not jitter as they change.
//!
//! [`text_width`] measures with the font's own advance widths, using the tabular digit
//! width for `0`–`9`, so the GPU-free layout code (axis width, label collision, status
//! line placement) matches what the renderer draws. Kerning is ignored; it moves labels
//! by a fraction of a pixel.

use std::sync::OnceLock;

/// Inter Regular, embedded.
pub(crate) const FONT_DATA: &[u8] = include_bytes!("../fonts/Inter-Regular.ttf");

/// Family name of [`FONT_DATA`].
pub const FONT_FAMILY: &str = "Inter";

/// Advance of a character missing from the font, as a fraction of the font size.
const FALLBACK_ADVANCE_EM: f64 = 0.6;

struct FontMetrics {
    face: Option<ttf_parser::Face<'static>>,
    units_per_em: f64,
    /// Width of a tabular figure, in font units.
    tabular_digit: f64,
}

fn metrics() -> &'static FontMetrics {
    static METRICS: OnceLock<FontMetrics> = OnceLock::new();
    METRICS.get_or_init(|| {
        let Ok(face) = ttf_parser::Face::parse(FONT_DATA, 0) else {
            // The embedded file is fixed at compile time and covered by tests; keep the
            // chart usable with estimated widths if it ever fails to parse.
            return FontMetrics {
                face: None,
                units_per_em: 1.0,
                tabular_digit: FALLBACK_ADVANCE_EM,
            };
        };
        let advance = |id: Option<ttf_parser::GlyphId>| {
            id.and_then(|g| face.glyph_hor_advance(g)).map(f64::from)
        };
        // Tabular figures are named `zero.tf` in Inter; otherwise use the widest default
        // digit, which is what `tnum` lines up to in most fonts.
        let tabular_digit = advance(face.glyph_index_by_name("zero.tf")).unwrap_or_else(|| {
            ('0'..='9')
                .filter_map(|c| advance(face.glyph_index(c)))
                .fold(0.0, f64::max)
        });
        FontMetrics {
            units_per_em: f64::from(face.units_per_em()),
            tabular_digit,
            face: Some(face),
        }
    })
}

/// Width of `text` drawn at `font_size`, in logical pixels.
pub fn text_width(text: &str, font_size: f64) -> f64 {
    let m = metrics();
    let Some(face) = &m.face else {
        return text.chars().count() as f64 * font_size * FALLBACK_ADVANCE_EM;
    };
    let units: f64 = text
        .chars()
        .map(|c| {
            if c.is_ascii_digit() {
                m.tabular_digit
            } else {
                face.glyph_index(c)
                    .and_then(|g| face.glyph_hor_advance(g))
                    .map_or(FALLBACK_ADVANCE_EM * m.units_per_em, f64::from)
            }
        })
        .sum();
    units / m.units_per_em * font_size
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_font_parses() {
        let face = ttf_parser::Face::parse(FONT_DATA, 0).expect("Inter parses");
        assert!(face.glyph_index('A').is_some());
        assert!(metrics().face.is_some());
    }

    #[test]
    fn digits_are_tabular() {
        let w = |s: &str| text_width(s, 12.0);
        assert_eq!(w("1111.11"), w("0000.00"));
        assert_eq!(w("97412.30"), w("11111.11"));
        assert!(w("1") > 0.0);
    }

    #[test]
    fn letters_are_proportional() {
        assert!(text_width("W", 12.0) > text_width("i", 12.0));
    }

    #[test]
    fn width_scales_with_size() {
        let a = text_width("BTCUSDT · 1D", 12.0);
        let b = text_width("BTCUSDT · 1D", 24.0);
        assert!((b - 2.0 * a).abs() < 1e-9);
    }

    #[test]
    fn plausible_widths() {
        // A digit in Inter is a bit over half an em.
        let digit = text_width("0", 10.0);
        assert!((5.0..7.0).contains(&digit), "digit width {digit}");
        // Characters the chart uses (thin space, minus, middle dot) are in the font.
        let face = metrics().face.as_ref().expect("font");
        for c in ['\u{2009}', '\u{2212}', '\u{00B7}', '%'] {
            assert!(face.glyph_index(c).is_some(), "missing {c:?}");
        }
    }
}
