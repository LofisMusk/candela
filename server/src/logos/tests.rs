//! The logo service against local fake services; never the internet.

use std::path::PathBuf;

use serde_json::json;
use url::Url;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{method, path, query_param},
};

use super::*;
use crate::journal::storage::ImageType;

const KEY: &str = "sk_test_0123456789";
const SVG: &str = r##"var X = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24" fill="#f7931a"/></svg>\n'

export { X as default }"##;
const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4, 5, 6, 7, 8];

struct Fixture {
    icons: MockServer,
    api: MockServer,
    images: MockServer,
    dir: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Fixture {
    async fn new() -> Self {
        Self {
            icons: MockServer::start().await,
            api: MockServer::start().await,
            images: MockServer::start().await,
            dir: std::env::temp_dir().join(format!("candela-logos-{}", Uuid::new_v4())),
        }
    }

    /// A service on this fixture's cache directory; again = after a restart.
    fn logos(&self, key: Option<&str>) -> Logos {
        let url = |server: &MockServer| Url::parse(&server.uri()).unwrap();
        let settings = LogoSettings {
            cache_bytes: 1 << 20,
            logo_dev_secret_key: key.map(Into::into),
            elbstream: true,
            web3icons_url: url(&self.icons).join("svgs/").unwrap(),
            logo_dev_url: url(&self.api),
            logo_dev_images_url: url(&self.images),
        };
        Logos::open(&self.dir, &settings).unwrap()
    }

    async fn icon(&self, code: &str, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path(format!("/svgs/tokens/background/{code}.svg.js")))
            .respond_with(response)
            .mount(&self.icons)
            .await;
    }

    /// logo.dev knows `name` and hands out `url`.
    async fn brand(&self, param: &str, name: &str, url: String) {
        Mock::given(method("GET"))
            .and(path("/v2/brands/logo"))
            .and(query_param(param, name))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "data": { "url": url, "etag": "e1" } })),
            )
            .mount(&self.api)
            .await;
    }

    async fn image(&self, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path("/assets/x"))
            .respond_with(response)
            .mount(&self.images)
            .await;
    }

    fn signed(&self) -> String {
        format!("{}/assets/x?signature=secret", self.images.uri())
    }
}

fn svg() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(SVG, "application/javascript")
}

fn status(code: u16) -> ResponseTemplate {
    ResponseTemplate::new(code)
}

async fn hits(server: &MockServer) -> Vec<Request> {
    server.received_requests().await.unwrap()
}

async fn ask(logos: &Logos, symbol: &str) -> Reply {
    logos.get(&symbol.parse().unwrap(), true).await
}

fn kind(reply: &Reply) -> Option<ImageType> {
    match reply {
        Reply::Logo(image) => Some(image.kind),
        _ => None,
    }
}

#[tokio::test]
async fn one_download_serves_every_pair_of_a_coin() {
    let f = Fixture::new().await;
    f.icon("BTC", svg().set_delay(Duration::from_millis(100)))
        .await;
    let logos = f.logos(None);
    let symbols = ["BINANCE:BTCUSDT", "COINBASE:BTC-USD", "BINANCE:BTCUSDT.P"];
    let replies = futures_util::future::join_all(
        symbols
            .iter()
            .cycle()
            .take(12)
            .map(|symbol| ask(&logos, symbol)),
    )
    .await;
    assert!(replies.iter().all(|r| *r == replies[0]));
    assert_eq!(kind(&replies[0]), Some(ImageType::Png), "SVG is rasterised");

    // A restart keeps it.
    drop(logos);
    assert_eq!(ask(&f.logos(None), "YAHOO:BTC-EUR").await, replies[0]);
    let requests = hits(&f.icons).await;
    assert_eq!(requests.len(), 1);
    // Nothing about users or the installation goes out.
    let agent = requests[0].headers["user-agent"].to_str().unwrap();
    assert_eq!(agent, concat!("candela-server/", env!("CARGO_PKG_VERSION")));
    for header in ["authorization", "cookie", "referer", "x-forwarded-for"] {
        assert!(!requests[0].headers.contains_key(header), "{header}");
    }
}

#[tokio::test]
async fn misses_are_remembered_and_need_no_service() {
    let f = Fixture::new().await;
    let logos = f.logos(None);
    for _ in 0..3 {
        assert_eq!(ask(&logos, "BINANCE:NOPEUSDT").await, Reply::Missing);
        // No key: companies are not looked up. No company: never looked up.
        assert_eq!(ask(&logos, "NASDAQ:AAPL").await, Reply::Missing);
        assert_eq!(ask(&logos, "CME:NQ1!").await, Reply::Missing);
    }
    assert_eq!(hits(&f.icons).await.len(), 1);
    assert_eq!(hits(&f.api).await.len(), 0);

    // Adding a key asks again, but only the service not asked before.
    let logos = f.logos(Some(KEY));
    f.brand("crypto", "NOPE", f.signed()).await;
    f.image(status(200).set_body_bytes(JPEG)).await;
    let symbol: Symbol = "BINANCE:NOPEUSDT".parse().unwrap();
    assert_eq!(logos.get(&symbol, false).await, Reply::FreeMissing);
    assert_eq!(hits(&f.api).await.len(), 0, "free_only spends nothing");
    assert_eq!(kind(&logos.get(&symbol, true).await), Some(ImageType::Jpeg));
    // Bought once, it is there for everyone.
    assert_eq!(
        kind(&logos.get(&symbol, false).await),
        Some(ImageType::Jpeg)
    );
    assert_eq!(hits(&f.icons).await.len(), 1);
    assert_eq!(hits(&f.api).await.len(), 1);
}

#[tokio::test]
async fn the_key_goes_to_the_api_only() {
    let f = Fixture::new().await;
    f.brand("ticker", "AAPL", f.signed()).await;
    f.image(status(200).set_body_bytes(JPEG)).await;
    let logos = f.logos(Some(KEY));
    for symbol in ["NASDAQ:AAPL", "YAHOO:AAPL", "ALPACA:AAPL"] {
        assert_eq!(kind(&ask(&logos, symbol).await), Some(ImageType::Jpeg));
    }
    let api = hits(&f.api).await;
    assert_eq!(api.len(), 1);
    assert_eq!(api[0].headers["authorization"], format!("Bearer {KEY}"));
    assert!(!api[0].url.as_str().contains(KEY));
    let images = hits(&f.images).await;
    assert_eq!(images.len(), 1);
    assert!(!images[0].headers.contains_key("authorization"));
    let query = images[0].url.query().unwrap();
    assert_eq!(query, "signature=secret&size=128&format=jpg");
}

/// Every failure path, with everything the log would show.
#[tokio::test]
async fn neither_the_key_nor_a_signed_address_is_logged() {
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // For the whole test process: a subscriber of one thread misses lines while
    // other tests run, because tracing remembers call sites nobody listens to.
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let f = Fixture::new().await;
    f.image(status(200).set_body_string("not an image")).await;
    f.brand("ticker", "HTML", f.signed()).await;
    // A download that cannot connect: reqwest's error names the address.
    let dead = "http://127.0.0.1:9/assets/x?signature=secret";
    f.brand("ticker", "DEAD", dead.into()).await;
    f.brand(
        "ticker",
        "EVIL",
        "http://evil.test/?signature=secret".into(),
    )
    .await;
    Mock::given(query_param("ticker", "NOKEY"))
        .respond_with(status(401).set_body_string(KEY))
        .mount(&f.api)
        .await;
    let logos = f.logos(Some(KEY));
    for symbol in ["NYSE:HTML", "NYSE:EVIL", "NYSE:NOKEY"] {
        assert_eq!(ask(&logos, symbol).await, Reply::Pending, "{symbol}");
    }
    let settings = LogoSettings {
        cache_bytes: 1 << 20,
        logo_dev_secret_key: Some(KEY.into()),
        elbstream: true,
        web3icons_url: Url::parse(&f.icons.uri()).unwrap(),
        logo_dev_url: Url::parse(&f.api.uri()).unwrap(),
        logo_dev_images_url: Url::parse("http://127.0.0.1:9").unwrap(),
    };
    let logos = Logos::open(&f.dir, &settings).unwrap();
    assert_eq!(ask(&logos, "NYSE:DEAD").await, Reply::Pending);

    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    for expected in [
        "is not an image",
        "without a usable download address",
        "refused access",
        "logo service unreachable",
    ] {
        assert!(log.contains(expected), "{expected:?} missing in {log}");
    }
    // Only our own lines: at DEBUG, HTTP libraries print what they send, and
    // the default level is `info`.
    let ours: String = log
        .lines()
        .filter(|l| l.contains("candela_server"))
        .collect();
    assert!(!ours.is_empty());
    assert!(!ours.contains(KEY) && !ours.contains("secret"), "{ours}");
}

#[tokio::test]
async fn share_classes_are_tried_in_both_spellings() {
    let f = Fixture::new().await;
    f.brand("ticker", "BRK.B", f.signed()).await;
    f.image(status(200).set_body_bytes(JPEG)).await;
    let logos = f.logos(Some(KEY));
    assert!(kind(&ask(&logos, "NYSE:BRK.B").await).is_some());
    let asked: Vec<_> = hits(&f.api)
        .await
        .iter()
        .map(|r| r.url.query().unwrap().to_owned())
        .collect();
    assert_eq!(asked, ["ticker=BRK-B", "ticker=BRK.B"]);
}

/// The API's answer names a download address: it must not lead elsewhere.
#[tokio::test]
async fn downloads_stay_on_the_image_host() {
    let f = Fixture::new().await;
    let elsewhere = MockServer::start().await;
    let evil = format!("{}/assets/x", elsewhere.uri());
    let redirect = |to: &str| status(302).insert_header("location", to);
    f.brand("ticker", "A", evil.clone()).await;
    f.brand("ticker", "B", "file:///etc/passwd".into()).await;
    f.brand("ticker", "C", f.signed()).await;
    f.image(redirect(&evil)).await;
    f.icon("BTC", redirect(&evil)).await;
    let logos = f.logos(Some(KEY));
    for symbol in ["NYSE:A", "NYSE:B", "NYSE:C", "BINANCE:BTCUSDT"] {
        assert_eq!(ask(&logos, symbol).await, Reply::Pending, "{symbol}");
    }
    assert_eq!(hits(&f.images).await.len(), 1);
    assert_eq!(hits(&elsewhere).await.len(), 0);
    // Such an asset is left alone for a while.
    let before = hits(&f.api).await.len();
    assert_eq!(ask(&logos, "NYSE:A").await, Reply::Pending);
    assert_eq!(hits(&f.api).await.len(), before);
}

#[tokio::test]
async fn only_images_of_a_sensible_size_are_kept() {
    let f = Fixture::new().await;
    let html = "<html><script>alert(1)</script></html>";
    // The declared type does not matter, the bytes do.
    f.icon("AAA", status(200).set_body_raw(html, "image/svg+xml"))
        .await;
    let padding = " ".repeat(300 * 1024);
    f.icon(
        "BBB",
        status(200).set_body_string(format!("{SVG}{padding}")),
    )
    .await;
    f.brand("ticker", "HTML", f.signed()).await;
    f.image(status(200).set_body_raw(html, "image/png")).await;
    let logos = f.logos(Some(KEY));
    let free = |symbol: &str| {
        let (logos, symbol) = (logos.clone(), symbol.parse::<Symbol>().unwrap());
        async move { logos.get(&symbol, false).await }
    };
    assert_eq!(free("BINANCE:AAAUSDT").await, Reply::FreeMissing);
    assert_eq!(free("BINANCE:BBBUSDT").await, Reply::FreeMissing);
    assert_eq!(ask(&logos, "NYSE:HTML").await, Reply::Pending);
}

#[tokio::test]
async fn a_failing_service_is_left_alone() {
    let f = Fixture::new().await;
    f.icon("BTC", status(503)).await;
    f.icon("ETH", svg()).await;
    Mock::given(path("/v2/brands/logo"))
        .respond_with(status(402))
        .mount(&f.api)
        .await;
    let logos = f.logos(Some(KEY));
    // Paused after the first failure; other coins wait too.
    for symbol in ["BINANCE:BTCUSDT", "BINANCE:ETHUSDT", "BINANCE:BTCUSDT"] {
        assert_eq!(ask(&logos, symbol).await, Reply::Pending);
    }
    assert_eq!(hits(&f.icons).await.len(), 1);
    // A broken free service does not make coins cost credits.
    assert_eq!(hits(&f.api).await.len(), 0);
    for symbol in ["NASDAQ:AAPL", "NASDAQ:MSFT"] {
        assert_eq!(ask(&logos, symbol).await, Reply::Pending);
    }
    assert_eq!(hits(&f.api).await.len(), 1);
}

fn elsewhere(path: &str) -> Reply {
    Reply::Elsewhere(ExternalLogo {
        url: format!("https://api.elbstream.com/logos/{path}&format=webp&size=128"),
        source: LogoSource::Elbstream,
    })
}

#[tokio::test]
async fn elbstream_is_only_for_logos_that_are_not_here() {
    let f = Fixture::new().await;
    let find = async |logos: &Logos, symbol: &str, spend: bool| {
        logos.find(&symbol.parse().unwrap(), None, spend).await
    };
    let aapl = || elsewhere("symbol/AAPL?exchange=NASDAQ");
    let logos = f.logos(None);
    assert_eq!(find(&logos, "NASDAQ:AAPL", true).await, aapl());
    assert_eq!(find(&logos, "NASDAQ:AAPL", false).await, aapl());
    assert_eq!(find(&logos, "CME:NQ1!", true).await, Reply::Missing);

    // With a key logo.dev is asked first, and what it may still have is not
    // taken from elsewhere.
    let logos = f.logos(Some(KEY));
    assert_eq!(find(&logos, "NASDAQ:AAPL", false).await, Reply::FreeMissing);
    Mock::given(path("/v2/brands/logo"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&f.api)
        .await;
    assert_eq!(find(&logos, "NASDAQ:AAPL", true).await, aapl());
}

#[tokio::test]
async fn without_a_network_the_answer_is_quick() {
    let f = Fixture::new().await;
    let logos = f.logos(None);
    let mut settings = LogoSettings {
        cache_bytes: 1 << 20,
        logo_dev_secret_key: None,
        elbstream: true,
        // Nothing listens on the discard port.
        web3icons_url: Url::parse("http://127.0.0.1:9/").unwrap(),
        logo_dev_url: Url::parse("http://127.0.0.1:9/").unwrap(),
        logo_dev_images_url: Url::parse("http://127.0.0.1:9/").unwrap(),
    };
    drop(logos);
    let offline = Logos::open(&f.dir, &settings).unwrap();
    let start = std::time::Instant::now();
    for i in 0..50 {
        let symbol = format!("COINBASE:C{i}-USD");
        assert_eq!(ask(&offline, &symbol).await, Reply::Pending);
    }
    assert!(start.elapsed() < WAIT);
    // A file where the directory should be: an error, not a panic.
    settings.cache_bytes = 1;
    std::fs::write(f.dir.join("file"), b"").unwrap();
    assert!(Logos::open(&f.dir.join("file"), &settings).is_err());
}

#[tokio::test]
async fn a_stale_logo_is_served_while_it_is_refreshed() {
    let f = Fixture::new().await;
    let logos = f.logos(None);
    let btc = Asset::Crypto("BTC".into());
    let old = Record {
        fetched_at: now_ms() - LOGO_TTL_MS - 1,
        found: true,
        metered: false,
    };
    let bytes = Bytes::from_static(JPEG);
    logos.0.cache.put(&btc, old, Some(bytes)).await.unwrap();
    // The coin is gone from the service (404): the old logo stays.
    for _ in 0..50 {
        let reply = ask(&logos, "BINANCE:BTCUSDT").await;
        assert_eq!(kind(&reply), Some(ImageType::Jpeg));
        if logos.0.cache.record(&btc).unwrap().fetched_at > old.fetched_at {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(logos.0.cache.record(&btc).unwrap().found);
    assert_eq!(
        ask(&logos, "BINANCE:BTCUSDT").await,
        ask(&logos, "BINANCE:BTCEUR").await
    );
    assert_eq!(hits(&f.icons).await.len(), 1);
}

#[test]
fn plans() {
    let coin = Asset::Crypto("BTC".into());
    let stock = Asset::Stock("AAPL".into());
    let now = 1_000 * DAY_MS;
    let record = |days: i64, found, metered| {
        Some(Record {
            fetched_at: now - days * DAY_MS,
            found,
            metered,
        })
    };
    // (asset, record, key, spend) → (free, metered, withheld)
    for (i, (asset, record, key, spend, expected)) in [
        (&coin, None, false, true, (true, false, false)),
        (&coin, None, true, true, (true, true, false)),
        (&coin, None, true, false, (true, false, true)),
        (&stock, None, false, true, (false, false, false)),
        (&stock, None, true, true, (false, true, false)),
        (
            &coin,
            record(80, true, false),
            true,
            true,
            (false, false, false),
        ),
        (
            &coin,
            record(91, true, false),
            true,
            true,
            (true, true, false),
        ),
        (
            &stock,
            record(91, true, true),
            true,
            false,
            (false, false, true),
        ),
        (
            &coin,
            record(6, false, false),
            true,
            true,
            (false, true, false),
        ),
        (
            &coin,
            record(6, false, true),
            true,
            true,
            (false, false, false),
        ),
        (
            &coin,
            record(8, false, true),
            true,
            true,
            (true, true, false),
        ),
        // From the future: the clock was set back.
        (
            &coin,
            record(-1, true, false),
            false,
            true,
            (true, false, false),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let plan = Plan::new(asset, record, now, key, spend);
        let actual = (plan.free, plan.metered, plan.withheld);
        assert_eq!(actual, expected, "case {i}");
    }
}

#[test]
fn responses_are_cacheable_and_inert() {
    let logo = || {
        Reply::Logo(Image {
            kind: ImageType::Png,
            bytes: Bytes::from_static(b"png"),
        })
    };
    let first = respond(logo(), &HeaderMap::new()).unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    for (name, value) in [
        (header::CONTENT_TYPE, "image/png"),
        (header::CACHE_CONTROL, "private, max-age=604800"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        ),
    ] {
        assert_eq!(first.headers()[&name], value);
    }
    let mut again = HeaderMap::new();
    let etag = first.headers()[header::ETAG].clone();
    again.insert(header::IF_NONE_MATCH, etag.clone());
    let second = respond(logo(), &again).unwrap();
    assert_eq!(second.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(second.headers()[header::ETAG], etag);

    for (reply, cache) in [
        (Reply::Missing, "private, max-age=21600"),
        (Reply::FreeMissing, "private, max-age=60"),
        (Reply::Pending, "no-store"),
    ] {
        let response = respond(reply, &again).unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(response.headers()[header::CACHE_CONTROL], cache);
    }
}
