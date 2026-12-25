# Architecture

## Goals and constraints

- A handful of users (the owner and friends) on one self-hosted server. Optimise for simplicity and low ops, not for scale.
- Native UI on the phones; on the desktops (macOS, Windows, Linux) the web app inside a thin native shell around the system's own web view (owner, Dec 2026; see [Desktop apps](#desktop-apps)). No Electron and no bundled browser engine. Logic shared through a Rust core so behaviour is identical everywhere.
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
| Native bindings | UniFFI (Swift, Kotlin), wasm-bindgen (web); the desktop shells need none | Mature, generates idiomatic bindings. |
| Chart rendering | wgpu in `candela-chart`, embedded in a native view | 10k+ candles and many indicators at 120 Hz; identical look everywhere. Text via `glyphon`/`cosmic-text`. |
| Server framework | axum + sqlx + PostgreSQL | Async, typed SQL checked at compile time, simple deploys. |
| Data access | Server is the only component talking to data providers | Keys stay on the server, one cache, alerts can run without clients. |
| Pine execution | Same crate on client (display, backtests) and server (alerts) | Identical results; the server never trusts client-computed signals. |
| Auth tokens | Short-lived JWT access token + rotating refresh token (DB-backed) | Works for native apps and the web; refresh tokens can be revoked. |
| Passkeys | `webauthn-rs` on the server. Native apps run the ceremony in a system web-auth session (ASWebAuthenticationSession, Custom Tabs, WebView2/system browser) on the server's own domain | Self-hosted domains differ per deployment, so we can't rely on app-bundled Associated Domains / Digital Asset Links. |
| Push | ntfy (all platforms; iOS through the ntfy app), UnifiedPush (Android, no Google) and Web Push to the installed PWA | No FCM in our own code. Native iOS apps cannot get background push without APNs; ntfy's iOS app relays through it, and an iOS home-screen PWA gets Web Push without a developer account. |

## Desktop apps

The owner wants the desktop apps to look and work like the web app, plus chart tabs and more than one window (Dec 2026). Rebuilding the web's desktop layout natively three times would leave them behind the web for good, and Electron is too big, too unstable and a long chain of dependencies. So each desktop app is a **thin native shell around the system's own web view**, showing the web app:

| Platform | Web view | Shell |
|---|---|---|
| macOS | WKWebView (WebKit, WebGPU since macOS 26) | Swift / AppKit, `apps/apple` (target `Candela-macOS`) |
| Windows | WebView2 (Edge's engine, part of Windows 11) | C# / WinUI 3, `apps/windows` |
| Linux | WebKitGTK 6 (WebGL2 when WebGPU is missing) | Rust / GTK 4, `apps/linux` |

- **What it shows.** The server's own web app (`https://<server>/`, the build the browser gets), not a copy in the package (provisional, confirm with owner): UI, API and server always have the same version, the app is on the API's origin (no CORS, the CSP as it is) and the package holds only the shell. The shell asks for the server once (default `candelatrade.online`) and keeps it. Offline it shows its own short page with "Try again".
- **What the shell adds.** Windows (⌘N / Ctrl+N, each its own web view sharing one website data store, so one session for all of them, as tabs of a browser do), a menu with app commands (windows, server, reload, page zoom, full screen) and editing, remembered window frames, the app icon, updates (Sparkle on macOS, Velopack on Windows, Flatpak on Linux) and later native notifications. Keys reach the page first, as in a browser, so the web app's shortcuts ([keybindings.md](keybindings.md)) work unchanged.
- **Tabs** are the web app's (owner, Dec 2026): a strip of tabs in the desktop layout, one tab per layout document (`/api/v1/layouts`, [api-workspace.md](api-workspace.md)), the same in every shell and in browsers. Which tabs are open is kept per window (`sessionStorage`, so a reload keeps them), and the last saved list starts a new window. Dragging a tab out of the window (or "Move to New Window" in its menu) asks the shell for a new window with that layout; in a browser it opens a browser tab. The new window opens `/?layout=<id>` and shows only that tab.
- **Bridge.** The web app finds the shell through `window.candelaShell` (set by a user script of the shell) and talks to it with small typed JSON messages (`{ v: 1, type: "openWindow", path }`, where `path` is an app path such as `/?layout=<id>`, taken relative to the server's address, so it already includes the web app's base): `window.webkit.messageHandlers.candela` on WebKit, `chrome.webview.postMessage` on WebView2. The shell accepts messages only from the server's origin and the main frame, and the web app works the same without a shell (`apps/web/src/shell.ts`: `desktopShell()`, `openAppWindow()`).
- **Limits.** Passkeys inside a web view need the domain tied to the app, which self-hosted servers cannot do: sign in with the password, or with a passkey through the system browser (`candela://` callback, as the phones do). Web Push does not reach web views: the shell will show alerts as native notifications through the bridge.
- The phones (iOS, Android) stay native.

## Platform surface hosting (chart)

| Platform | Host view | wgpu backend |
|---|---|---|
| iOS / macOS | `UIViewRepresentable` / `NSViewRepresentable` wrapping a `CAMetalLayer`-backed view | Metal |
| Android | `AndroidView` with `SurfaceView` (ANativeWindow) | Vulkan, GLES fallback |
| Windows | the web app's `<canvas>` in WebView2 ([Desktop apps](#desktop-apps)) | WebGPU, WebGL2 fallback |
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
