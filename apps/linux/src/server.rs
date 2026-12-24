//! The Candela server whose web app the windows show, as people type it. The
//! same rules as the Mac app's `ServerAddress.swift`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use url::Url;

/// What the dialog offers on the first start.
pub const DEFAULT_SERVER: &str = "candelatrade.online";

/// The file in the app's config folder (`~/.config/candela`) with the server
/// picked last.
const FILE: &str = "server";

/// `host`, `host:port` or a whole address; `https`, or plain `http` for this
/// computer only. A pasted `/healthz` or `/api/v1` is dropped, a path under
/// which the server runs is kept. Always ends in `/`. Addresses with spaces or
/// credentials are refused.
pub fn parse(text: &str) -> Option<Url> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return None;
    }
    let text = if text.contains("://") {
        text.to_owned()
    } else {
        let authority = text.split('/').next().unwrap_or(text);
        let scheme = if is_local(&host_of(authority)) {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{text}")
    };
    let mut url = Url::parse(&text).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let scheme = url.scheme();
    if host.is_empty()
        || !(scheme == "https" || (scheme == "http" && is_local(&host)))
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let mut path = url.path().trim_end_matches('/').to_owned();
    for suffix in ["/healthz", "/api/v1"] {
        if let Some(rest) = path.strip_suffix(suffix) {
            path = rest.to_owned();
        }
    }
    let mut path = path.trim_end_matches('/').to_owned();
    path.push('/');
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    Some(url)
}

/// What to show in the field for a saved server: the host, with the scheme only
/// when it is not `https`.
pub fn display(url: &Url) -> String {
    let text = url.as_str();
    text.strip_prefix("https://")
        .unwrap_or(text)
        .trim_end_matches('/')
        .to_owned()
}

/// Whether `uri` is on the server's origin (scheme, host and port).
pub fn same_origin(uri: &str, server: &Url) -> bool {
    Url::parse(uri).is_ok_and(|url| is_same_origin(&url, server))
}

/// [`same_origin`] for a parsed address.
pub fn is_same_origin(url: &Url, server: &Url) -> bool {
    let origin = url.origin();
    origin.is_tuple() && origin == server.origin()
}

/// `localhost`, `*.localhost` and the loopback addresses: the hosts that may be
/// reached over plain `http`.
pub fn is_local(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    ["localhost", "127.0.0.1", "::1", "[::1]"].contains(&host.as_str())
        || host.ends_with(".localhost")
}

fn host_of(authority: &str) -> String {
    if authority.starts_with('[') {
        let inside: String = authority.chars().take_while(|&c| c != ']').collect();
        return inside + "]";
    }
    authority.chars().take_while(|&c| c != ':').collect()
}

/// `GET <server>/healthz`, which a Candela server answers with `{"status":"ok"}`.
pub fn health_url(server: &Url) -> Option<Url> {
    server.join("healthz").ok()
}

/// Whether the body of a `200` answer of [`health_url`] is a Candela server's.
pub fn is_healthy(body: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|value| value.get("status").and_then(|s| s.as_str()) == Some("ok"))
}

/// The server picked last, kept in `config_dir`.
pub fn load(config_dir: &Path) -> Option<Url> {
    parse(&fs::read_to_string(config_dir.join(FILE)).ok()?)
}

/// Keeps `server` in `config_dir` for the next start.
pub fn save(config_dir: &Path, server: &Url) -> io::Result<()> {
    fs::create_dir_all(config_dir)?;
    // Written next to it and renamed, so a crash leaves the old one.
    let temp: PathBuf = config_dir.join(format!("{FILE}.new"));
    fs::write(&temp, format!("{server}\n"))?;
    fs::rename(&temp, config_dir.join(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Option<String> {
        parse(text).map(|url| url.to_string())
    }

    #[test]
    fn reads_what_people_type() {
        for (typed, expected) in [
            ("candelatrade.online", "https://candelatrade.online/"),
            ("  CandelaTrade.Online/ ", "https://candelatrade.online/"),
            (
                "https://candelatrade.online/healthz",
                "https://candelatrade.online/",
            ),
            (
                "https://candelatrade.online/api/v1/",
                "https://candelatrade.online/",
            ),
            (
                "example.com:8443/candela",
                "https://example.com:8443/candela/",
            ),
            ("localhost:8080", "http://localhost:8080/"),
            ("127.0.0.1:8080/healthz", "http://127.0.0.1:8080/"),
            ("http://app.localhost:3000", "http://app.localhost:3000/"),
            ("https://localhost:8443", "https://localhost:8443/"),
            (
                "https://candelatrade.online/?x=1#y",
                "https://candelatrade.online/",
            ),
            ("[::1]:8080", "http://[::1]:8080/"),
        ] {
            assert_eq!(parsed(typed).as_deref(), Some(expected), "{typed:?}");
        }
    }

    #[test]
    fn refuses_the_rest() {
        for typed in [
            "",
            "   ",
            "http://candelatrade.online",
            "ftp://candelatrade.online",
            "https://user:pw@candelatrade.online",
            "https://user@candelatrade.online",
            "candela trade.online",
            "https://",
        ] {
            assert_eq!(parsed(typed), None, "{typed:?}");
        }
    }

    #[test]
    fn shows_the_host_and_compares_origins() {
        let server = parse("candelatrade.online").unwrap();
        assert_eq!(display(&server), "candelatrade.online");
        let local = parse("localhost:8080").unwrap();
        assert_eq!(display(&local), "http://localhost:8080");
        let prefixed = parse("example.com/candela").unwrap();
        assert_eq!(display(&prefixed), "example.com/candela");

        assert!(same_origin("https://candelatrade.online/settings", &server));
        assert!(same_origin("https://CANDELATRADE.online:443/", &server));
        assert!(!same_origin("http://candelatrade.online/", &server));
        assert!(!same_origin("https://candelatrade.online:8443/", &server));
        assert!(!same_origin("https://evil.candelatrade.online/", &server));
        assert!(!same_origin("https://api.elbstream.com/logos", &server));
        assert!(!same_origin("about:blank", &server));
        assert!(!same_origin("", &server));
    }

    #[test]
    fn checks_the_health_answer() {
        let server = parse("example.com/candela").unwrap();
        assert_eq!(
            health_url(&server).unwrap().as_str(),
            "https://example.com/candela/healthz"
        );
        assert!(is_healthy(br#"{"status":"ok"}"#));
        assert!(is_healthy(br#"{"status":"ok","version":"0.1.0"}"#));
        assert!(!is_healthy(br#"{"status":"down"}"#));
        assert!(!is_healthy(b"ok"));
        assert!(!is_healthy(b"<html></html>"));
    }

    #[test]
    fn keeps_the_server() {
        let dir = std::env::temp_dir().join(format!("candela-linux-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(load(&dir), None);
        let server = parse("localhost:8080/candela").unwrap();
        save(&dir, &server).unwrap();
        assert_eq!(load(&dir), Some(server));
        fs::write(dir.join(FILE), "not a server\n").unwrap();
        assert_eq!(load(&dir), None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
