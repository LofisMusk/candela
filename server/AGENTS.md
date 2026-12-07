# server/: candela-server

Read first: [docs/architecture.md](../docs/architecture.md), [docs/self-hosting.md](../docs/self-hosting.md).

## Stack

axum, tokio, sqlx (PostgreSQL, compile-time-checked queries; commit the `.sqlx/` offline data so CI builds without a DB), tower-http (tracing, CORS, compression), `utoipa` (OpenAPI), `argon2`, `jsonwebtoken`, `webauthn-rs`, `lettre` (SMTP), `chacha20poly1305` (provider-key encryption), `reqwest` (ntfy, UnifiedPush, GitHub imports).

## Layout (target)

```
server/src/
  main.rs          bootstrap, config, graceful shutdown
  config.rs        env-based config (CANDELA_*), validated at startup
  db.rs            pool + migrations (sqlx::migrate!, run on startup)
  error.rs         ApiError -> JSON problem responses
  auth/            register, login, refresh, verify email, reset password, passkeys
  users/  watchlists/  layouts/  drawings/  scripts/
  paper/  journal/  alerts/  push/
  market/          gateway: per-user provider instances, bar cache, WS fan-out
  ws.rs            WebSocket multiplexer
server/migrations/ NNNN_description.sql (forward-only)
```

## Configuration (env)

`CANDELA_BIND` (default `0.0.0.0:8080`), `CANDELA_PUBLIC_URL`, `DATABASE_URL`, `CANDELA_SECRET_KEY` (base64, 32 bytes), `CANDELA_JWT_SECRET`, `CANDELA_REGISTRATION` (`open|closed`, default `open` with email verification), `CANDELA_TRUST_PROXY` (use `X-Forwarded-For` for rate limiting), `CANDELA_VAPID_PUBLIC_KEY` + `CANDELA_VAPID_PRIVATE_KEY` (Web Push, M3), `SMTP_HOST` (unset = emails go to the log), `SMTP_TLS` (`starttls|tls|none`), `SMTP_PORT`, `SMTP_USER`, `SMTP_PASSWORD`, `SMTP_FROM`, `CANDELA_NTFY_URL`, `RUST_LOG`. Document every new variable in `deploy/.env.example` and docs/self-hosting.md.

## Rules

- **API is a contract.** Version under `/api/v1`. Every endpoint is in the OpenAPI spec. Breaking changes need a new version or coordination with all clients.
- Auth endpoints: rate-limited, constant-time comparisons, enumeration-safe responses ("if the email exists, we sent a link").
- Passkeys: the WebAuthn RP ID = the host of `CANDELA_PUBLIC_URL`. Native apps run the ceremony through a system web-auth session against `/auth/passkey` pages served by the server, which then redirect to `candela://auth?code=…` (exchanged for tokens with PKCE).
- Migrations are forward-only, and each is reviewed for locking on large tables (`bars_cache`).
- Integration tests use a real PostgreSQL (`sqlx::test`). CI has a Postgres service. Locally, `DATABASE_URL` must point at a PostgreSQL where the user may create databases; without it the server's integration tests fail.
- Queries use the checked `sqlx::query!` macros. After adding or changing a query or migration, run `sqlx migrate run` and `cargo sqlx prepare -- --all-targets` in `server/` against a dev database (`cargo install sqlx-cli --no-default-features --features postgres,rustls`) and commit `server/.sqlx/`. CI and Docker builds compile offline from it (`SQLX_OFFLINE=true`).
- The library (`src/lib.rs`) holds the router and state; `main.rs` only wires config, DB and the listener. Tests drive `candela_server::router` directly.
- Errors are RFC 9457 problem documents with a stable `code` (`error.rs`). New error codes are an API change.
- The image is built from `server/Dockerfile` with the **repo root** as context.

## Status

- Done: env config validated at startup (`config.rs`), PostgreSQL pool + embedded migrations (`db.rs`, `migrations/0001_auth.sql`: `users`, `sessions`, `email_tokens`), auth under `/api/v1/auth` (register, verify-email, resend-verification, login by email or username, refresh with rotation and reuse detection, logout, forgot/reset password, me), SMTP or log mailer, in-memory per-IP and per-account rate limiting, OpenAPI at `/api/v1/openapi.json`. Client contract: [docs/api-auth.md](../docs/api-auth.md).
- Not yet: passkeys (M3), CORS (the web app is served same-origin; add when needed), admin endpoints, market gateway.
