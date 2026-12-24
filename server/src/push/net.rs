//! Outgoing requests to push endpoints that users registered.
//!
//! An endpoint is a URL a client sends us, and the server POSTs to it, so it
//! must not reach into the server's own network (SSRF): only `https` URLs on
//! public addresses are used. Host names are checked again when they are
//! resolved ([`PublicResolver`]), so a name pointing at a private address is
//! refused too, and redirects are never followed. The hosts of the configured
//! ntfy server are exempt: a self-hosted ntfy is a common UnifiedPush
//! distributor and may well live on the local network.
//! `CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS` turns the checks off.

use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::{Host, Url};

/// Longest accepted endpoint URL.
pub const MAX_ENDPOINT_LEN: usize = 2048;
/// Timeout of one delivery attempt.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Which endpoints may be used.
#[derive(Debug, Clone, Default)]
pub struct EndpointPolicy {
    /// Accept private addresses and plain `http` (`CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS`).
    pub allow_private: bool,
    /// Host names exempt from the address check (the ntfy server's).
    pub trusted_hosts: HashSet<String>,
}

impl EndpointPolicy {
    /// Parses and checks an endpoint; the error is a message for the client.
    pub fn check(&self, raw: &str) -> Result<Url, &'static str> {
        if raw.len() > MAX_ENDPOINT_LEN {
            return Err("the endpoint URL is too long");
        }
        let url = Url::parse(raw).map_err(|_| "not a valid URL")?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err("the endpoint URL must not contain credentials");
        }
        let host = url.host().ok_or("the endpoint URL has no host")?;
        let trusted = self.allow_private || self.is_trusted(&host);
        match url.scheme() {
            "https" => {}
            "http" if trusted => {}
            _ => return Err("the endpoint must be an https URL"),
        }
        if !trusted {
            let ip = match host {
                Host::Ipv4(ip) => Some(IpAddr::V4(ip)),
                Host::Ipv6(ip) => Some(IpAddr::V6(ip)),
                Host::Domain(d)
                    if d.eq_ignore_ascii_case("localhost") || d.ends_with(".localhost") =>
                {
                    return Err("the endpoint must be on a public address");
                }
                Host::Domain(_) => None,
            };
            if ip.is_some_and(|ip| !is_public(ip)) {
                return Err("the endpoint must be on a public address");
            }
        }
        Ok(url)
    }

    fn is_trusted(&self, host: &Host<&str>) -> bool {
        self.trusted_hosts
            .contains(&host.to_string().to_ascii_lowercase())
    }

    /// An HTTP client for push endpoints: public addresses only (unless
    /// allowed), no redirects, a request timeout.
    pub fn client(&self) -> reqwest::Result<reqwest::Client> {
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .no_gzip()
            .user_agent(concat!("candela-server/", env!("CARGO_PKG_VERSION")));
        if !self.allow_private {
            builder = builder.dns_resolver(Arc::new(PublicResolver {
                trusted_hosts: self.trusted_hosts.clone(),
            }));
        }
        builder.build()
    }
}

/// Resolves host names, dropping non-public addresses except for trusted hosts.
struct PublicResolver {
    trusted_hosts: HashSet<String>,
}

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_ascii_lowercase();
        let trusted = self.trusted_hosts.contains(&host);
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .filter(|a| trusted || is_public(a.ip()))
                .collect();
            if addrs.is_empty() {
                return Err("the push endpoint does not resolve to a public address".into());
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

/// Whether `ip` is a globally routable unicast address.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_v4(v4);
            }
            let s = v6.segments();
            // Global unicast is 2000::/3; within it, documentation (2001:db8::/32),
            // Teredo (2001::/32) and 6to4 (2002::/16, embeds an IPv4 address).
            (s[0] & 0xe000) == 0x2000
                && !(s[0] == 0x2001 && (s[1] == 0x0db8 || s[1] == 0))
                && s[0] != 0x2002
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || a == 0 // "this network"
        || (a == 100 && (64..128).contains(&b)) // shared address space (CGNAT)
        || (a == 192 && b == 0 && ip.octets()[2] == 0) // IETF protocol assignments
        || (a == 198 && (18..20).contains(&b)) // benchmarking
        || a >= 240) // reserved
}

/// The part of an endpoint that is safe to log: scheme, host and port. The
/// path is a bearer capability (anyone who knows it can push to the device).
pub fn redact(url: &Url) -> String {
    url.origin().ascii_serialization()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn classifies_addresses() {
        for public in [
            "8.8.8.8",
            "142.250.74.10",
            "2a00:1450:4001:82a::200a",
            "2606:4700::1111",
        ] {
            assert!(is_public(ip(public)), "{public}");
        }
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.1",
            "198.18.0.1",
            "::1",
            "::",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
            "2002:a00:1::",
            "2001:db8::1",
            "ff02::1",
        ] {
            assert!(!is_public(ip(private)), "{private}");
        }
    }

    #[test]
    fn checks_endpoints() {
        let policy = EndpointPolicy {
            allow_private: false,
            trusted_hosts: ["ntfy.lan".to_owned()].into(),
        };
        assert!(
            policy
                .check("https://fcm.googleapis.com/fcm/send/abc")
                .is_ok()
        );
        assert!(policy.check("https://[2a00:1450:4001:82a::200a]/x").is_ok());
        assert!(
            policy
                .check("http://fcm.googleapis.com/fcm/send/abc")
                .is_err()
        );
        assert!(policy.check("https://127.0.0.1/x").is_err());
        assert!(policy.check("https://[::1]/x").is_err());
        assert!(policy.check("https://localhost/x").is_err());
        assert!(policy.check("https://169.254.169.254/latest").is_err());
        assert!(policy.check("https://user:pw@push.example.com/x").is_err());
        assert!(policy.check("ftp://push.example.com/x").is_err());
        assert!(policy.check("not a url").is_err());
        assert!(
            policy
                .check(&format!("https://e.com/{}", "a".repeat(2048)))
                .is_err()
        );
        // The configured ntfy server may be private and plain http.
        assert!(policy.check("http://ntfy.lan/upAbC?up=1").is_ok());

        let open = EndpointPolicy {
            allow_private: true,
            ..EndpointPolicy::default()
        };
        assert!(open.check("http://127.0.0.1:8080/push").is_ok());
        assert!(open.check("ftp://127.0.0.1/push").is_err());
    }

    #[test]
    fn redacts_paths() {
        let url = Url::parse("https://push.example.net:444/wpush/v2/secret-token?x=1").unwrap();
        assert_eq!(redact(&url), "https://push.example.net:444");
    }
}
