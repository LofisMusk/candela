# Architecture

## Goals and constraints

- A handful of users (the owner and friends) on one self-hosted server. Optimise for simplicity and low ops, not for scale.
- Native UI on six targets without Electron. Logic shared through a Rust core so behaviour is identical everywhere.
- Free market data only. Users bring their own provider keys. Delays and gaps in free feeds are acceptable.
- Everything must run from one `docker compose up`.

## Components

```
┌──────────────────────────── client (one per platform) ─────────────────────────────┐
│ Platform UI (SwiftUI / Compose / WinUI 3 / GTK4 / TS)                               │
│   ├── native views: watchlist, symbol search, dialogs, settings, trading panel ...  │
│   └── chart surface (native view hosting a GPU surface)                             │
│                │                                                                    │
│ candela-ffi (UniFFI: Swift, Kotlin, C#)  |  candela-wasm (wasm-bindgen: TS)          │
│                │                         |  GTK4 app links the crates directly        │
│ ┌──────────────▼───────────────────────────────────────────────────────────────┐   │
│ │ candela-client  API client, local cache, WS subscriptions, offline queue      │   │
│ │ candela-chart   chart state, viewport, drawings, hit-testing, wgpu renderer   │   │
│ │ candela-pine    Pine v6 compiler + runtime (client: plots, backtests)         │   │
│ │ candela-ta      ta.* functions                                                │   │
│ │ candela-paper   order/fill simulation (strategy tester, local preview)        │   │
│ │ candela-model   shared types                                                  │   │
│ └───────────────────────────────────────────────────────────────────────────────┘   │
└──────────────────────────────────────────┬──────────────────────────────────────────┘
                                           │ REST (JSON) + WebSocket, JWT access token
┌──────────────────────────────────────────▼──────────────────────────────────────────┐
│ candela-server (axum, tokio)                                                         │
│  auth: email+password (argon2id), username, email verification, reset, passkeys     │
│  sync: watchlists, chart layouts, drawings, indicator configs, Pine script library  │
│  paper: accounts, orders, positions, fills (authoritative, uses candela-paper)      │
│  journal: entries, tags, screenshots (stored on disk or S3-compatible storage)      │
│  market gateway: provider adapters (candela-market), bar cache, tick fan-out        │
│  alerts: price alerts + Pine alertcondition()/alert() evaluated on bar close/tick   │
│  push: ntfy publisher, Web Push + UnifiedPush sender (RFC 8291), opt-in email       │
└──────────────┬───────────────────────────────┬──────────────────────────────────────┘
          PostgreSQL                     Alpaca, Binance, Coinbase, Yahoo, ntfy, SMTP
```

## Key decisions

| Decision | Choice | Why |
|---|---|---|
| Shared core language | Rust | One implementation of Pine, indicators and rendering for every platform, plus the server. Runs as native code and as WASM. |
| Native bindings | UniFFI (Swift, Kotlin), uniffi-bindgen-cs (C#), wasm-bindgen (web), direct linking (GTK4 app is Rust) | Mature, generates idiomatic bindings. |
| Chart rendering | wgpu in `candela-chart`, embedded in a native view | 10k+ candles and many indicators at 120 Hz; identical look everywhere. Text via `glyphon`/`cosmic-text`. |
| Server framework | axum + sqlx + PostgreSQL | Async, typed SQL checked at compile time, simple deploys. |
| Data access | Server is the only component talking to data providers | Keys stay on the server, one cache, alerts can run without clients. |
| Pine execution | Same crate on client (display, backtests) and server (alerts) | Identical results; the server never trusts client-computed signals. |
| Auth tokens | Short-lived JWT access token + rotating refresh token (DB-backed) | Works for native apps and the web; refresh tokens can be revoked. |
| Passkeys | `webauthn-rs` on the server. Native apps run the ceremony in a system web-auth session (ASWebAuthenticationSession, Custom Tabs, WebView2/system browser) on the server's own domain | Self-hosted domains differ per deployment, so we can't rely on app-bundled Associated Domains / Digital Asset Links. |
| Push | ntfy (all platforms; iOS through the ntfy app), UnifiedPush (Android, no Google) and Web Push to the installed PWA | No FCM in our own code. Native iOS apps cannot get background push without APNs; ntfy's iOS app relays through it, and an iOS home-screen PWA gets Web Push without a developer account. |

## Platform surface hosting (chart)

| Platform | Host view | wgpu backend |
|---|---|---|
| iOS / macOS | `UIViewRepresentable` / `NSViewRepresentable` wrapping a `CAMetalLayer`-backed view | Metal |
| Android | `AndroidView` with `SurfaceView` (ANativeWindow) | Vulkan, GLES fallback |
| Windows | `SwapChainPanel` in WinUI 3 | DX12 |
| Linux | GTK4 widget that shows `GdkTexture`s: dmabufs wgpu draws into, or frames copied through memory where that does not work | Vulkan; for copies also GL |
| Web | `<canvas>` | WebGPU, WebGL2 fallback |

The chart crate owns: viewport (time/price scales, zoom, pan, auto-scale, log/percent), series rendering, panes, crosshair, drawings and their hit-testing and handles, indicator plot rendering (`plot`, `plotshape`, `fill`, `bgcolor`, `hline`, `line.*`, `label.*`, `box.*`, `table.*`). Platform code forwards input events (pointer, scroll, pinch, keys) and renders the native chrome around the chart.

### Linux chart surface

Decided by the owner on 23 Dec 2026 after a spike. Panning 10 000 bars at 2560x1394 px on an AMD RX 7900 XTX (Mesa 26.3, GTK 4.24, GTK's default Vulkan renderer):

| | dmabuf (chosen) | copy through memory (fallback) | `GtkGLArea` (dropped) |
|---|---|---|---|
| Main thread per frame, p50 / p95 | 1.7 / 1.9 ms | 15.5 / 19.1 ms | 14.1 / 19.0 ms |
| CPU time per frame | 1.7 ms | 9.0 ms | 6.3 ms |
| Frames per second on a 165 Hz / 60 Hz output | 89 / 60 | 42 / 34 | 42 / 35 |
| Start of the frame to presentation, 165 Hz / 60 Hz | 14 / 7 ms | 29 / 22 ms | 29 / 34 ms |
| Width changing on every frame, main thread | 2.2 ms | 11.2 ms | 9.8 ms |
| Fractional scaling | on the pixel grid | on the pixel grid (same code, not compared) | drawn at the next whole scale and shrunk |
| Without Vulkan or a GPU | no | yes | yes |

- Measured in an off-screen compositor while another program kept the GPU 73–100 % busy: the frame rates are pessimistic, and the times to presentation only compare the three.
- `GtkGLArea` is slow because GTK's Vulkan renderer cannot import its frames and copies them. With GTK's GL renderer it takes 1.9 ms.
- The price of dmabufs: about 650 lines of Vulkan code of our own (`apps/linux/src/host/dmabuf.rs`, the only `unsafe` code of the app), to be checked with every major version of wgpu.
- **Not checked:** NVIDIA, Intel, computers with two GPUs, GTK 4.14 (the oldest we support), Flatpak, latency on a real monitor. The app draws a test frame through GTK at the start and falls back to copying when it comes out wrong, so a driver problem should cost speed, not the chart.

## Data model (server, high level)

`users`, `sessions` (refresh tokens), `passkeys`, `email_tokens`, `provider_credentials` (encrypted with a server key), `workspace_documents` (watchlists and chart layouts: named JSON documents with a version, see [api-workspace.md](api-workspace.md)), `drawings`, `scripts` (user Pine library, versions), `paper_accounts` (currency, starting balance, commission model, leverage, margin rules), `orders`, `fills`, `positions` (derived/materialised), `journal_entries` + `journal_attachments`, `alerts` + `alert_triggers`, `notification_settings` (channel switches, ntfy topic), `push_subscriptions` (Web Push and UnifiedPush endpoints + keys), `push_vapid_keys`, `bars_cache`.

Schemas are owned by the server workstream; see `server/migrations`.

## API

- REST under `/api/v1`, JSON, documented with OpenAPI (generated with `utoipa`, served at `/api/v1/openapi.json`).
- `GET /healthz` (no sign-in): `{ status: "ok", version, commit? }`. `commit` is the git commit the server was built from (full hash), left out when the build did not say. Images get it, for the server and the web app, from the build argument `CANDELA_COMMIT`.
- WebSocket at `/api/v1/ws`: one multiplexed socket per client. Market data uses `subscribe`/`unsubscribe` messages per symbol with optional bar timeframes (see [api-market.md](api-market.md)); paper accounts and alerts will add their own messages on the same socket.
- What a user works with is synced the same way everywhere: watchlists, layouts, drawings and scripts have a version, writes need `If-Match`, the WebSocket says what changed, and clients keep a cache for offline use and merge. Contracts: [api-workspace.md](api-workspace.md), [api-drawings.md](api-drawings.md), [api-scripts.md](api-scripts.md).
- The web app and `candela-client` are generated or hand-written against that spec. **API changes go through the server workstream** and must update the spec.

## Security notes

- Passwords: argon2id. Rate limiting on auth endpoints. Email enumeration-safe responses.
- Provider keys: encrypted at rest with XChaCha20-Poly1305 using a key from `CANDELA_SECRET_KEY`; never returned to clients after saving (only masked).
- Registration can be disabled (`CANDELA_REGISTRATION=closed`); invite-only mode is not planned for now.
