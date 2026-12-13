//! The server-rendered sign-in page of the native flow: plain HTML with the
//! inline stylesheet and script below, no external assets.
//!
//! The Content-Security-Policy allows exactly these two inline blocks (by
//! SHA-256), `fetch` to this origin, and nothing else: no frames around the
//! page (`frame-ancestors 'none'`), no form submissions, no `<base>`.

use std::sync::LazyLock;

use axum::{
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use sha2::{Digest, Sha256};

use super::AuthorizeRequest;

const CSS: &str = include_str!("page.css");
const JS: &str = include_str!("page.js");

/// The page's `Content-Security-Policy`.
pub static CSP: LazyLock<String> = LazyLock::new(|| {
    format!(
        "default-src 'none'; script-src '{}'; style-src '{}'; connect-src 'self'; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        hash(JS),
        hash(CSS)
    )
});

fn hash(source: &str) -> String {
    format!("sha256-{}", B64.encode(Sha256::digest(source.as_bytes())))
}

/// Which form the page opens with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    SignIn,
    SignUp,
}

/// The sign-in page for a validated request.
pub fn sign_in(req: &AuthorizeRequest, host: &str, screen: Screen) -> Response {
    let screen = match screen {
        Screen::SignIn => "signin",
        Screen::SignUp => "signup",
    };
    let body = format!(
        r#"<main id="app" data-redirect-uri="{redirect}" data-state="{state}" data-code-challenge="{challenge}" data-screen="{screen}">
<h1>Candela</h1>
<p class="host">{host}</p>
<section id="signin">
<h2>Sign in</h2>
<form id="signin-form" novalidate>
<label for="identifier">Email or username <span class="opt">(optional)</span></label>
<input id="identifier" name="identifier" type="text" autocomplete="username" autocapitalize="none" spellcheck="false">
<button type="submit" class="primary">Sign in with a passkey</button>
</form>
<p class="switch">No account? <button type="button" class="link" id="to-signup">Create one with a passkey</button></p>
</section>
<section id="signup" hidden>
<h2>Create an account</h2>
<form id="signup-form" novalidate>
<label for="email">Email</label>
<input id="email" name="email" type="email" autocomplete="email" autocapitalize="none" spellcheck="false">
<label for="username">Username</label>
<input id="username" name="username" type="text" autocomplete="username" autocapitalize="none" spellcheck="false">
<button type="submit" class="primary">Create account with a passkey</button>
</form>
<p class="switch">Have an account? <button type="button" class="link" id="to-signin">Sign in</button></p>
</section>
<section id="done" hidden>
<h2>Check your inbox</h2>
<p>We sent a link to <strong id="done-email"></strong>. Open it to verify your email address, then sign in with your new passkey.</p>
<button type="button" class="primary" id="done-signin">Sign in</button>
</section>
<p id="message" role="alert" hidden></p>
<noscript><p>Passkeys need JavaScript.</p></noscript>
</main>
<script>{JS}</script>"#,
        redirect = escape(&req.redirect_uri),
        state = escape(&req.state),
        challenge = escape(&req.code_challenge),
        host = escape(host),
    );
    document(StatusCode::OK, "Sign in", &body)
}

/// A page that explains why the flow cannot continue. It never redirects:
/// the redirect URI of a rejected request is not trusted.
pub fn error(status: StatusCode, title: &str, message: &str, details: &[String]) -> Response {
    let mut body = format!(
        "<main>\n<h1>Candela</h1>\n<h2>{}</h2>\n<p>{}</p>\n",
        escape(title),
        escape(message)
    );
    if !details.is_empty() {
        body.push_str("<ul class=\"host\">\n");
        for d in details {
            body.push_str(&format!("<li>{}</li>\n", escape(d)));
        }
        body.push_str("</ul>\n");
    }
    body.push_str("</main>");
    document(status, title, &body)
}

fn document(status: StatusCode, title: &str, body: &str) -> Response {
    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"color-scheme\" content=\"light dark\">\n\
         <meta name=\"referrer\" content=\"no-referrer\">\n\
         <title>{} · Candela</title>\n<style>{CSS}</style>\n</head>\n<body>\n{body}\n</body>\n</html>\n",
        escape(title)
    );
    let mut res = (status, Html(html)).into_response();
    let headers = res.headers_mut();
    for (name, value) in [
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (
            header::HeaderName::from_static("cross-origin-opener-policy"),
            "same-origin",
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    if let Ok(csp) = HeaderValue::from_str(&CSP) {
        headers.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    res
}

/// Escapes text for HTML element content and double-quoted attributes.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup() {
        assert_eq!(
            escape(r#"<a href="x">'&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
        );
    }

    #[test]
    fn csp_pins_the_inline_blocks() {
        assert!(CSP.contains(&hash(JS)));
        assert!(CSP.contains(&hash(CSS)));
        assert!(CSP.contains("frame-ancestors 'none'"));
        assert!(!CSP.contains("unsafe"));
        // The script and the stylesheet must not close their own elements.
        assert!(!JS.contains("</script"));
        assert!(!CSS.contains("</style"));
    }
}
