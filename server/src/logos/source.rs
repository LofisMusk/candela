//! The two logo services and everything that keeps them polite and harmless.
//!
//! * **web3icons** (coins; MIT): the npm package at a pinned version, on
//!   jsDelivr, no key. Each file is a JavaScript module holding one SVG string;
//!   it is cut out as text (nothing runs it) and rasterised here, so no SVG
//!   ever reaches a client.
//! * **logo.dev** (companies, and coins web3icons lacks): JSON with a
//!   short-lived download URL, metered in credits, only with an operator key.
//!
//! Hosts come from [`LogoSettings`], redirects are never followed, bodies are
//! cut off at [`MAX_BODY`], images are recognised by their bytes. The key and
//! the signed download URLs are credentials: errors are logged without URLs.

use std::{
    sync::{Mutex, PoisonError},
    time::Duration,
};

use axum::body::Bytes;
use reqwest::{
    StatusCode,
    header::{HeaderMap, RETRY_AFTER},
    redirect,
};
use serde::Deserialize;
use tokio::{sync::Semaphore, time::Instant};
use url::Url;

use super::Asset;
use crate::{
    config::LogoSettings,
    journal::storage::{ImageType, sniff},
};

/// Largest answer read from a service. Logos are a few KB; a larger one counts
/// as missing.
const MAX_BODY: usize = 256 * 1024;
/// Width and height of the stored image, enough for a 40 px badge at 3x.
const SIZE: u32 = 128;
/// Longest wait for a turn before a request is refused as busy.
const MAX_QUEUE: Duration = Duration::from_secs(10);
/// How long an asset is left alone after a failure of its own.
const RETRY_ASSET: Duration = Duration::from_secs(300);

/// Coins web3icons files under their network, not as a token.
const NETWORK_ICONS: &[(&str, &str)] = &[
    ("AME", "ame-chain"),
    ("ANM", "animica"),
    ("CC", "canton"),
    ("CRAB", "crab"),
    ("FTN", "bahamut"),
    ("GUN", "gunz"),
    ("HYPE", "hyper-evm"),
    ("INJ", "injective"),
    ("JURIS", "juris"),
    ("L1", "genesis-l1"),
    ("MINIMA", "minima"),
    ("MON", "monad"),
    ("PLS", "pulsechain"),
    ("PLUME", "plume"),
    ("SIS", "symbiosis"),
    ("TON", "ton"),
    ("UPTICK", "uptick"),
    ("XPL", "plasma"),
];
/// Coins traded under a newer ticker than their icon.
const RENAMED: &[(&str, &str)] = &[("RENDER", "RNDR")];

/// What a service said about an asset.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// PNG or JPEG bytes.
    Found(Bytes),
    /// The service has no usable logo.
    Missing,
    /// No answer now. With a delay: do not ask for this asset again before.
    Later(Option<Duration>),
}

pub struct Sources {
    http: reqwest::Client,
    settings: LogoSettings,
    web3icons: Service,
    logo_dev: Service,
}

impl Sources {
    pub fn new(settings: LogoSettings) -> reqwest::Result<Self> {
        let https_only = [
            &settings.web3icons_url,
            &settings.logo_dev_url,
            &settings.logo_dev_images_url,
        ]
        .iter()
        .all(|u| u.scheme() == "https");
        let http = reqwest::Client::builder()
            .user_agent(concat!("candela-server/", env!("CARGO_PKG_VERSION")))
            .redirect(redirect::Policy::none())
            .https_only(https_only)
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(8))
            .no_gzip()
            .build()?;
        Ok(Self {
            http,
            settings,
            // jsDelivr has no request limit; stay modest anyway.
            web3icons: Service::new("web3icons", 40, Duration::from_millis(100), 4, false),
            // 100 requests a minute and 5 at once are allowed.
            logo_dev: Service::new("logo.dev", 10, Duration::from_millis(700), 3, true),
        })
    }

    /// Whether the metered service can be asked at all.
    pub fn has_key(&self) -> bool {
        self.settings.logo_dev_secret_key.is_some()
    }

    /// A coin's icon from web3icons.
    pub async fn free(&self, code: &str) -> Answer {
        let Ok(url) = self.settings.web3icons_url.join(&icon_path(code)) else {
            return Answer::Missing;
        };
        let reply = match self.get(&self.web3icons, url, None).await {
            Ok(reply) => reply,
            Err(answer) => return answer,
        };
        match reply.status {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Answer::Missing,
            _ => return self.web3icons.refused(&reply),
        }
        let Some(svg) = reply.body.as_deref().and_then(svg_of_module) else {
            return Answer::Missing;
        };
        match tokio::task::spawn_blocking(move || rasterise(&svg)).await {
            Ok(Some(png)) => Answer::Found(png),
            Ok(None) => Answer::Missing,
            Err(err) => {
                tracing::warn!(coin = code, %err, "rendering a logo failed");
                Answer::Missing
            }
        }
    }

    /// A logo from logo.dev. Costs credits when the brand is known.
    pub async fn metered(&self, asset: &Asset) -> Answer {
        let Some(key) = &self.settings.logo_dev_secret_key else {
            return Answer::Missing;
        };
        let names = match asset {
            Asset::Crypto(code) => vec![("crypto", code.clone())],
            // Share classes are written BRK-B or BRK.B; asking for an unknown
            // one is free.
            Asset::Stock(ticker) => match asset.share_class() {
                Some((head, class)) => vec![
                    ("ticker", format!("{head}-{class}")),
                    ("ticker", ticker.clone()),
                ],
                None => vec![("ticker", ticker.clone())],
            },
        };
        for (param, name) in names {
            match self.brand(key, param, &name).await {
                Answer::Missing => {}
                answer => return answer,
            }
        }
        Answer::Missing
    }

    async fn brand(&self, key: &str, param: &str, name: &str) -> Answer {
        let service = &self.logo_dev;
        let Ok(mut url) = self.settings.logo_dev_url.join("v2/brands/logo") else {
            return Answer::Missing;
        };
        url.query_pairs_mut().append_pair(param, name);
        let reply = match self.get(service, url, Some(key)).await {
            Ok(reply) => reply,
            Err(answer) => return answer,
        };
        match reply.status {
            StatusCode::OK => {}
            // Known but not indexed yet: worth asking again soon.
            StatusCode::ACCEPTED => {
                let wait = delay(&reply.headers).unwrap_or(Duration::from_secs(30));
                return Answer::Later(Some(
                    wait.clamp(Duration::from_secs(15), Duration::from_secs(300)),
                ));
            }
            StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST => return Answer::Missing,
            _ => return service.refused(&reply),
        }
        let download = reply
            .body
            .and_then(|b| serde_json::from_slice::<BrandLogo>(&b).ok())
            .and_then(|b| Url::parse(&b.data.url).ok())
            .filter(|u| u.origin() == self.settings.logo_dev_images_url.origin());
        let Some(mut download) = download else {
            tracing::warn!("logo.dev answered without a usable download address");
            return Answer::Later(Some(RETRY_ASSET));
        };
        // JPEG is opaque: readable on a light and a dark background.
        download
            .query_pairs_mut()
            .append_pair("size", &SIZE.to_string())
            .append_pair("format", "jpg");
        // Signed address: works without the key, so the key stays with the API.
        let reply = match self.get(service, download, None).await {
            Ok(reply) => reply,
            Err(answer) => return answer,
        };
        let image = reply
            .body
            .filter(|b| reply.status == StatusCode::OK && is_logo(b));
        match image {
            Some(image) => Answer::Found(image),
            None => {
                tracing::warn!(status = %reply.status, "a logo.dev download is not an image");
                Answer::Later(Some(RETRY_ASSET))
            }
        }
    }

    async fn get(&self, service: &Service, url: Url, key: Option<&str>) -> Result<Reply, Answer> {
        let Some(_slot) = service.turn().await else {
            return Err(Answer::Later(None));
        };
        let mut request = self.http.get(url);
        if let Some(key) = key {
            request = request.bearer_auth(key);
        }
        match read(request).await {
            Ok(reply) => Ok(reply),
            Err(err) => {
                // One failure pauses the service: a server without internet
                // answers with letters at once instead of after a timeout each.
                let err = err.without_url();
                tracing::warn!(service = service.name, %err, "logo service unreachable");
                service.pause(Duration::from_secs(60));
                Err(Answer::Later(None))
            }
        }
    }
}

#[derive(Deserialize)]
struct BrandLogo {
    data: Download,
}

#[derive(Deserialize)]
struct Download {
    url: String,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    /// `None`: larger than [`MAX_BODY`].
    body: Option<Bytes>,
}

async fn read(request: reqwest::RequestBuilder) -> reqwest::Result<Reply> {
    let mut response = request.send().await?;
    let (status, headers) = (response.status(), response.headers().clone());
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > MAX_BODY {
            return Ok(Reply {
                status,
                headers,
                body: None,
            });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Reply {
        status,
        headers,
        body: Some(body.into()),
    })
}

/// Requests to one service: rate, parallelism and pauses.
struct Service {
    name: &'static str,
    /// Whether requests carry a key, so a refusal concerns all of them.
    keyed: bool,
    slots: Semaphore,
    pace: Mutex<Pace>,
}

impl Service {
    fn new(
        name: &'static str,
        burst: u32,
        interval: Duration,
        parallel: usize,
        keyed: bool,
    ) -> Self {
        Self {
            name,
            keyed,
            slots: Semaphore::new(parallel),
            pace: Mutex::new(Pace {
                burst: interval * burst.saturating_sub(1),
                interval,
                next: None,
                paused_until: None,
            }),
        }
    }

    fn pace(&self) -> std::sync::MutexGuard<'_, Pace> {
        self.pace.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for a turn. `None`: paused, or too many are waiting.
    async fn turn(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        let wait = self.pace().reserve(Instant::now())?;
        tokio::time::sleep(wait).await;
        let slot = tokio::time::timeout(MAX_QUEUE, self.slots.acquire())
            .await
            .ok()?
            .ok()?;
        // The service may have failed for someone else in the meantime.
        (!self.pace().paused(Instant::now())).then_some(slot)
    }

    fn pause(&self, time: Duration) {
        self.pace().paused_until = Some(Instant::now() + time);
    }

    /// Handles a status that is not an answer about the asset.
    fn refused(&self, reply: &Reply) -> Answer {
        let status = reply.status;
        let pause = match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if self.keyed => {
                tracing::error!(service = self.name, %status, "logo service refused access; check its key");
                Duration::from_secs(3600)
            }
            StatusCode::PAYMENT_REQUIRED => {
                tracing::warn!(service = self.name, "logo credits are used up");
                Duration::from_secs(6 * 3600)
            }
            StatusCode::TOO_MANY_REQUESTS => delay(&reply.headers)
                .unwrap_or(Duration::from_secs(60))
                .clamp(Duration::from_secs(1), Duration::from_secs(300)),
            s if s.is_server_error() => Duration::from_secs(60),
            // Includes redirects, which are not followed.
            _ => {
                tracing::warn!(service = self.name, %status, "unexpected answer from a logo service");
                return Answer::Later(Some(RETRY_ASSET));
            }
        };
        self.pause(pause);
        Answer::Later(None)
    }
}

/// Generic cell rate: a burst, then one request per interval.
struct Pace {
    burst: Duration,
    interval: Duration,
    /// When the next request would be on schedule.
    next: Option<Instant>,
    paused_until: Option<Instant>,
}

impl Pace {
    fn paused(&self, now: Instant) -> bool {
        self.paused_until.is_some_and(|t| now < t)
    }

    /// Books a request and returns how long it has to wait.
    fn reserve(&mut self, now: Instant) -> Option<Duration> {
        if self.paused(now) {
            return None;
        }
        let next = self.next.map_or(now, |t| t.max(now));
        let wait = (next - now).saturating_sub(self.burst);
        if wait > MAX_QUEUE {
            return None;
        }
        self.next = Some(next + self.interval);
        Some(wait)
    }
}

/// Seconds from `Retry-After` or `RateLimit-Reset`.
fn delay(headers: &HeaderMap) -> Option<Duration> {
    [RETRY_AFTER.as_str(), "ratelimit-reset"]
        .iter()
        .find_map(|name| headers.get(*name)?.to_str().ok()?.trim().parse().ok())
        .map(Duration::from_secs)
}

fn icon_path(code: &str) -> String {
    let find = |table: &[(&str, &'static str)]| {
        table
            .iter()
            .find(|(coin, _)| *coin == code)
            .map(|(_, name)| *name)
    };
    match find(NETWORK_ICONS) {
        Some(network) => format!("networks/background/{network}.svg.js"),
        None => format!("tokens/background/{}.svg.js", find(RENAMED).unwrap_or(code)),
    }
}

fn is_logo(bytes: &[u8]) -> bool {
    matches!(sniff(bytes), Some(ImageType::Png | ImageType::Jpeg))
}

/// The SVG in a web3icons module: `var BTC = '<svg …>\n</svg>\n'; export …`.
fn svg_of_module(module: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(module).ok()?;
    let text = &text[text.find("<svg")?..];
    let text = &text[..text.rfind("</svg>")? + "</svg>".len()];
    let mut svg = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        svg.push(match c {
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                c @ ('\\' | '\'' | '"' | '`') => c,
                _ => return None,
            },
            c => c,
        });
    }
    Some(svg)
}

/// Draws an SVG as a [`SIZE`]² PNG. Scripts do not exist for the renderer, and
/// linked images (files, addresses, data URLs) are ignored.
fn rasterise(svg: &str) -> Option<Bytes> {
    use resvg::{
        tiny_skia::{Pixmap, Transform},
        usvg::{ImageHrefResolver, Options, Resolvers, Tree},
    };

    if svg.contains("<!ENTITY") {
        return None;
    }
    let options = Options {
        max_depth: 64,
        ..Options::default()
    };
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let tree = Tree::from_str(svg, &options, &resolvers).ok()?;
    let side = SIZE as f32;
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = side / width.max(height);
    let transform = Transform::from_scale(scale, scale)
        .post_translate((side - width * scale) / 2.0, (side - height * scale) / 2.0);
    let mut pixmap = Pixmap::new(SIZE, SIZE)?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    // Nothing drawn (e.g. only a linked image): a letter says more.
    if pixmap.data().iter().all(|b| *b == 0) {
        return None;
    }
    pixmap.encode_png().ok().map(Bytes::from)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_paced_after_the_burst() {
        let service = Service::new("test", 3, Duration::from_secs(4), 1, true);
        let now = Instant::now();
        let mut pace = service.pace();
        let waits: Vec<_> = (0..6)
            .map(|_| pace.reserve(now).map(|d| d.as_secs()))
            .collect();
        // Three at once, then one every 4 s, and nobody waits over 10 s.
        assert_eq!(waits, [Some(0), Some(0), Some(0), Some(4), Some(8), None]);
        // The burst is available again after a quiet time.
        let later = now + Duration::from_secs(60);
        assert_eq!(pace.reserve(later), Some(Duration::ZERO));
    }

    #[test]
    fn a_pause_refuses_until_it_ends() {
        let service = Service::new("test", 3, Duration::from_secs(1), 1, true);
        service.pause(Duration::from_secs(60));
        let now = Instant::now();
        let mut pace = service.pace();
        assert_eq!(pace.reserve(now), None);
        assert!(pace.reserve(now + Duration::from_secs(61)).is_some());
    }

    #[test]
    fn statuses_pause_the_service_for_a_sensible_time() {
        for (status, retry_after, seconds) in [
            (401, None, Some(3600)),
            (402, None, Some(6 * 3600)),
            (429, Some("7"), Some(7)),
            (429, Some("999999"), Some(300)),
            (429, Some("tomorrow"), Some(60)),
            (503, None, Some(60)),
            (302, None, None),
        ] {
            let service = Service::new("test", 1, Duration::from_secs(1), 1, true);
            let mut headers = HeaderMap::new();
            if let Some(v) = retry_after {
                headers.insert(RETRY_AFTER, v.parse().unwrap());
            }
            let before = Instant::now();
            let answer = service.refused(&Reply {
                status: StatusCode::from_u16(status).unwrap(),
                headers,
                body: None,
            });
            let paused = service.pace().paused_until.map(|t| (t - before).as_secs());
            assert_eq!(paused, seconds, "{status}");
            let expected = seconds.map_or(Some(RETRY_ASSET), |_| None);
            assert_eq!(answer, Answer::Later(expected), "{status}");
        }
    }

    /// jsDelivr may refuse one file; that says nothing about the others.
    #[test]
    fn without_a_key_a_refusal_concerns_one_file() {
        let service = Service::new("test", 1, Duration::from_secs(1), 1, false);
        let answer = service.refused(&Reply {
            status: StatusCode::FORBIDDEN,
            headers: HeaderMap::new(),
            body: None,
        });
        assert_eq!(answer, Answer::Later(Some(RETRY_ASSET)));
        assert!(!service.pace().paused(Instant::now()));
    }

    #[test]
    fn svg_is_cut_out_of_the_module() {
        let module = br#"var A =
  '<svg id="a">\n  <g/>\'\n</svg>\n'

export { A as default }
//# sourceMappingURL=A.svg.js.map"#;
        assert_eq!(
            svg_of_module(module).as_deref(),
            Some("<svg id=\"a\">\n  <g/>'\n</svg>")
        );
        for other in ["", "</svg><svg", "<svg>\\x3c</svg>", "Not found"] {
            assert_eq!(svg_of_module(other.as_bytes()), None, "{other}");
        }
    }

    #[test]
    fn icon_files_of_coins() {
        assert_eq!(icon_path("BTC"), "tokens/background/BTC.svg.js");
        assert_eq!(icon_path("TON"), "networks/background/ton.svg.js");
        assert_eq!(icon_path("RENDER"), "tokens/background/RNDR.svg.js");
    }

    fn pixels(png: &[u8]) -> resvg::tiny_skia::Pixmap {
        resvg::tiny_skia::Pixmap::decode_png(png).unwrap()
    }

    #[test]
    fn svg_becomes_a_square_png() {
        let png = rasterise(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 12" onload="alert(1)">
                <script>alert(1)</script><rect width="24" height="12" fill="#f00"/></svg>"##,
        )
        .unwrap();
        assert!(is_logo(&png));
        let image = pixels(&png);
        assert_eq!((image.width(), image.height()), (SIZE, SIZE));
        // Centred, not stretched.
        assert_eq!(image.pixel(64, 64).unwrap().red(), 255);
        assert_eq!(image.pixel(64, 10).unwrap().alpha(), 0);
        assert_eq!(image.pixel(64, 118).unwrap().alpha(), 0);
    }

    #[test]
    fn unusable_or_hostile_svg_is_refused() {
        // A real file, to prove it is not read.
        let file = std::env::temp_dir().join(format!("candela-svg-{}.png", uuid::Uuid::new_v4()));
        let red = rasterise(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9" fill="red"/></svg>"##,
        )
        .unwrap();
        std::fs::write(&file, &red).unwrap();
        let linked = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><image href="{}" width="9" height="9"/></svg>"#,
            file.display()
        );
        let nested = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9">{}<rect width="9" height="9"/>{}</svg>"#,
            "<g>".repeat(5000),
            "</g>".repeat(5000)
        );
        for svg in [
            linked.as_str(),
            nested.as_str(),
            "",
            "<html><body>404</body></html>",
            "\u{1f}\u{8b}",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="0" height="0"/>"#,
            r#"<!DOCTYPE svg [<!ENTITY a "b">]><svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9"/></svg>"#,
        ] {
            let head: String = svg.chars().take(60).collect();
            assert_eq!(rasterise(svg), None, "{head}");
        }
        std::fs::remove_file(file).unwrap();
    }
}
