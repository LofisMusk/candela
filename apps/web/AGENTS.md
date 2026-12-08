# apps/web: Web app (TypeScript + WebAssembly)

Read first: [docs/design.md](../../docs/design.md), [docs/keybindings.md](../../docs/keybindings.md), [crates/AGENTS.md](../../crates/AGENTS.md) (wasm).

The web app is the **first client** and the whole of **M1**: one codebase serving a dense desktop layout **and** a mobile-optimised layout, installable as a **PWA**. Until native apps exist, it is how the owner and friends use Candela on their phones. Treat both layouts as first-class, not as a demo.

## Stack

- TypeScript (strict), **SolidJS** (decided), Vite, pnpm. Routing with `@solidjs/router`. State in Solid stores/signals; real-time quotes go into fine-grained stores so only the changed cells update.
- Rust core via `candela-wasm` (built with `wasm-pack`/`wasm-bindgen`): chart on `<canvas>` (WebGPU, WebGL2 fallback), Pine, TA.
- Networking in TS (fetch + WebSocket) against the OpenAPI spec; types generated from `/api/v1/openapi.json`.
- Pine editor: CodeMirror 6 with a Pine language mode (our own grammar) and diagnostics from `candela-wasm`.
- Styling: plain CSS with custom properties from the design tokens. **No Tailwind UI kits or component libraries with their own look.** Build the dense trading UI ourselves.

## Rules

- **Two layouts, one app.** Desktop (≥ 1024 px, pointer: fine): the layout in design.md (top toolbar, left drawing toolbar, right panel with icon rail, bottom panel). Mobile (< 768 px or pointer: coarse): the **mobile layout** from design.md: bottom tab bar (Watchlist, Chart, Trade, Alerts, More), full-bleed chart, bottom sheets for order ticket, indicators, drawing tools and alerts, landscape = full-screen chart. Tablets pick by width. Layout is chosen by components, not just CSS media queries hiding things.
- Mobile rules: touch targets ≥ 44 px, `env(safe-area-inset-*)`, `100dvh`, no hover-only actions, chart gestures (pan, pinch-zoom, long-press crosshair) handled by `candela-chart` through pointer events with `touch-action: none` on the canvas only. Don't imitate iOS Liquid Glass or Material on the web; use our own flat tokens.
- **PWA:** web app manifest (standalone display, theme colours from tokens, our own icons), service worker (Workbox or hand-written) caching the app shell and the WASM, with network-only for the API. Show an "Add to Home Screen" hint on iOS (no install prompt event there). Version updates prompt a reload.
- **Web Push:** subscribe via the Push API after an explicit user action (required on iOS, which only allows push for home-screen PWAs, iOS 16.4+). The server sends with VAPID keys. Chrome on Android delivers through Google's push service, so de-Googled phones use ntfy instead; offer both in Settings → Notifications.
- All shortcuts from the shared keymap on desktop; never steal browser-critical shortcuts without `preventDefault` reasoning.
- Built output is served by `candela-server` (static files), so routes are under `/` with the API under `/api/v1`.
- Passkeys natively via `navigator.credentials` (works in Safari and Chrome on phones too).
- Test on real iOS Safari and Android Chrome (or their simulators) before ticking mobile items in the roadmap.

## Status

- Scaffold: Vite + SolidJS + strict TypeScript + `@solidjs/router`, design tokens generated from `docs/design-tokens.json`, `LayoutSwitch` choosing `DesktopShell` or `MobileShell` (placeholder regions).
- API client (`src/api/`): types generated from the server's OpenAPI document (`schema.ts`, snapshot in `openapi.json`), typed `get`/`post`/... wrapper, RFC 9457 problems as `ApiError` (branch on `code`). Access token in memory only; refresh token in `localStorage` (`candela.refresh_token`); one in-flight refresh per tab plus a Web Lock across tabs, re-reading the stored token inside the lock so a rotated token is never replayed; refresh ahead of expiry and once on 401. Tests in `src/api/client.test.ts`.
- Auth screens (`src/routes/`): login (email or username), register, check-inbox, verify-email and reset-password link landings (token read from the fragment, then removed from the URL), resend verification, forgot password. Centred dense form on desktop, full-screen form with 44 px targets and safe-area insets on phones. `RequireAuth` sends signed-out users to `/login?next=…`; session state in `src/auth/session.ts` follows sign-in/sign-out in other tabs.
- Layout (approved mockup: [docs/mockups/layout.html](../../docs/mockups/layout.html)):
  - `DesktopShell`: top toolbar (account menu, symbol, timeframes, theme, fullscreen), drawing toolbar, chart with range bar and UTC clock, watchlist + symbol details, icon rail, collapsible bottom panel. Typing a letter on the chart opens symbol search, a digit opens the interval box (`4h` + Enter), `Shift+F` toggles fullscreen.
  - `MobileShell`: bottom tabs (Watchlist, Chart, Trade, Alerts, More), full-bleed chart, interval sheet, full-screen symbol search, watchlist edit mode, theme and sign-out under More; landscape on a phone shows only the chart.
  - Controls for features that do not exist yet (drawings, indicators, alerts, paper trading) are visible but disabled.
- Chart (`src/chart/`): `engine.ts` loads `candela-wasm` from `src/wasm-pkg/` and wires pointer, wheel, Safari pinch, keys, resize and an on-demand render loop; `ChartView` loads history from `GET /bars` and applies live bars from the WebSocket (refetches on `lagged`).
- Market data (`src/market/`): REST helpers, one shared WebSocket (`stream.ts`: auth message, re-auth before expiry, reference-counted subscriptions, reconnect with backoff, resubscribe), live quotes store (`quotes.ts`: change against the previous daily close).
- Workspace (`src/state/workspace.ts`): symbol, timeframe, watchlist and theme in `localStorage` until the server has a watchlists API.
- Pending: indicators dialog and Pine editor (need Pine in `candela-wasm`), PWA, app icons, passkeys (M3), account settings page, scrolling back to older history, testing on real iOS Safari and Android Chrome.

Run it (Node 22+, pnpm via corepack; the version is pinned in `package.json`):

```bash
cd apps/web
corepack enable        # once; on Node 25+ install pnpm yourself (npm i -g pnpm)
pnpm install
pnpm dev               # http://localhost:5173, /api is proxied to http://localhost:8080
pnpm typecheck         # tsc --noEmit
pnpm lint              # typecheck + prettier --check
pnpm test              # vitest (node environment)
pnpm build             # output in dist/
pnpm gen:api           # regenerate src/api/schema.ts + openapi.json (needs cargo, no DB)
pnpm wasm              # build the chart engine into src/wasm-pkg (needs Rust, see below)
```

### Chart engine (WASM)

`pnpm wasm` builds `crates/wasm` for `wasm32-unknown-unknown` and runs `wasm-bindgen --target web` into `src/wasm-pkg/` (git-ignored). It needs `rustup target add wasm32-unknown-unknown` and the `wasm-bindgen-cli` version that matches `wasm-bindgen` in `Cargo.lock` (the script checks and prints the install command). Re-run it after changing `crates/chart` or `crates/wasm`; `pnpm wasm --debug` builds faster. Without it the app still builds and runs, and the chart area says the engine is missing. Release and Docker builds must run `pnpm wasm` before `pnpm build`.

`src/styles/tokens.css` is generated (git-ignored) from `docs/design-tokens.json` by `scripts/generate-tokens.ts`; `dev` and `build` run it first. Edit the JSON, never the CSS. Colours are `var(--c-*)`, spacing `var(--space-*)`, radii `var(--radius-*)`. Force a theme with `data-theme="dark|light"` on `<html>`.

### API types

Run `pnpm gen:api` after any server API change and commit `src/api/schema.ts` and `src/api/openapi.json`. By default it builds `scripts/openapi-export`, a tiny standalone crate (not a workspace member) that prints `candela_server::openapi::ApiDoc` without a database, using a copy of the root `Cargo.lock`. `pnpm gen:api --url http://localhost:8080/api/v1/openapi.json` reads a running server instead. Never edit the generated files; add friendly aliases in `src/api/types.ts`.
