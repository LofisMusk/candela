//! The web app (`apps/web` build), served at `/` when `CANDELA_WEB_DIR` is set.
//!
//! One origin for the app and the API: no CORS, passkeys on the server's own
//! domain. Requests that no API route matched end up here (the router's
//! fallback):
//!
//! - `/api` and `/healthz` (and everything below them) are never answered with
//!   the app: they keep the plain `404` they get without it.
//! - Files of the build are served as they are (`ServeDir`: `Content-Type` from
//!   the extension, `ETag` / `Last-Modified`, ranges), using the `.br` / `.gz`
//!   twins the Docker image writes next to them when the client accepts them.
//! - Any other `GET` / `HEAD` that asks for a page (no file extension in the
//!   last segment, or `Accept: text/html`) gets `index.html`, and the app's
//!   router takes it from there (`/verify-email`, `/settings/security`, …).
//!   Missing files under `/assets/` and other paths with an extension stay
//!   `404`, so a stale chunk never comes back as HTML.
//!
//! Caching: Vite names everything under `/assets/` after its content hash, so
//! those are `immutable` for a year. Everything else (`index.html`, `sw.js`,
//! `manifest.webmanifest`, icons) is `no-cache`: revalidated on every load, so
//! a new version is seen at once, and the service worker decides what stays
//! available offline.
//!
//! Pages (`index.html` and other `.html` files) carry a Content Security Policy
//! and the usual hardening headers, see [`content_security_policy`].

use std::path::{Path, PathBuf};

use axum::{
    body::Body,
    extract::Request,
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};
use url::Url;

/// `Cache-Control` of the content-hashed files under `/assets/`.
pub const IMMUTABLE: &str = "public, max-age=31536000, immutable";
/// `Cache-Control` of everything else: always revalidate.
pub const NO_CACHE: &str = "no-cache";

/// The web app build to serve, checked at startup.
#[derive(Clone, Debug)]
pub struct WebApp {
    dir: PathBuf,
    files: ServeDir,
    index: ServeFile,
    csp: HeaderValue,
}

impl WebApp {
    /// Serves the build in `dir`, which must contain `index.html`.
    /// `public_url` (`CANDELA_PUBLIC_URL`) goes into the CSP's `connect-src`,
    /// `images` are other origins its pages may load pictures from.
    pub fn open(dir: &Path, public_url: &Url, images: &[&str]) -> anyhow::Result<Self> {
        let index = dir.join("index.html");
        if !index.is_file() {
            anyhow::bail!(
                "CANDELA_WEB_DIR={}: no index.html there (build the web app with `pnpm wasm && pnpm build` and point CANDELA_WEB_DIR at apps/web/dist, or unset it)",
                dir.display()
            );
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            files: ServeDir::new(dir)
                .append_index_html_on_directories(false)
                .precompressed_br()
                .precompressed_gzip(),
            index: ServeFile::new(index)
                .precompressed_br()
                .precompressed_gzip(),
            csp: HeaderValue::from_str(&content_security_policy(public_url, images))?,
        })
    }

    /// The directory being served.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Answers a request no API route matched.
    pub async fn serve(&self, req: Request) -> Response {
        let path = req.uri().path().to_owned();
        if is_api_path(&path) {
            return StatusCode::NOT_FOUND.into_response();
        }
        if req.method() != Method::GET && req.method() != Method::HEAD {
            return (
                StatusCode::METHOD_NOT_ALLOWED,
                [(header::ALLOW, "GET, HEAD")],
            )
                .into_response();
        }
        let page = wants_page(&path, req.headers()).then(|| index_request(&req));
        let Ok(res) = self.files.clone().oneshot(req).await.map(into_response);
        match page {
            Some(index_req) if res.status() == StatusCode::NOT_FOUND => {
                let Ok(res) = self
                    .index
                    .clone()
                    .oneshot(index_req)
                    .await
                    .map(into_response);
                self.headers(res, &path, true)
            }
            _ => {
                let html = path.ends_with(".html");
                self.headers(res, &path, html)
            }
        }
    }

    fn headers(&self, mut res: Response, path: &str, html: bool) -> Response {
        let status = res.status();
        let hashed = !html
            && path.starts_with("/assets/")
            && (status.is_success() || status == StatusCode::NOT_MODIFIED);
        let h = res.headers_mut();
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(if hashed { IMMUTABLE } else { NO_CACHE }),
        );
        h.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        if html {
            h.insert(header::CONTENT_SECURITY_POLICY, self.csp.clone());
            h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
            h.insert(
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            );
            h.insert(
                HeaderName::from_static("cross-origin-opener-policy"),
                HeaderValue::from_static("same-origin"),
            );
            h.insert(
                HeaderName::from_static("permissions-policy"),
                HeaderValue::from_static(
                    "camera=(), microphone=(), geolocation=(), payment=(), usb=()",
                ),
            );
        }
        res
    }
}

fn into_response<B>(res: axum::http::Response<B>) -> Response
where
    B: axum::body::HttpBody<Data = axum::body::Bytes> + Send + 'static,
    B::Error: Into<axum::BoxError>,
{
    res.map(Body::new)
}

/// Paths the app must never answer: the API (incl. the WebSocket and
/// `/api/v1/openapi.json`) and the health check.
pub fn is_api_path(path: &str) -> bool {
    let under = |root: &str| {
        path.strip_prefix(root)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    under("/api") || under("/healthz")
}

/// Whether a missing file should be answered with `index.html`.
fn wants_page(path: &str, headers: &HeaderMap) -> bool {
    if path.starts_with("/assets/") {
        return false;
    }
    let last = path.rsplit('/').next().unwrap_or_default();
    !last.contains('.')
        || headers
            .get_all(header::ACCEPT)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .any(|v| v.contains("text/html"))
}

/// The same request for `index.html` (method and headers kept, for
/// `Accept-Encoding` and conditional requests).
fn index_request(req: &Request) -> Request {
    let mut out = Request::new(Body::empty());
    *out.method_mut() = req.method().clone();
    *out.uri_mut() = "/index.html".parse().unwrap_or_default();
    *out.headers_mut() = req.headers().clone();
    out.headers_mut().remove(header::RANGE);
    out
}

/// The WebSocket origin of `public_url`: `wss://host[:port]` (`ws://` for `http`).
pub fn websocket_origin(public_url: &Url) -> Option<String> {
    let scheme = match public_url.scheme() {
        "https" => "wss",
        "http" => "ws",
        _ => return None,
    };
    let host = public_url.host_str()?;
    Some(match public_url.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    })
}

/// The CSP of the app's pages:
///
/// - scripts only from this origin, plus `'wasm-unsafe-eval'` for the chart
///   engine (WebAssembly compilation), no `eval`, no inline scripts (the build
///   has none);
/// - styles from this origin and inline (`'unsafe-inline'`): Solid sets
///   `style` attributes and CodeMirror injects its theme at runtime;
/// - images also from `blob:` (journal attachments), `data:` and the origins in
///   `images` (logos at Elbstream, unless switched off);
/// - `connect-src` only this origin (fetch) and its WebSocket origin: the
///   server is the market-data gateway, the app calls nothing else. The
///   "Server" field on the sign-in screen can therefore only reach this server
///   in this build; the GitHub Pages copy of the app is the one for other
///   servers;
/// - no plugins, no framing, `<base>` and forms limited to this origin.
pub fn content_security_policy(public_url: &Url, images: &[&str]) -> String {
    let ws = websocket_origin(public_url)
        .map(|o| format!(" {o}"))
        .unwrap_or_default();
    let images: String = images.iter().map(|o| format!(" {o}")).collect();
    format!(
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
         style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:{images}; \
         font-src 'self'; connect-src 'self'{ws}; worker-src 'self'; \
         manifest-src 'self'; object-src 'none'; base-uri 'self'; \
         form-action 'self'; frame-ancestors 'none'"
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::fs;

    use axum::http::header::{
        ACCEPT, ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_SECURITY_POLICY,
        CONTENT_TYPE, ETAG, IF_NONE_MATCH, VARY,
    };
    use http_body_util::BodyExt;
    use uuid::Uuid;

    use super::*;

    const INDEX: &str = "<!doctype html><title>Candela</title>";

    /// A fake build, removed on drop.
    struct Build(PathBuf);

    impl Build {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("candela-web-{}", Uuid::new_v4()));
            fs::create_dir_all(dir.join("assets")).unwrap();
            fs::create_dir_all(dir.join("icons")).unwrap();
            fs::write(dir.join("index.html"), INDEX).unwrap();
            fs::write(dir.join("404.html"), INDEX).unwrap();
            fs::write(
                dir.join("sw.js"),
                "self.addEventListener('fetch', () => {});",
            )
            .unwrap();
            fs::write(dir.join("manifest.webmanifest"), "{}").unwrap();
            fs::write(dir.join("icons/icon-192.png"), [0x89, b'P', b'N', b'G']).unwrap();
            fs::write(dir.join("assets/index-abc123.js"), "console.log(1)").unwrap();
            fs::write(dir.join("assets/index-abc123.js.br"), "brotli bytes").unwrap();
            fs::write(dir.join("assets/index-abc123.js.gz"), "gzip bytes").unwrap();
            fs::write(dir.join("assets/candela_wasm_bg-def456.wasm"), b"\0asm").unwrap();
            Self(dir)
        }

        fn app(&self) -> WebApp {
            WebApp::open(
                &self.0,
                &Url::parse("https://candela.example.com/").unwrap(),
                &[],
            )
            .unwrap()
        }
    }

    impl Drop for Build {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    async fn get(
        app: &WebApp,
        method: Method,
        path: &str,
        headers: &[(HeaderName, &str)],
    ) -> (StatusCode, HeaderMap, String) {
        let mut req = Request::builder().method(method).uri(path);
        for (k, v) in headers {
            req = req.header(k, *v);
        }
        let res = app.serve(req.body(Body::empty()).unwrap()).await;
        let status = res.status();
        let headers = res.headers().clone();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, headers, String::from_utf8_lossy(&body).into_owned())
    }

    fn h(headers: &HeaderMap, name: HeaderName) -> &str {
        headers.get(name).map_or("", |v| v.to_str().unwrap())
    }

    #[test]
    fn open_needs_index_html() {
        let dir = std::env::temp_dir().join(format!("candela-web-{}", Uuid::new_v4()));
        let url = Url::parse("https://candela.example.com/").unwrap();
        let err = WebApp::open(&dir, &url, &[]).unwrap_err().to_string();
        assert!(err.contains("CANDELA_WEB_DIR"), "{err}");
    }

    #[test]
    fn pictures_only_from_the_given_origins() {
        let url = Url::parse("https://candela.example.com/").unwrap();
        let none = content_security_policy(&url, &[]);
        assert!(none.contains("img-src 'self' data: blob:;"), "{none}");
        let one = content_security_policy(&url, &["https://img.example"]);
        assert!(
            one.contains("img-src 'self' data: blob: https://img.example;"),
            "{one}"
        );
        assert_eq!(one.matches("img.example").count(), 1, "{one}");
    }

    #[tokio::test]
    async fn root_and_app_routes_get_the_shell() {
        let build = Build::new();
        let app = build.app();
        for path in [
            "/",
            "/verify-email",
            "/settings/security",
            "/login?next=%2F",
        ] {
            let (status, headers, body) = get(&app, Method::GET, path, &[]).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert_eq!(body, INDEX, "{path}");
            assert!(h(&headers, CONTENT_TYPE).starts_with("text/html"), "{path}");
            assert_eq!(h(&headers, CACHE_CONTROL), NO_CACHE, "{path}");
            let csp = h(&headers, CONTENT_SECURITY_POLICY);
            assert!(csp.contains("'wasm-unsafe-eval'"), "{csp}");
            assert!(
                csp.contains("connect-src 'self' wss://candela.example.com;"),
                "{csp}"
            );
            assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
            assert_eq!(h(&headers, header::X_FRAME_OPTIONS), "DENY");
            assert_eq!(h(&headers, header::X_CONTENT_TYPE_OPTIONS), "nosniff");
        }
        // HEAD too, with an empty body.
        let (status, headers, body) = get(&app, Method::HEAD, "/chart", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert!(h(&headers, CONTENT_TYPE).starts_with("text/html"));
        assert!(body.is_empty());
    }

    #[tokio::test]
    async fn navigations_to_dotted_paths_get_the_shell() {
        let build = Build::new();
        let app = build.app();
        let (status, _, body) = get(&app, Method::GET, "/symbol/BRK.B", &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body.is_empty());
        let accept = [(ACCEPT, "text/html,application/xhtml+xml,*/*;q=0.8")];
        let (status, _, body) = get(&app, Method::GET, "/symbol/BRK.B", &accept).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, INDEX);
    }

    #[tokio::test]
    async fn missing_files_are_404_not_html() {
        let build = Build::new();
        let app = build.app();
        let accept = [(ACCEPT, "text/html")];
        for (path, headers) in [
            ("/assets/index-old999.js", &[][..]),
            ("/assets/index-old999.js", &accept[..]),
            ("/assets/missing", &[][..]),
            ("/favicon.ico", &[][..]),
            ("/icons/icon-1024.png", &[][..]),
        ] {
            let (status, res, body) = get(&app, Method::GET, path, headers).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert!(!body.contains("Candela"), "{path}");
            assert_eq!(h(&res, CACHE_CONTROL), NO_CACHE, "{path}");
        }
    }

    #[tokio::test]
    async fn api_paths_are_never_the_app() {
        let build = Build::new();
        let app = build.app();
        let accept = [(ACCEPT, "text/html")];
        for path in [
            "/api",
            "/api/",
            "/api/v1/nope",
            "/api/v1/openapi.json",
            "/api/v1/ws",
            "/healthz",
            "/healthz/x",
        ] {
            let (status, headers, body) = get(&app, Method::GET, path, &accept).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert!(body.is_empty(), "{path}");
            assert!(headers.get(CONTENT_SECURITY_POLICY).is_none(), "{path}");
        }
        // Only these prefixes: an app route that merely starts with the letters is fine.
        assert!(!is_api_path("/apikeys"));
        assert!(!is_api_path("/healthzz"));
    }

    #[tokio::test]
    async fn other_methods_are_refused() {
        let build = Build::new();
        let app = build.app();
        let (status, headers, _) = get(&app, Method::POST, "/", &[]).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(h(&headers, header::ALLOW), "GET, HEAD");
    }

    #[tokio::test]
    async fn hashed_assets_are_immutable_and_precompressed() {
        let build = Build::new();
        let app = build.app();
        let path = "/assets/index-abc123.js";
        let (status, headers, body) = get(&app, Method::GET, path, &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "console.log(1)");
        assert_eq!(h(&headers, CACHE_CONTROL), IMMUTABLE);
        assert!(h(&headers, CONTENT_TYPE).contains("javascript"));
        assert_eq!(h(&headers, VARY), "accept-encoding");
        assert!(headers.get(CONTENT_SECURITY_POLICY).is_none());

        let (_, headers, body) = get(
            &app,
            Method::GET,
            path,
            &[(ACCEPT_ENCODING, "gzip, deflate, br")],
        )
        .await;
        assert_eq!(h(&headers, CONTENT_ENCODING), "br");
        assert!(h(&headers, CONTENT_TYPE).contains("javascript"));
        assert_eq!(body, "brotli bytes");

        let (_, headers, body) = get(&app, Method::GET, path, &[(ACCEPT_ENCODING, "gzip")]).await;
        assert_eq!(h(&headers, CONTENT_ENCODING), "gzip");
        assert_eq!(body, "gzip bytes");
    }

    #[tokio::test]
    async fn wasm_has_its_mime_type() {
        let build = Build::new();
        let app = build.app();
        let (status, headers, _) = get(
            &app,
            Method::GET,
            "/assets/candela_wasm_bg-def456.wasm",
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(h(&headers, CONTENT_TYPE), "application/wasm");
        assert_eq!(h(&headers, CACHE_CONTROL), IMMUTABLE);
    }

    #[tokio::test]
    async fn shell_files_are_revalidated() {
        let build = Build::new();
        let app = build.app();
        for (path, mime) in [
            ("/index.html", "text/html"),
            ("/sw.js", "javascript"),
            ("/manifest.webmanifest", "application/manifest+json"),
            ("/icons/icon-192.png", "image/png"),
        ] {
            let (status, headers, _) = get(&app, Method::GET, path, &[]).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert_eq!(h(&headers, CACHE_CONTROL), NO_CACHE, "{path}");
            assert!(h(&headers, CONTENT_TYPE).contains(mime), "{path}");
            // Only pages get the CSP (the worker's own CSP would apply to its fetches).
            assert_eq!(
                headers.get(CONTENT_SECURITY_POLICY).is_some(),
                path.ends_with(".html"),
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn shell_revalidates_with_etag() {
        let build = Build::new();
        let app = build.app();
        let (_, headers, _) = get(&app, Method::GET, "/chart", &[]).await;
        let etag = h(&headers, ETAG).to_owned();
        assert!(!etag.is_empty());
        let (status, headers, body) = get(
            &app,
            Method::GET,
            "/chart",
            &[(IF_NONE_MATCH, etag.as_str())],
        )
        .await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert!(body.is_empty());
        assert_eq!(h(&headers, CACHE_CONTROL), NO_CACHE);
    }

    #[test]
    fn websocket_origins() {
        let ws = |u: &str| websocket_origin(&Url::parse(u).unwrap());
        assert_eq!(
            ws("https://example.com/").as_deref(),
            Some("wss://example.com")
        );
        assert_eq!(
            ws("http://localhost:8080/").as_deref(),
            Some("ws://localhost:8080")
        );
        assert_eq!(
            ws("https://example.com:8443/x/").as_deref(),
            Some("wss://example.com:8443")
        );
        assert_eq!(ws("http://[::1]:8080").as_deref(), Some("ws://[::1]:8080"));
    }
}
