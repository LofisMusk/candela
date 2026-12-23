//! What the app remembers on this computer, in `~/.config/candela/settings.json`. Never
//! secrets: those belong into the keyring.

use std::path::{Path, PathBuf};
use std::{fs, io};

use candela_model::Symbol;
use gtk::glib;
use serde::{Deserialize, Serialize};

/// What a new user starts with, as in the web app.
const WATCHLIST: [&str; 9] = [
    "BINANCE:BTCUSDT",
    "BINANCE:ETHUSDT",
    "BINANCE:SOLUSDT",
    "BINANCE:XRPUSDT",
    "ALPACA:AAPL",
    "ALPACA:NVDA",
    "ALPACA:MSFT",
    "ALPACA:TSLA",
    "ALPACA:SPY",
];

/// Everything in the file. What is missing or unreadable is at its default, so that older and
/// newer versions can read it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `system`, `light` or `dark`.
    pub theme: String,
    /// The address of the user's server; empty before the first sign-in.
    pub server: String,
    pub symbol: String,
    /// Here until the app uses the server's watchlist.
    pub watchlist: Vec<String>,
    pub timeframe: String,
    pub chart_type: String,
    /// The open panel on the right; empty when closed.
    pub panel: String,
    pub panel_width: f64,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    /// `off`, `weak` or `strong`.
    pub magnet: String,
    pub stay_in_drawing_mode: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            server: String::new(),
            symbol: WATCHLIST[0].into(),
            watchlist: WATCHLIST.map(str::to_owned).to_vec(),
            timeframe: "60".into(),
            chart_type: "candles".into(),
            panel: "watchlist".into(),
            panel_width: 330.0,
            width: 1360,
            height: 860,
            maximized: false,
            magnet: "off".into(),
            stay_in_drawing_mode: false,
        }
    }
}

/// Where the settings are.
pub fn file() -> PathBuf {
    glib::user_config_dir().join("candela/settings.json")
}

impl Settings {
    /// The symbol of the last time.
    #[allow(clippy::expect_used)]
    pub fn symbol_or_default(&self) -> Symbol {
        let symbol = self.symbol.parse();
        symbol.unwrap_or_else(|_| WATCHLIST[0].parse().expect("a constant that is a symbol"))
    }

    /// Reads the file. One that cannot be read is put aside, not overwritten.
    pub fn load(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    eprintln!("settings: {e}");
                }
                return Self::default();
            }
        };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!("settings: {e}, starting with the defaults");
            let _ = fs::rename(path, path.with_extension("json.broken"));
            Self::default()
        })
    }

    /// Writes the file; a crash in between leaves the old one.
    pub fn save(&self, path: &Path) {
        let write = || -> io::Result<()> {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            let new = path.with_extension("json.new");
            fs::write(&new, serde_json::to_vec_pretty(self)?)?;
            fs::rename(new, path)
        };
        if let Err(e) = write() {
            eprintln!("settings: cannot save: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn survives_a_restart_an_old_file_and_a_broken_one() {
        let dir = std::env::temp_dir().join(format!("candela-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());

        let changed = Settings {
            chart_type: "renko".into(),
            panel: String::new(),
            ..Settings::default()
        };
        changed.save(&path);
        assert_eq!(Settings::load(&path), changed);

        fs::write(&path, r#"{ "theme": "dark", "from_the_future": 1 }"#).unwrap();
        let old = Settings::load(&path);
        assert_eq!((old.theme.as_str(), old.width), ("dark", 1360));

        fs::write(&path, "{").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        assert!(path.with_extension("json.broken").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
