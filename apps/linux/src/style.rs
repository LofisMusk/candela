//! Colours and shapes of docs/design.md over libadwaita's stylesheet, light and dark.

use candela_chart::ThemeKind;
use gtk::gdk;
use serde_json::Value;

const TOKENS: &str = include_str!("../../../docs/design-tokens.json");

/// Libadwaita's named colours and the token each one gets. The last ones are our own.
const COLORS: &[(&str, &str)] = &[
    ("window_bg_color", "bg.panel"),
    ("window_fg_color", "text.primary"),
    ("view_bg_color", "bg.panel"),
    ("view_fg_color", "text.primary"),
    ("headerbar_bg_color", "bg.toolbar"),
    ("headerbar_fg_color", "text.primary"),
    ("headerbar_backdrop_color", "bg.toolbar"),
    ("headerbar_shade_color", "border"),
    ("sidebar_bg_color", "bg.panel"),
    ("sidebar_fg_color", "text.primary"),
    ("sidebar_backdrop_color", "bg.panel"),
    ("sidebar_border_color", "border"),
    ("popover_bg_color", "bg.panel"),
    ("popover_fg_color", "text.primary"),
    ("dialog_bg_color", "bg.panel"),
    ("dialog_fg_color", "text.primary"),
    ("card_bg_color", "bg.panel"),
    ("card_fg_color", "text.primary"),
    ("accent_bg_color", "accent"),
    ("accent_color", "accent"),
    ("candela_border", "border"),
    ("candela_hover", "bg.hover"),
    ("candela_secondary", "text.secondary"),
    ("candela_up", "up"),
    ("candela_down", "down"),
];

const RULES: &str = include_str!("style.css");

/// The stylesheet for `kind`.
fn css(kind: ThemeKind) -> String {
    let theme = match kind {
        ThemeKind::Dark => "dark",
        ThemeKind::Light => "light",
    };
    let tokens: Value = serde_json::from_str(TOKENS).unwrap_or_default();
    let mut out = String::new();
    for (name, token) in COLORS {
        if let Some(color) = tokens["color"][token][theme].as_str() {
            out += &format!("@define-color {name} {color};\n");
        }
    }
    out + RULES
}

/// Follows the light or dark style of the app from now on.
pub fn install(display: &gdk::Display) {
    let provider = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(
        display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let load = move |style: &adw::StyleManager| provider.load_from_string(&css(kind(style)));
    let style = adw::StyleManager::default();
    load(&style);
    style.connect_dark_notify(load);
}

/// The chart theme that belongs to the app's style.
pub fn kind(style: &adw::StyleManager) -> ThemeKind {
    if style.is_dark() {
        ThemeKind::Dark
    } else {
        ThemeKind::Light
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_colour_has_a_token() {
        for kind in [ThemeKind::Dark, ThemeKind::Light] {
            assert_eq!(css(kind).matches("@define-color").count(), COLORS.len());
        }
        assert!(css(ThemeKind::Light).contains("@define-color candela_down #F23645;"));
    }
}
