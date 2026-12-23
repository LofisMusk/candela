//! The address of the user's Candela server.

use std::fmt;
use std::str::FromStr;

use reqwest::Url;

use crate::{Error, Result};

const HINT: &str = "Enter a server address like https://candela.example.org";

/// Base address of a Candela server: scheme, host, port and an optional path
/// prefix, without a trailing slash (`https://candela.example.org`,
/// `http://localhost:8080`, `https://example.com/candela-api`).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ServerUrl(String);

impl ServerUrl {
    /// Reads what the user typed. The rules are those of the web app:
    /// - without a scheme it is `https://`, or `http://` for this computer;
    /// - plain `http://` is refused for other hosts;
    /// - query, fragment, trailing slashes and a pasted `/healthz` or `/api/v1`
    ///   are dropped, a user name or password in the address is refused.
    pub fn parse(input: String) -> Result<Self> {
        let input = input.trim();
        if input.is_empty() {
            return Err(Error::invalid(HINT));
        }
        let has_scheme = input.split_once("://").is_some_and(|(scheme, _)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        });
        let url = if has_scheme {
            Url::parse(input)
        } else {
            Url::parse(&format!("http://{input}")).and_then(|url| {
                if is_local(&url) {
                    Ok(url)
                } else {
                    // Parsed again: a default port depends on the scheme.
                    Url::parse(&format!("https://{input}"))
                }
            })
        }
        .map_err(|_| Error::invalid(HINT))?;

        if !matches!(url.scheme(), "http" | "https") {
            return Err(Error::invalid("The address must start with https://"));
        }
        if url.host_str().is_none_or(str::is_empty) {
            return Err(Error::invalid("The address has no host name"));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(Error::invalid(
                "Leave the user name and password out of the address",
            ));
        }
        if url.scheme() == "http" && !is_local(&url) {
            return Err(Error::invalid(
                "Use https:// (plain http:// only works for localhost)",
            ));
        }
        let path = url.path().trim_end_matches('/');
        let path = path
            .strip_suffix("/healthz")
            .or_else(|| path.strip_suffix("/api/v1"))
            .unwrap_or(path)
            .trim_end_matches('/');
        // The origin of an http(s) URL is `scheme://host[:port]`.
        Ok(Self(format!(
            "{}{path}",
            url.origin().ascii_serialization()
        )))
    }

    /// The normalised address. Also the key under which apps store what
    /// belongs to one server.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Host, port and path, for showing it.
    pub fn label(&self) -> String {
        self.0
            .split_once("://")
            .map_or(self.0.as_str(), |(_, rest)| rest)
            .to_owned()
    }

    /// URL of `segments` below the server; each one is percent-encoded.
    pub(crate) fn join(&self, segments: &[&str]) -> Result<Url> {
        let mut url = Url::parse(&self.0).map_err(|_| Error::invalid(HINT))?;
        url.path_segments_mut()
            .map_err(|()| Error::invalid(HINT))?
            .pop_if_empty()
            .extend(segments);
        Ok(url)
    }

    /// Address of the WebSocket.
    pub(crate) fn websocket(&self) -> Result<String> {
        let url = self.join(&["api", "v1", "ws"])?.to_string();
        // `https` → `wss`, `http` → `ws`.
        Ok(format!("ws{}", url.strip_prefix("http").unwrap_or(&url)))
    }
}

/// Hosts that are this computer, where plain http is safe.
fn is_local(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    host == "localhost"
        || host.ends_with(".localhost")
        || host == "[::1]"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback())
}

impl FromStr for ServerUrl {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s.to_owned())
    }
}

impl fmt::Display for ServerUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for ServerUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ServerUrl({})", self.0)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn normalises_what_people_type() {
        for (input, expected) in [
            ("candela.example.org", "https://candela.example.org"),
            (
                " https://Candela.Example.org/ ",
                "https://candela.example.org",
            ),
            (
                "candela.example.org:8443",
                "https://candela.example.org:8443",
            ),
            (
                "https://candela.example.org:443",
                "https://candela.example.org",
            ),
            ("localhost:8080", "http://localhost:8080"),
            ("http://127.0.0.1:8080/", "http://127.0.0.1:8080"),
            ("[::1]:8080", "http://[::1]:8080"),
            (
                "https://example.com/candela/api/v1/",
                "https://example.com/candela",
            ),
            ("https://example.com/healthz?x=1#y", "https://example.com"),
        ] {
            assert_eq!(
                input.parse::<ServerUrl>().unwrap().as_str(),
                expected,
                "{input}"
            );
        }
    }

    #[test]
    fn refuses_unsafe_or_broken_addresses() {
        for input in [
            "",
            "   ",
            "http://example.com",
            "http://192.168.1.5:8080",
            "http://127.0.0.1.example.com",
            "ftp://example.com",
            "https://user:secret@example.com",
            "https://",
            "not a host",
        ] {
            let err = input.parse::<ServerUrl>().unwrap_err();
            assert!(matches!(err, Error::InvalidArgument { .. }), "{input}");
        }
    }

    #[test]
    fn builds_addresses_below_a_prefix() {
        let server: ServerUrl = "https://example.com/candela".parse().unwrap();
        assert_eq!(
            server.join(&["api", "v1", "a/b?c"]).unwrap().as_str(),
            "https://example.com/candela/api/v1/a%2Fb%3Fc"
        );
        assert_eq!(
            server.websocket().unwrap(),
            "wss://example.com/candela/api/v1/ws"
        );
        assert_eq!(server.label(), "example.com/candela");
        let local: ServerUrl = "localhost:8080".parse().unwrap();
        assert_eq!(local.websocket().unwrap(), "ws://localhost:8080/api/v1/ws");
    }
}
