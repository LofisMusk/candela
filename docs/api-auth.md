# Auth API (client contract)

All endpoints live under `/api/v1/auth`, take and return JSON, and are described in the OpenAPI document at `GET /api/v1/openapi.json`. This page explains how a client (web app first, native apps later) should use them.

## Errors

Every non-2xx response is an RFC 9457 problem document (`Content-Type: application/problem+json`):

```json
{ "type": "about:blank", "title": "Invalid email/username or password", "status": 401, "code": "invalid_credentials" }
```

Branch on `code`, never on `title`. Codes: `validation_failed` (422, with `errors: [{ field, message }]`), `bad_request` (400, malformed JSON or missing fields), `invalid_credentials` (401), `unauthorized` (401, missing/invalid access token), `invalid_token` (401, bad/used/expired email or refresh token), `email_not_verified` (403), `registration_closed` (403), `username_taken` (409), `rate_limited` (429, with a `Retry-After` header in seconds), `internal` (500). Passkeys add `challenge_expired` (400), `passkey_rejected` (400), `passkey_exists` (409), `last_credential` (409), `passkeys_unavailable` (503) and use `limit_reached` (422) and `not_found` (404); see [Passkeys](#passkeys).

## Accounts

| Step | Request | Success |
|---|---|---|
| Register | `POST /register` `{ email, username, password }` | `202 { message }` |
| Verify email | `POST /verify-email` `{ token }` | `204` |
| Resend link | `POST /resend-verification` `{ email }` | `202 { message }` |
| Forgot password | `POST /forgot-password` `{ email }` | `202 { message }` |
| Reset password | `POST /reset-password` `{ token, password }` | `204` |

- Username: 3–32 characters of `A-Z a-z 0-9 _ . -`, starting with a letter or digit; unique ignoring case, shown as typed. Password: 8–256 characters. Emails are stored lower-cased.
- `register`, `resend-verification` and `forgot-password` answer `202` whether or not the address has an account (no account enumeration). Show "check your inbox" in every case. If the address already has an account, its owner gets a notice email instead of a new account.
- Emails link to web-app routes with the token in the URL **fragment**: `/verify-email#token=…` and `/reset-password#token=…`. The web app reads `location.hash` and posts the token. Verification links are valid 24 h, reset links 1 h; each is single-use, and requesting a new one invalidates the previous one.
- A successful reset signs out every session of the account and also marks the email as verified.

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
- Replaying an old (already rotated) refresh token is treated as theft and revokes that session. Clients must therefore never run two refreshes for the same session at once; in the web app, serialise refreshes across tabs (for example with the Web Locks API) and share the result.
- `POST /logout` `{ refresh_token }` revokes that session and always answers `204`. The access token stays valid until it expires (max 15 min), so drop it client-side.
- `GET /me` returns the `user` object for the access token. `has_password` is `false` for passwordless (passkey-only) accounts: offer "Set a password" (the forgot-password email) instead of "Change password".
- Password login on a passwordless account gives `401 invalid_credentials`, like a wrong password.

## Passkeys

WebAuthn passkeys sit next to passwords: an account may have a password, passkeys, or both (passwordless accounts are allowed). The relying party ID is the host of `CANDELA_PUBLIC_URL` and the expected origin is its origin, so passkeys only work on the address users open the web app at (HTTPS, or `localhost` in development). When the host cannot be an RP ID (an IP address), every passkey endpoint answers `503 passkeys_unavailable`.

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

- The start validates like `register` (`422 validation_failed`, `409 username_taken`, `403 registration_closed`) but never looks at the email. The finish answers `202` whether or not the address already has an account; if it does, the owner gets the same notice (or a new verification link) as with `register`, and the new passkey is **not** stored. The user's device keeps an unusable passkey in that case; there is no way to avoid this without revealing the account.
- Then the email-verification flow is the same as for `register`: sign-in works once the link was opened.
- Such an account has no password (`has_password: false`). The user can set one any time through `forgot-password` / `reset-password`, which keeps the passkeys (and, as always, signs out every session).

### Native apps (planned, not implemented yet)

Self-hosted domains differ per deployment, so apps cannot rely on bundled Associated Domains / Digital Asset Links. The apps will run the ceremony in a system web-auth session (ASWebAuthenticationSession, Custom Tabs, WebView2/system browser) on a server-hosted page `GET /auth/passkey?state=…&code_challenge=…`, which runs the same endpoints in the browser and then redirects to `candela://auth?code=…&state=…`. The app exchanges the one-time code together with its PKCE `code_verifier` for the usual token pair. Until then, apps use password sign-in.

## Rate limits

Per client IP and, for login and email requests, per account identifier. Defaults: login 10/min per IP and 5 bursts then 1/min per identifier; register 5 then 1 per 2 min per IP; verification/reset emails 5 then 1/min per IP and 3 then 1 per 5 min per address; token endpoints (refresh, verify, reset, logout) 30 then 1 per 2 s per IP. Passkeys: sign-in options and finish count as login attempts per IP (with an `identifier`, also per identifier); sign-up options count as a registration; the finish calls of sign-up and of adding a passkey, and the start of adding one, use the token-endpoint quota. On `429`, wait `Retry-After` seconds.
