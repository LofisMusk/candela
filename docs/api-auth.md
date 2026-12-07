# Auth API (client contract)

All endpoints live under `/api/v1/auth`, take and return JSON, and are described in the OpenAPI document at `GET /api/v1/openapi.json`. This page explains how a client (web app first, native apps later) should use them.

## Errors

Every non-2xx response is an RFC 9457 problem document (`Content-Type: application/problem+json`):

```json
{ "type": "about:blank", "title": "Invalid email/username or password", "status": 401, "code": "invalid_credentials" }
```

Branch on `code`, never on `title`. Codes: `validation_failed` (422, with `errors: [{ field, message }]`), `bad_request` (400, malformed JSON or missing fields), `invalid_credentials` (401), `unauthorized` (401, missing/invalid access token), `invalid_token` (401, bad/used/expired email or refresh token), `email_not_verified` (403), `registration_closed` (403), `username_taken` (409), `rate_limited` (429, with a `Retry-After` header in seconds), `internal` (500).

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
  "user": { "id": "<uuid>", "email": "…", "username": "…", "email_verified": true, "created_at": 1765000000000 }
}
```

- Unknown account and wrong password both give `401 invalid_credentials`. A correct password on an unverified account gives `403 email_not_verified`: offer "resend link".
- Send `Authorization: Bearer <access_token>` on authenticated requests. The access token lives 15 min.
- `POST /refresh` `{ refresh_token }` returns a **new pair** (same shape as login). Refresh tokens are single-use and live 30 days from the last refresh. Replace the stored refresh token every time.
- Replaying an old (already rotated) refresh token is treated as theft and revokes that session. Clients must therefore never run two refreshes for the same session at once; in the web app, serialise refreshes across tabs (for example with the Web Locks API) and share the result.
- `POST /logout` `{ refresh_token }` revokes that session and always answers `204`. The access token stays valid until it expires (max 15 min), so drop it client-side.
- `GET /me` returns the `user` object for the access token.

## Rate limits

Per client IP and, for login and email requests, per account identifier. Defaults: login 10/min per IP and 5 bursts then 1/min per identifier; register 5 then 1 per 2 min per IP; verification/reset emails 5 then 1/min per IP and 3 then 1 per 5 min per address; token endpoints (refresh, verify, reset, logout) 30 then 1 per 2 s per IP. On `429`, wait `Retry-After` seconds.
