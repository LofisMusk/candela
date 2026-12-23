# Auth API (client contract)

All endpoints live under `/api/v1/auth`, take and return JSON, and are described in the OpenAPI document at `GET /api/v1/openapi.json`. This page explains how a client (web app first, native apps later) should use them.

## Clients on another origin

The web app may run on another origin than the server (e.g. GitHub Pages at `https://lofismusk.github.io/candela/` against `https://<name>.duckdns.org`), with the user choosing the server at sign-in. The server allows this for the origins in `CANDELA_CORS_ORIGINS` (exact origins; none by default = same-origin only):

- **CORS:** `Access-Control-Allow-Origin` echoes a listed origin (never `*`), methods `GET HEAD POST PUT PATCH DELETE`, request headers `Authorization`, `Content-Type`, `If-Match`, `If-None-Match`, exposed response headers `ETag`, `Retry-After`, `Content-Disposition`; preflights are cacheable for 24 h (`Access-Control-Max-Age: 86400`, browsers may cap it lower). Credentials are not allowed: tokens travel in `Authorization: Bearer`, never in cookies, so use `fetch` without `credentials: "include"`. Error responses carry the same headers, so problem documents are readable.
- **WebSocket:** browsers do not apply CORS to WebSockets, so the server checks the handshake's `Origin` header itself; see [api-market.md](api-market.md#real-time-websocket-apiv1ws).
- **Links in emails and notifications** point at `CANDELA_WEB_URL` (default `CANDELA_PUBLIC_URL`), the web app's base URL: routes are appended to it with their leading `/`, e.g. `https://lofismusk.github.io/candela/verify-email#token=…`. The web app must serve its routes below that base.
- **Passkeys** are bound to `CANDELA_WEBAUTHN_RP_ID` and `CANDELA_WEBAUTHN_ORIGINS`; see [Passkeys](#passkeys).

## Errors

Every non-2xx response is an RFC 9457 problem document (`Content-Type: application/problem+json`):

```json
{ "type": "about:blank", "title": "Invalid email/username or password", "status": 401, "code": "invalid_credentials" }
```

Branch on `code`, never on `title`. Codes: `validation_failed` (422, with `errors: [{ field, message }]`), `bad_request` (400, malformed JSON or missing fields), `invalid_credentials` (401), `unauthorized` (401, missing/invalid access token), `invalid_token` (401, bad/used/expired email or refresh token), `email_not_verified` (403), `registration_closed` (403), `username_taken` (409), `rate_limited` (429, with a `Retry-After` header in seconds), `internal` (500). Passkeys add `challenge_expired` (400), `passkey_rejected` (400), `passkey_exists` (409), `last_credential` (409), `passkeys_unavailable` (503) and use `limit_reached` (422) and `not_found` (404); see [Passkeys](#passkeys). The native-app code exchange adds `invalid_grant` (400); see [Native apps](#native-apps).

## Accounts

| Step | Request | Success |
|---|---|---|
| Register | `POST /register` `{ email, username, password }` | `202 { message }` |
| Verify email | `POST /verify-email` `{ token }` | `204` |
| Resend link | `POST /resend-verification` `{ email }` | `202 { message }` |
| Forgot password | `POST /forgot-password` `{ email }` | `202 { message }` |
| Reset password | `POST /reset-password` `{ token, password }` | `204` |

- Username: 3–32 characters of `A-Z a-z 0-9 _ . -`, starting with a letter or digit; unique ignoring case, shown as typed. Password: 8–256 characters. Emails are stored lower-cased.
- `register`, `resend-verification` and `forgot-password` answer `202` whether or not the address has an account (no account enumeration). Show "check your inbox" in every case. If the address already has a verified account, its owner gets a notice email instead of a new account. Otherwise every sign-up is a new pending account, also when the address has others; see [Pending sign-ups](#pending-sign-ups).
- Emails link to web-app routes with the token in the URL **fragment**: `/verify-email#token=…` and `/reset-password#token=…`. The web app reads `location.hash` and posts the token. Verification links are valid 24 h, reset links 1 h; each is single-use, and requesting a new one invalidates the previous one of the same account.
- A successful reset signs out every session of the account. On a pending sign-up it also verifies the email (see below).

### Pending sign-ups

An email address belongs to an account only once it is **verified**. Until then, each sign-up with it (password or passkey) is a separate pending account with its own username, credentials and verification link. This closes a takeover: someone who signs up first with another person's address cannot have their password or passkey end up on that person's account.

- **Verifying claims the address.** Opening a verification link verifies that sign-up and deletes every other pending sign-up of the address, with its password, passkeys and links (their links then give `401 invalid_token`, their usernames are free again). After that, new sign-ups with the address only send the owner the notice email.
- **Order does not matter.** A later sign-up never replaces an earlier one's link, and an earlier one never takes a later one's credentials: whoever opens the link of *their own* sign-up gets an account with exactly what they signed up with.
- **Resend and forgot-password** send one email per pending sign-up of the address (the newest 5), each greeting its username, so the owner can pick theirs. Once verified, they concern the one account.
- **A reset link on a pending sign-up** verifies the address too, but it was not part of the sign-up, so nothing shows that the sign-up's passkeys belong to the owner of the address: the account keeps only the password set through the link, and its passkeys are deleted. Reset on a verified account keeps its passkeys, as before.
- **Signing in before verifying** gives `403 email_not_verified` for the right password or passkey of a pending sign-up. By username that is that sign-up; by email it is the verified account if there is one, else the newest pending sign-up.
- **Enumeration:** none of this changes a response. Sign-up, resend and forgot-password still answer `202` in every case; the only signal is the one every sign-up flow has (sign up, then try to sign in with what you chose: `403` means the address had no verified account).
- **What it does not cover:** opening a verification link of a sign-up you did not make (the email greets the username chosen in that sign-up and says to ignore it if you did not create an account). That verifies the stranger's account with your address. The web app should show which username a link verified.

## Sign-in and tokens

`POST /login` `{ identifier, password }`: `identifier` is the email or the username (any case). Returns:

```json
{
  "access_token": "<JWT>", "token_type": "Bearer", "expires_in": 900,
  "refresh_token": "<opaque>", "refresh_expires_in": 2592000,
  "user": { "id": "<uuid>", "email": "…", "username": "…", "email_verified": true, "has_password": true, "created_at": 1765000000000 }
}
```

- Unknown account and wrong password both give `401 invalid_credentials`. A correct password on an unverified account gives `403 email_not_verified`: offer "resend link".
- Send `Authorization: Bearer <access_token>` on authenticated requests. The access token lives 15 min.
- `POST /refresh` `{ refresh_token }` returns a **new pair** (same shape as login). Refresh tokens are single-use and live 30 days from the last refresh. Replace the stored refresh token every time.
- **Lost answer:** for 30 seconds after a refresh, the same request with the old token gives the same new refresh token again (with a fresh access token). A client that got no answer (connection lost, timeout) repeats the request at once instead of signing the user out. Repeating does not extend the 30 seconds, and it stops working as soon as the new token has been used.
- After those 30 seconds, replaying the old refresh token is treated as theft and revokes that session. Still run only one refresh per session at a time; in the web app, serialise refreshes across tabs (for example with the Web Locks API) and share the result.
- `POST /logout` `{ refresh_token }` revokes that session and always answers `204`. The access token stays valid until it expires (max 15 min), so drop it client-side.
- `GET /me` returns the `user` object for the access token. `has_password` is `false` for passwordless (passkey-only) accounts: offer "Set a password" (the forgot-password email) instead of "Change password".
- Password login on a passwordless account gives `401 invalid_credentials`, like a wrong password.

## Passkeys

WebAuthn passkeys sit next to passwords: an account may have a password, passkeys, or both (passwordless accounts are allowed). The relying party ID is `CANDELA_WEBAUTHN_RP_ID` and the accepted origins are `CANDELA_WEBAUTHN_ORIGINS`; by default the host and origin of `CANDELA_PUBLIC_URL`. Passkeys only work on the origins listed (HTTPS, or `localhost` in development), and each must be the RP ID or a subdomain of it. For a web app on GitHub Pages the operator sets RP ID `lofismusk.github.io` and origin `https://lofismusk.github.io` (`github.io` is on the Public Suffix List, so the RP ID is the full `<user>.github.io`; browsers refuse a public suffix). The RP ID is part of every passkey: changing it later makes all existing passkeys unusable. When the RP ID is not configured and the host of `CANDELA_PUBLIC_URL` cannot be one (an IP address), every passkey endpoint answers `503 passkeys_unavailable`.

Every ceremony is two calls. The `…/options` call returns

```json
{ "challenge_id": "<uuid>", "options": { "publicKey": { … } } }
```

Pass `options.publicKey` to `PublicKeyCredential.parseCreationOptionsFromJSON()` / `parseRequestOptionsFromJSON()` (or decode its base64url fields yourself), call `navigator.credentials.create()` / `get()`, and send `challenge_id` with `credential: result.toJSON()` (binary fields base64url) to the finish call. A challenge is valid for 5 minutes and single-use: any finish attempt, failed or not, uses it up, and an unknown, used or expired one gives `400 challenge_expired` ("start again"). Challenges live in server memory, so a server restart also expires them.

All passkeys require user verification (biometrics or device PIN) and ask for a discoverable credential when the authenticator can store one (`residentKey: "preferred"`).

### Managing passkeys (signed in, `Authorization: Bearer …`)

| Step | Request | Success |
|---|---|---|
| Start adding one | `POST /passkeys/register/options` | `200 { challenge_id, options }` |
| Finish | `POST /passkeys/register` `{ challenge_id, name?, credential }` | `201` passkey |
| List | `GET /passkeys` | `200 [passkey]`, oldest first |
| Rename | `PATCH /passkeys/{id}` `{ name }` | `200` passkey |
| Delete | `DELETE /passkeys/{id}` | `204` |

A passkey is `{ "id": "<uuid>", "name": "MacBook", "created_at": 1765000000000, "last_used_at": 1765000300000 | null }`. `name` is 1–64 characters (default `Passkey`; suggest one from the device, e.g. the platform name). An account can have 20 passkeys (`422 limit_reached`). The options list the account's passkeys in `excludeCredentials`, so the browser refuses to register the same authenticator twice; a credential registered anywhere already gives `409 passkey_exists`. A failed verification of the authenticator's response (wrong origin, no user verification, response to another challenge) gives `400 passkey_rejected`.

Deleting the account's last passkey while it has no password gives `409 last_credential`: tell the user to add another passkey or set a password first.

### Sign-in

| Step | Request | Success |
|---|---|---|
| Start | `POST /passkeys/login/options` `{ identifier? }` | `200 { challenge_id, options }` |
| Finish | `POST /passkeys/login` `{ challenge_id, credential }` | `200`, same body as `POST /login` |

- **Usernameless** (no `identifier`): `allowCredentials` is empty and the authenticator offers the passkeys it holds for this site. The options carry `"mediation": "conditional"` for passkey autofill: start this when the login page opens, call `navigator.credentials.get({ publicKey, mediation: "conditional", signal })` with `autocomplete="username webauthn"` on the identifier field, and abort it (and start a new challenge) before a modal attempt. For a "Sign in with a passkey" button, drop `mediation`.
- **By username or email** (`identifier`, any case): `allowCredentials` lists the account's passkeys, which also covers authenticators that cannot store discoverable credentials. An unknown account, or one without passkeys, gets a stable decoy credential instead of an error, so this call never reveals whether an email address has an account; the finish then fails like a wrong passkey.
- The finish issues the same token pair as password login (a new session). Every failed check gives `401 invalid_credentials`: unknown credential, bad signature, a credential that does not belong to the account, or a signature counter that did not increase (a possibly cloned authenticator; the server keeps the higher counter and logs it). `403 email_not_verified` comes only after the passkey was verified.

### Passwordless sign-up

| Step | Request | Success |
|---|---|---|
| Start | `POST /passkeys/signup/options` `{ email, username }` | `200 { challenge_id, options }` |
| Finish | `POST /passkeys/signup` `{ challenge_id, name?, credential }` | `202 { message }` |

- The start validates like `register` (`422 validation_failed`, `409 username_taken`, `403 registration_closed`) but never looks at the email. The finish answers `202` whether or not the address already has an account; if it has a verified one, the owner gets the same notice as with `register`, and the new passkey is **not** stored. Otherwise it is a [pending sign-up](#pending-sign-ups) like `register`'s. The user's device keeps an unusable passkey in that case; there is no way to avoid this without revealing the account.
- Then the email-verification flow is the same as for `register`: sign-in works once the link was opened.
- Such an account has no password (`has_password: false`). The user can set one any time through `forgot-password` / `reset-password`, which keeps the passkeys (and, as always, signs out every session).

### Native apps

Self-hosted domains differ per deployment, so apps cannot rely on bundled Associated Domains / Digital Asset Links, and WebAuthn inside the app would run for the wrong relying party. Instead the app opens a page served by the Candela server in a **system web-auth session**, the page runs the passkey ceremony on the server's own origin, and it hands the app a one-time code that the app exchanges for the usual token pair. It is the OAuth 2.0 authorization-code flow with PKCE (RFC 7636, `S256` only), without client registration.

> **Known limitation (native app workstreams):** the page runs on the server's own origin (`CANDELA_PUBLIC_URL`), so it only works when that origin is on the RP ID and listed in `CANDELA_WEBAUTHN_ORIGINS`. With the GitHub Pages setup (RP ID `lofismusk.github.io`, server on `<name>.duckdns.org`) the browser refuses the ceremony on this page, and the server logs a warning at startup. Native passkey sign-in then needs the page served from an origin on the RP ID (e.g. a copy published with the web app on Pages, posting to the server cross-origin); passwords keep working. Not designed yet. A custom domain avoids it: RP ID `example.com`, web app on `https://example.com`, server on `https://api.example.com`, both origins in `CANDELA_WEBAUTHN_ORIGINS` (see [self-hosting](self-hosting.md#custom-domain-web-app-on-the-apex-server-on-api)).

1. **Prepare.** Generate a `code_verifier`: 32 random bytes as base64url without padding (43 characters; RFC 7636 allows 43–128 of `A-Z a-z 0-9 - . _ ~`). Compute `code_challenge = BASE64URL(SHA-256(code_verifier))` (43 characters, no padding). Generate a random `state` (1–512 visible ASCII characters; base64url of 16 random bytes is fine) and keep both in memory.
2. **Open the page** in the platform's web-auth session, with callback scheme `candela`:

   ```
   <server>/api/v1/auth/native/passkey?redirect_uri=candela%3A%2F%2Fauth&state=<state>&code_challenge=<challenge>&code_challenge_method=S256
   ```

   - Apple: `ASWebAuthenticationSession(url:callbackURLScheme: "candela")`; `prefersEphemeralWebBrowserSession` may stay `false` (no cookies are used either way).
   - Android: Custom Tabs, with an intent filter for `candela://auth` on the activity that receives the result.
   - Windows: the system browser with a `candela:` protocol activation (or WebView2, where it offers Windows Hello passkeys); Linux: the system browser with a `candela` URI-scheme handler (`.desktop` `MimeType=x-scheme-handler/candela`).
   - Optional `screen=signup` opens the "Create an account" form first (for an app's own "Create account" button); default `signin`.
3. **On the page** the user signs in with a passkey (usernameless, or by typing their email/username) or creates a passwordless account. A sign-up ends on "Check your inbox": the user verifies their email, then signs in (on the page again). After a sign-in the page navigates to `candela://auth?code=<code>&state=<state>`.
4. **Handle the redirect.** Check that `state` equals the one you generated (otherwise ignore the redirect). Then exchange the code within **60 seconds**:

   | Step | Request | Success |
   |---|---|---|
   | Exchange | `POST /native/token` `{ code, code_verifier }` | `200`, same body as `POST /login` |

   The result is a normal session (refresh, logout etc. as above; the session's device name is the exchange request's `User-Agent`). A code is **single-use**, also when the exchange fails: an unknown, used or expired code and a wrong `code_verifier` all give `400 invalid_grant` ("start again"). `403 email_not_verified` can only happen if the email lost its verification in between.

Errors before the redirect:

- If `redirect_uri` is not on the server's list (`CANDELA_NATIVE_REDIRECT_URIS`, default only `candela://auth`; compared as exact strings), `state` or the PKCE parameters are malformed, or `code_challenge_method` is not `S256`, the page answers `400` with an HTML error page and **never redirects**. The app sees nothing until the user closes the session: treat a cancelled session as "not signed in".
- When the server cannot use passkeys (`CANDELA_PUBLIC_URL` on an IP address) the page answers `503` with an explanation; offer password sign-in. Apps can check this beforehand with `POST /passkeys/login/options` `{}` (`503 passkeys_unavailable`).
- The page offers no "cancel" redirect; the web-auth session's own close button is the way out.

Behind the page (for reference; apps do not call these): it uses `POST /passkeys/login/options`, `POST /passkeys/signup/options` and `POST /passkeys/signup` as documented above, and finishes a sign-in with `POST /native/passkey/login` `{ challenge_id, credential, redirect_uri, state, code_challenge, code_challenge_method }`, which verifies the passkey like `POST /passkeys/login` but answers `200 { redirect_url }` instead of tokens (`422 validation_failed` for bad redirect or PKCE parameters, checked before the passkey, so the challenge stays usable).

The page lives under `/api/v1` so that the web app's service worker, which answers every other same-origin navigation with the web app, never replaces it. It is plain server-rendered HTML with one inline script and stylesheet, served with a CSP that allows only those two (by hash) and `fetch` to the same origin, plus `frame-ancestors 'none'`, `form-action 'none'`, `base-uri 'none'`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer` and `Cache-Control: no-store`.

## Rate limits

Per client IP and, for login and email requests, per account identifier. Defaults: login 10/min per IP and 5 bursts then 1/min per identifier; register 5 then 1 per 2 min per IP; verification/reset emails 5 then 1/min per IP and 3 then 1 per 5 min per address; token endpoints (refresh, verify, reset, logout) 30 then 1 per 2 s per IP. Passkeys: sign-in options and finish count as login attempts per IP (with an `identifier`, also per identifier); sign-up options count as a registration; the finish calls of sign-up and of adding a passkey, and the start of adding one, use the token-endpoint quota. Native apps: opening the sign-in page and `POST /native/token` use the token-endpoint quota; the page's sign-in finish counts as a login attempt. On `429`, wait `Retry-After` seconds.
