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
  market/          gateway: provider keys (crypto, credentials), provider instances
                   (providers), bar cache (cache), live bar aggregation (live), fan-out (hub)
  ws.rs            WebSocket multiplexer
server/migrations/ NNNN_description.sql (forward-only)
```

## Configuration (env)

`CANDELA_BIND` (default `0.0.0.0:8080`), `CANDELA_PUBLIC_URL`, `DATABASE_URL`, `CANDELA_SECRET_KEY` (base64, 32 bytes), `CANDELA_JWT_SECRET`, `CANDELA_REGISTRATION` (`open|closed`, default `open` with email verification), `CANDELA_NATIVE_REDIRECT_URIS` (comma-separated, exact match, default `candela://auth`), `CANDELA_TRUST_PROXY` (use `X-Forwarded-For` for rate limiting), `CANDELA_VAPID_PRIVATE_KEY` (+ optional, checked `CANDELA_VAPID_PUBLIC_KEY`; unset = generated once and stored encrypted), `CANDELA_VAPID_SUBJECT` (default `CANDELA_PUBLIC_URL`), `CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS`, `SMTP_HOST` (unset = emails go to the log), `SMTP_TLS` (`starttls|tls|none`), `SMTP_PORT`, `SMTP_USER`, `SMTP_PASSWORD`, `SMTP_FROM`, `CANDELA_NTFY_URL` (unset = no ntfy channel), `CANDELA_NTFY_PUBLIC_URL`, `CANDELA_NTFY_TOKEN`, `CANDELA_DATA_DIR` (default `./data`; journal attachments in `attachments/` below it), `CANDELA_ATTACHMENT_MAX_SIZE` (default `10MiB`), `CANDELA_ATTACHMENT_QUOTA` (per user, default `1GiB`), `RUST_LOG`. Document every new variable in `deploy/.env.example` and docs/self-hosting.md.

## Rules

- **API is a contract.** Version under `/api/v1`. Every endpoint is in the OpenAPI spec. Every `#[utoipa::path]` sets an explicit, unique `operation_id` (`verb_noun`, e.g. `delete_journal_entry`): client generators refuse duplicates and the default, the handler's function name, collides (`openapi::tests::operation_ids_are_unique`). Renaming one changes generated client names, so regenerate the clients (`pnpm gen:api` in `apps/web`). Breaking changes need a new version or coordination with all clients.
- Auth endpoints: rate-limited, constant-time comparisons, enumeration-safe responses ("if the email exists, we sent a link").
- Passkeys: the WebAuthn RP ID = the host of `CANDELA_PUBLIC_URL`. Native apps run the ceremony through a system web-auth session against the server-rendered page `GET /api/v1/auth/native/passkey`, which then redirects to `candela://auth?code=…` (exchanged for tokens with PKCE at `POST /api/v1/auth/native/token`).
- Migrations are forward-only, and each is reviewed for locking on large tables (`bars_cache`).
- Integration tests use a real PostgreSQL (`sqlx::test`). CI has a Postgres service. Locally, `DATABASE_URL` must point at a PostgreSQL where the user may create databases; without it the server's integration tests fail.
- Queries use the checked `sqlx::query!` macros. After adding or changing a query or migration, run `sqlx migrate run` and `cargo sqlx prepare -- --all-targets` in `server/` against a dev database (`cargo install sqlx-cli --no-default-features --features postgres,rustls`) and commit `server/.sqlx/`. CI and Docker builds compile offline from it (`SQLX_OFFLINE=true`).
- The library (`src/lib.rs`) holds the router and state; `main.rs` only wires config, DB and the listener. Tests drive `candela_server::router` directly.
- Errors are RFC 9457 problem documents with a stable `code` (`error.rs`). New error codes are an API change.
- The image is built from `server/Dockerfile` with the **repo root** as context.

## Status

- Done: env config validated at startup (`config.rs`), PostgreSQL pool + embedded migrations (`db.rs`, `migrations/0001_auth.sql`: `users`, `sessions`, `email_tokens`), auth under `/api/v1/auth` (register, verify-email, resend-verification, login by email or username, refresh with rotation and reuse detection, logout, forgot/reset password, me), SMTP or log mailer, in-memory per-IP and per-account rate limiting, OpenAPI at `/api/v1/openapi.json`. Client contract: [docs/api-auth.md](../docs/api-auth.md).
- Done (market gateway): `migrations/0002_market.sql` (`provider_credentials`, `bars_cache`, `bars_cache_ranges`); provider keys CRUD under `/api/v1/providers` (XChaCha20-Poly1305, row-bound associated data, masked responses); `GET /api/v1/bars` with the PostgreSQL bar cache (complete-range tracking, only closed bars stored, Alpaca → Yahoo fallback); `GET /api/v1/symbols` and `/symbols/resolve`; WebSocket `/api/v1/ws` with one upstream per symbol (one per user for Alpaca), server-side bars for every timeframe, reconnect with backoff. Client contract: [docs/api-market.md](../docs/api-market.md). Tests swap providers via `AppState::with_providers` and a mock `ProviderFactory`.
- Done (journal attachments): images on the local data volume, see "Journal attachment notes".
- Done (paper trading + journal): `migrations/0003_paper.sql` (`paper_accounts`, `paper_events`: the engine's event log, the only source of truth) and `0004_journal.sql` (`journal_entries`); `/api/v1/paper/accounts…` (accounts CRUD, reset, deposit/withdraw, orders incl. OCO/brackets, modify, cancel, positions and close, fills and event-log pages) and `/api/v1/journal/entries…`; WebSocket `account_subscribe` pushes `account_events` + `account`. Client contract: [docs/api-paper.md](../docs/api-paper.md).
- Done (drawings sync): `migrations/0006_drawings.sql` (`chart_drawings`: one JSONB array per user and symbol with a `version`); `/api/v1/drawings` (list symbols, get/put/delete a symbol's drawings with `ETag`/`If-Match`), WebSocket `drawings_subscribe` → `drawings_changed`. See "Drawings notes". Client contract: [docs/api-drawings.md](../docs/api-drawings.md).
- Done (passkeys): `migrations/0008_passkeys.sql` (`passkeys`; `users.password_hash` nullable for passwordless accounts); `/api/v1/auth/passkeys…` (add, list, rename, delete with the last-credential guard; sign-in usernameless and by username/email; passwordless sign-up); `UserResponse.has_password`. See "Passkey notes". Client contract: [docs/api-auth.md](../docs/api-auth.md#passkeys).
- Done (native passkey sign-in): `GET /api/v1/auth/native/passkey` (server-rendered page for system web-auth sessions), `POST /api/v1/auth/native/passkey/login` (verified passkey → redirect with a one-time code), `POST /api/v1/auth/native/token` (code + PKCE verifier → token pair); no migration. See "Passkey notes". Client contract: [docs/api-auth.md](../docs/api-auth.md#native-apps).
- Done (push): `migrations/0007_push.sql` (`notification_settings`, `push_subscriptions`, `push_vapid_keys`); `push::Notifier` (`state.push`) delivers to ntfy, Web Push, UnifiedPush and opt-in email; `/api/v1/notifications…` (settings, ntfy topic rotation, VAPID public key, subscriptions, test notification). See "Push notes". Client contract: [docs/api-notifications.md](../docs/api-notifications.md).
- Done (alerts): `migrations/0009_alerts.sql` (`alerts` with a `revision`, `alert_triggers`: the trigger log with the delivery report); `alerts::Alerts` (`state.alerts`) runs every active alert on live data and delivers through `Notifier::send`; `/api/v1/alerts…` (CRUD, pause, resume, per-alert triggers, log across alerts), WebSocket `alerts_subscribe` → `alert_triggered` / `alert_state` / `alert_deleted`. See "Alerts notes". Client contract: [docs/api-alerts.md](../docs/api-alerts.md).
- Not yet: CORS (the web app is served same-origin; add when needed), admin endpoints, Coinbase adapter, verifying keys with the provider on save, single-flight for concurrent identical history fetches, cache eviction (`bars_cache` grows with use), metrics.

## Market gateway notes

- `market::Gateway` owns the provider factory, the per-user instance cache (invalidated on key changes) and the `hub`. Keyed instances are cached per user; decrypt failures (changed `CANDELA_SECRET_KEY`) count as "no keys" and are logged.
- `market::cache` keeps pure range logic (`missing`, `merge`, `cacheable_end`) separate from SQL; writes of one series are serialised with `pg_advisory_xact_lock`.
- `market::hub`: never `.await` while holding its `std` mutex. Channels have generation ids so a stale `Subscription` drop never decrements a newer channel.

## Paper trading notes

- `paper::Paper` (in `AppState`, started by `AppState::with_providers` when a Tokio runtime exists) keeps every account in memory as a `candela_paper::Engine` inside a `Slot` (`tokio` mutex). It loads all accounts at startup (`Engine::restore` from `paper_events`) and lazily on first access. **One server process per database**: replicas would each run their own engines.
- Every change goes through `Paper::commit`: append the engine's pending events (one `INSERT … UNNEST`), then update feeds and push. If the insert fails, the account is reloaded from the log, so memory never runs ahead of the database. Command handlers always commit, even when the command returned an error (an engine command may have emitted events before failing).
- Feeds: one task per (user, symbol) with open orders or positions, joining the hub channel the user would see (`Gateway::resolve`: own Alpaca keys or the Yahoo fallback) and feeding **trades** to `Engine::on_tick` (tick time clamped to the account's last event time). Feeds stop through a dropped `oneshot` (never `abort`, which could cut a commit in half) and resubscribe when the hub closes the channel. Marks are not persisted: after a restart positions are valued at their average price until the next trade.
- Day orders: `paper::session::day_order_expiry` (end of the instrument's session; 24x7 → midnight in its timezone); the sweeper (every 15 s, `Paper::expire_due`) expires each order on its own with `Engine::expire_order`.
- The engine's wire types have no utoipa derive: `paper::schema` mirrors them for OpenAPI and a unit test round-trips real engine values (covering every event type) through the mirrors.

## Journal attachment notes

- `migrations/0005_journal_attachments.sql` (`journal_attachments`: metadata, owner, sha256); bytes in `$CANDELA_DATA_DIR/attachments/<uuid>` (`journal::storage::Store`). Paths are built only from server-generated UUIDs. Endpoints in `journal::attachments`; client contract in [docs/api-paper.md](../docs/api-paper.md#attachments).
- Type detection is by magic bytes (`storage::sniff`); the DB `CHECK` lists the same MIME types as `ImageType::mime`.
- Upload: stream into `.tmp/<uuid>.part` (size limit enforced while streaming, plus a route `DefaultBodyLimit`), then in one transaction lock the entry row (`FOR UPDATE`), take the per-user advisory lock (quota), insert the row, `fsync` + rename the file, commit; a failed commit removes the file. Entry delete locks the same row, deletes the attachment rows, commits, then removes the files. Any crash leaves at most an orphan file.
- `Store::sweep` removes UUID-named files without a row (and stale temp files) older than the grace period (1 h). The binary starts it hourly (`start_sweeper` in `main.rs`, not in `AppState`: a background query on every test pool slows `sqlx::test` cleanup by ~30 s). Tests call `sweep` directly; each `TestApp` gets its own temp `CANDELA_DATA_DIR`.
- User deletion (no endpoint yet) cascades the rows; the sweep then removes the files.

## Passkey notes

- `auth::passkeys` (handlers) and `auth::challenges` (ceremony state). `AppState::webauthn` is built from `CANDELA_PUBLIC_URL` (`passkeys::relying_party`: RP ID = host, origin = its origin, RP name "Candela"); `None` when the host cannot be an RP ID (IP address), then every endpoint answers `503 passkeys_unavailable`.
- Ceremony state lives in memory (`Challenges`: 5.5 min TTL, single-use `take`, capped at 20 000 in flight), like the rate limiter: one process per database, and webauthn-rs state stays out of the DB (no `danger-allow-state-serialisation`). A restart only expires ceremonies in flight.
- Each row stores webauthn-rs's `Passkey` as JSONB plus the raw `credential_id` (unique across accounts). The WebAuthn user handle is `users.id`; passwordless sign-up picks the id at the start and inserts the user with it at the finish.
- Sign-in locks the passkey row (`FOR UPDATE`), verifies with webauthn-rs defaults (user verification required; a counter that does not increase is `CredentialPossibleCompromise` → `401`), then stores the updated counter/backup flags via `Passkey::update_credential`. Discoverable sign-in checks that the credential belongs to the user handle the authenticator returned.
- `start_passkey_registration` asks for a non-resident key; we patch the client options to `residentKey: "preferred"` so platform providers and capable keys create discoverable credentials (verification does not depend on it).
- Sign-in by identifier answers unknown accounts (and accounts without passkeys) with a decoy `allowCredentials` entry: base64url SHA-256 of a label, `CANDELA_SECRET_KEY` and the identifier, so it is stable per identifier. Best effort: the number of entries and their transports can still differ from a real account.
- Last-credential guard: `DELETE /passkeys/{id}` locks the user row, then refuses (`409 last_credential`) when the account has no password and no other passkey. Reset-password keeps passkeys.
- Tests: `tests/passkeys.rs` drives the real router with webauthn-authenticator-rs's `SoftPasskey`. It cannot store discoverable credentials, so the test wrapper plays the platform: it offers its own credentials and adds the user handle to the assertion.
- Known gap (pre-existing, also for passwords): someone can sign up with another person's unverified email; if that person later registers and opens the verification link, the first sign-up's credentials (password or passkey) stay on the account. A later fix could drop the credentials of an unverified account when its email gets verified through a new sign-up.
- Native flow (`auth::native`): OAuth-style authorization code + PKCE (S256 only). Apps open `GET /api/v1/auth/native/passkey?redirect_uri&state&code_challenge&code_challenge_method=S256` in ASWebAuthenticationSession / Custom Tabs / the system browser; the page (same origin, so the RP ID matches) runs the existing ceremonies and finishes sign-in at `POST /native/passkey/login`, which shares `passkeys::verify_login` with `finish_login` and returns `redirect_uri?code=…&state=…` instead of tokens; `POST /native/token` `{ code, code_verifier }` creates the session.
  - The page is under `/api/v1`, not `/auth/passkey` as first planned: the web app's service worker (`apps/web/src/sw/routing.ts`) answers every same-origin navigation outside `/api` and `/healthz` with the SPA shell, so a top-level page would be replaced wherever the PWA is installed in the same browser profile (Custom Tabs, Safari-backed sessions).
  - `redirect_uri` must equal one of `CANDELA_NATIVE_REDIRECT_URIS` exactly (checked when the page renders and again at the finish, before the challenge is used); the redirect is built from the configured string, and a rejected request gets an HTML error page that never redirects.
  - Page (`native/page.rs`, `page.js`, `page.css`): plain HTML, one inline script and stylesheet allowed by SHA-256 in the CSP (`default-src 'none'`, `connect-src 'self'`, `frame-ancestors 'none'`, `form-action 'none'`, `base-uri 'none'`), computed once from the `include_str!` sources, so editing them needs no hash update. Query values are HTML-escaped into `data-*` attributes. The script mirrors the web app's WebAuthn JSON encoders (`apps/web/src/auth/webauthn.ts`).
  - Codes (`native::codes::NativeCodes`): 32 random bytes, in memory keyed by `SHA-256(code)` (like `Challenges`: one process per database, a restart only means "sign in again"), 60 s TTL, capped at 10 000, single-use: `take` removes the code before the verifier is checked, so a wrong verifier burns it. `400 invalid_grant` for every failure. `expire_all` exists for the expiry integration test.
  - Tests: `tests/native_auth.rs` (page CSP and hashes, escaping, error pages without redirect, by-username and usernameless sign-in + exchange, replay, wrong verifier, expiry, bad redirect/PKCE at the finish, configured redirect URIs). The software authenticator wrapper moved to `tests/common/authenticator.rs`.

## Drawings notes

- `drawings.rs`: the server never parses drawings into chart types (`candela-chart` pulls in wgpu); `validate` checks the shape only and keeps unknown kinds and newer format versions, so an older server does not lose what a newer app wrote. Keep its version-1 kinds in step with `DrawingKind` in `crates/chart/src/drawings/model.rs`.
- Concurrency is a compare-and-set in one statement: `INSERT … ON CONFLICT DO NOTHING` for version 0, `UPDATE … WHERE version = $expected` otherwise; no row back means a conflict, answered with the current version in `ETag`. Clearing keeps the row so versions stay monotonic (no ABA when a symbol is deleted and drawn again).
- `drawings::Notifier` (in `AppState`): per-user `broadcast` channels, dropped when a send finds no receiver. The WebSocket subscribes only after `drawings_subscribe` (opt-in, so older clients never see the new message types).
- The symbol limit counts other non-empty documents before writing; two concurrent first writes on new symbols can exceed it by one (accepted).

## Push notes

- `push::ece`: RFC 8291 / RFC 8188 `aes128gcm`, one record, shared by Web Push and UnifiedPush (they differ only in `kind`). Tested against the RFC 8291 appendix A vector; `ece::decrypt` is the device side, used by tests. Built on RustCrypto (`p256` 0.14 already in the tree via `jsonwebtoken`, `hkdf`, `aes-gcm`); no Web Push crate (they pull OpenSSL or `jwt-simple`).
- `push::vapid`: ES256 JWT signed with `p256::ecdsa` (`aud` = the endpoint's origin, 12 h). Keys from env, else `push_vapid_keys` (one row, private key sealed with `SecretBox::seal_with`, associated data `candela/vapid/v1`), loaded lazily into a `tokio::sync::OnceCell` (errors are not cached). A stored key that does not decrypt is an error, never silently replaced: replacing it would break every subscription.
- `push::net`: users register endpoints the server POSTs to, so it is an SSRF surface. `EndpointPolicy::check` (https, no credentials, no private IP literals or `localhost`) runs at registration and again at send; the push client resolves names through `PublicResolver` (drops non-public addresses) and never follows redirects. Hosts of the configured ntfy server are trusted. Logs and errors show the origin only (`net::redact`); `reqwest` errors are mapped to fixed messages because their `Display` includes the URL.
- `push::notifier`: channels and devices run concurrently (`join_all`); `retry` backs off on network errors, `408`, `429`, `5xx` (honours `Retry-After` up to `backoff_max`); `404`/`410` deletes the subscription. Per-user token bucket in its own `RateLimiter` (30 burst, 1 per 6 s). Tests build their own `Notifier` with `NotifierOptions` (ms backoff) against wiremock; `CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS=true` lets endpoints point at `127.0.0.1`.
- Queries read `users.email` as `"email?"` so a nullable email (passwordless passkey accounts) does not change their types.

## Alerts notes

- `alerts::model` (wire types, validation; Pine sources compiled with `candela_pine::compile`, inputs checked like the web build's `compilePine` inputs, `alert()` calls found from lexer tokens since Pine has no metadata for them), `alerts::eval` (pure: `PriceEval`, `PineEval`, the frequency `Gate`, `Evaluator`), `alerts::runner` (one task per active alert), `alerts::handlers` (REST).
- **One task per active alert.** It resolves the symbol as the alert's owner sees it (`Gateway::resolve`, own keys or the Yahoo fallback) and joins that hub channel with the alert's timeframe, so alerts, charts and paper feeds on a symbol share one upstream subscription and one aggregator per timeframe. It seeds the aggregator (`Gateway::seed`, moved out of `ws.rs`), warms the evaluator from `Gateway::last_bars` (Pine: `AlertsOptions::warmup_bars`, default 1000; price: what the condition needs), then evaluates the timeframe's bar updates. At most `warmup_concurrency` (4) warm-ups run at once, so a restart does not hit providers with every alert together. When the hub closes the channel (keys changed) the task resolves again; resolution and history errors retry with backoff (5 s → 5 min).
- **Bar semantics** (both evaluators): forming updates are evaluated as ticks, `closed` updates confirm the bar; a bar without a final update is confirmed by the next one; older bars are ignored. Pine: `Runtime::update(bar, true)` on every close (the runtime discards the output of implicit confirmations). Pine runs in `spawn_blocking`; when it falls behind, forming updates of the same bar are coalesced (price alerts see every tick).
- **Writes are conditional on `revision`.** Every API write bumps it; the engine's writes (trigger, `triggered`, `expired`, paused with an error) use `WHERE id = $1 AND revision = $2 AND state = 'active'`, so a task still running an outdated version writes nothing and stops. The trigger is one statement (`UPDATE alerts … RETURNING` + `INSERT INTO alert_triggers`). `Alerts::sync` ignores rows not newer than the running task (startup load races with the create handler), and tasks carry a unique sequence number so a replaced task never removes its successor.
- **Delivery** is a spawned task per trigger (`Notifier::send` waits for retries) that stores the `push::Report` in `alert_triggers.delivery`. Title = the alert's name or `SYMBOL: condition`; body = the message; url `/?symbol=…&interval=…&alert=…`; tag `alert-<id>` (a newer trigger replaces the older notification).
- Frequency state survives restarts: the gate starts from the latest trigger's bar time and wall time.
- Pine limits per alert: `Limits::default()` with a 250 ms time budget per update (clock injected). A runtime error, including exceeding a limit, pauses the alert with `error`.
- **One server process per database**: replicas would each evaluate every alert.
- Tests: `alerts::eval` unit tests (every price condition and frequency on exact bar/tick sequences, Pine alertcondition and alert() on recorded bars), `tests/alerts.rs` (API, mock streams via `MockProvider::minute`/`set_history`, restart warm-up with a second `TestApp` on the same pool, runaway script, expiry, WebSocket notices, delivery to a wiremock ntfy).
