//! What the web app may ask of the shell (docs/architecture.md, "Desktop apps").
//! It finds the shell through `window.candelaShell` and sends `{ v: 1, type, ... }`.
//!
//! WebKitGTK does not say which frame a script message comes from, and every
//! frame can reach `window.webkit.messageHandlers`. So the user script, which
//! runs in the top frame only, wraps each message with a token of this process:
//! a frame of another origin cannot read the top frame's `candelaShell`, and
//! messages without the token are dropped. The windows never show a page of
//! another origin in the top frame (the navigation policy sends those to the
//! browser), so a message with the token comes from the server's page.

use url::Url;

use crate::server;

/// The name of the script message handler.
pub const HANDLER: &str = "candela";
/// The message format this shell speaks.
pub const VERSION: i64 = 1;
/// Longest path `openWindow` accepts.
const MAX_PATH: usize = 2048;

/// The user script, injected at document start into the top frame. `token` is
/// a random value of this process (letters, digits and `-`; anything else is
/// dropped).
pub fn script(token: &str) -> String {
    let token: String = token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    format!(
        r#"(() => {{
  const handler = window.webkit.messageHandlers.{HANDLER};
  const token = "{token}";
  const post = (message) => handler.postMessage({{ token, message }});
  Object.defineProperty(window, "candelaShell", {{
    value: Object.freeze({{ version: {VERSION}, platform: "linux", post }}),
    configurable: false, enumerable: false, writable: false,
  }});
}})();
"#
    )
}

/// A message the shell acts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// A new window on this page of the server.
    OpenWindow(Url),
    /// A message of this version with a type this shell does not know.
    Unknown(String),
}

/// Reads a script message (its JSON) sent by `candelaShell.post`. `None` for
/// anything without this process's token, of another version, or asking for
/// a page off the server.
pub fn read(json: &str, token: &str, server: &Url) -> Option<Request> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    if token.is_empty() || value.get("token")?.as_str()? != token {
        return None;
    }
    let message = value.get("message")?;
    if message.get("v")?.as_i64()? != VERSION {
        return None;
    }
    match message.get("type")?.as_str()? {
        "openWindow" => {
            page(message.get("path").map(|p| p.as_str()), server).map(Request::OpenWindow)
        }
        other => Some(Request::Unknown(other.to_owned())),
    }
}

/// A path on the server (`/`, `/?layout=x`), taken relative to the server's
/// address, so it already includes the path the server runs under. Nothing
/// else opens. No path at all means the start page; `Some(None)` is a path
/// that is not a string.
pub fn page(path: Option<Option<&str>>, server: &Url) -> Option<Url> {
    let Some(Some(path)) = path else {
        return Some(server.clone());
    };
    if !path.starts_with('/') || path.starts_with("//") || path.chars().count() >= MAX_PATH {
        return None;
    }
    let url = server.join(&path[1..]).ok()?;
    server::is_same_origin(&url, server).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Url {
        server::parse("example.com/candela").unwrap()
    }

    fn open(path: &str) -> Option<String> {
        page(Some(Some(path)), &server()).map(|url| url.to_string())
    }

    #[test]
    fn opens_paths_on_the_server() {
        assert_eq!(open("/").as_deref(), Some("https://example.com/candela/"));
        assert_eq!(
            open("/?layout=abc").as_deref(),
            Some("https://example.com/candela/?layout=abc")
        );
        assert_eq!(
            open("/settings#x").as_deref(),
            Some("https://example.com/candela/settings#x")
        );
        // One backslash is a path on the server, as in a browser.
        assert_eq!(open("/\\x").as_deref(), Some("https://example.com/x"));
        assert_eq!(page(None, &server()), Some(server()));
        assert_eq!(page(Some(None), &server()), Some(server()));
    }

    #[test]
    fn refuses_paths_off_the_server() {
        for path in [
            "",
            "settings",
            "//evil.example/",
            "/\\\\evil.example/",
            "/https://evil.example/",
            "https://evil.example/",
            "/http://example.com/candela/",
            "javascript:alert(1)",
        ] {
            assert_eq!(open(path), None, "{path:?}");
        }
        assert_eq!(
            open(&format!("/{}", "a".repeat(MAX_PATH - 2))).map(|_| ()),
            Some(())
        );
        assert_eq!(open(&format!("/{}", "a".repeat(MAX_PATH - 1))), None);
    }

    #[test]
    fn reads_messages_with_the_token() {
        let read = |json: &str| read(json, "t-1", &server());
        assert_eq!(
            read(r#"{"token":"t-1","message":{"v":1,"type":"openWindow","path":"/?layout=x"}}"#),
            Some(Request::OpenWindow(
                Url::parse("https://example.com/candela/?layout=x").unwrap()
            ))
        );
        assert_eq!(
            read(r#"{"token":"t-1","message":{"v":1,"type":"openWindow"}}"#),
            Some(Request::OpenWindow(server()))
        );
        assert_eq!(
            read(r#"{"token":"t-1","message":{"v":1,"type":"notify"}}"#),
            Some(Request::Unknown("notify".into()))
        );
        for json in [
            r#"{"message":{"v":1,"type":"openWindow","path":"/"}}"#,
            r#"{"token":"t-2","message":{"v":1,"type":"openWindow","path":"/"}}"#,
            r#"{"token":"t-1","message":{"v":2,"type":"openWindow","path":"/"}}"#,
            r#"{"token":"t-1","message":{"v":"1","type":"openWindow","path":"/"}}"#,
            r#"{"token":"t-1","message":{"type":"openWindow","path":"/"}}"#,
            r#"{"token":"t-1","message":{"v":1,"type":"openWindow","path":"//evil.example"}}"#,
            r#"{"token":"t-1","message":{"v":1}}"#,
            r#"{"v":1,"type":"openWindow","path":"/"}"#,
            "null",
            "not json",
        ] {
            assert_eq!(read(json), None, "{json}");
        }
        assert_eq!(
            super::read(
                r#"{"token":"","message":{"v":1,"type":"x"}}"#,
                "",
                &server()
            ),
            None
        );
    }

    #[test]
    fn script_defines_the_shell() {
        let script = script("abc-123\";alert(1)//");
        assert!(script.contains(r#"const token = "abc-123alert1";"#));
        assert!(script.contains(r#"platform: "linux""#));
        assert!(script.contains("version: 1,"));
        assert!(script.contains("window.webkit.messageHandlers.candela"));
    }
}
