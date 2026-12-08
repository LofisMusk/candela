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
  - `DesktopShell`: top toolbar (account menu, symbol, timeframes, theme, fullscreen), drawing toolbar, chart with range bar (`1D` … `All`: each switches to a fitting timeframe and shows that period, `src/market/ranges.ts`) and UTC clock, watchlist + symbol details, icon rail, collapsible bottom panel. Typing a letter on the chart opens symbol search, a digit opens the interval box (`4h` + Enter), `Shift+F` toggles fullscreen.
  - `MobileShell`: bottom tabs (Watchlist, Chart, Trade, Alerts, More), full-bleed chart, interval sheet, full-screen symbol search, watchlist edit mode, theme and sign-out under More; landscape on a phone shows only the chart.
  - Controls for features that do not exist yet (drawings, alerts, paper trading) are visible but disabled.
- Chart (`src/chart/`): `engine.ts` loads `candela-wasm` from `src/wasm-pkg/` and wires pointer, wheel, Safari pinch, keys, resize, taps (for status lines) and an on-demand render loop, plus typed wrappers for the Pine/indicator API; the canvas cursor follows `cursorAt`. `ChartView` loads history from `GET /bars`, applies live bars from the WebSocket (refetches on `lagged`), sets the script context from the resolved instrument (`scriptContext.ts`) and pages older history when the engine asks (`history.ts`: one request at a time, `to = oldest − 1`, cancelled on symbol/timeframe change, an empty page ends history, failures wait 1 s doubling to 30 s before `historyRequestFailed`).
- Indicators (`src/pine/`): the store (`store.ts`) is the source of truth and the chart a projection of it (`chart/indicatorSync.ts` maps store uids to engine ids and re-applies everything on mount). Persisted in `localStorage` (`storage.ts`): `candela.pine.v1` holds user scripts and the indicators per workspace (`default` until layouts exist); a newer `version` opens read-only instead of being overwritten. Settings forms are built from `PineInput` (`inputs.ts`: groups, `inline` rows, options, min/max/step, colours with opacity); the engine reports unset `min/max/step` as `null` and unset `group/inline/tooltip` as `""`. Only the Inputs tab exists (no Style/Visibility tabs yet) and `confirm` inputs are not asked for.
  - Desktop: Indicators dialog (toolbar button or `/`): search, categories from the built-in library, My scripts, "on chart" badges. Clicking a status line opens a menu (Settings…, Hide/Show, Edit source / Open source as a copy, Remove). Settings apply live; Cancel restores, Defaults resets.
  - Pine editor (`PineEditor.tsx`, lazy chunk) in the bottom panel (`Mod+E`; tab, height and open state in `candela.desktop-panel.v1`): CodeMirror 6 with our own Pine v6 grammar (`language.ts`, colours from `syntax.*` tokens), lint markers from `compilePine` (300 ms), new/open/save/rename/delete, `.pine` import/export, GitHub/Gist URL import (`importUrl.ts`, fetched in the browser; tradingview.com refused), built-ins open as a copy, Add/Update on chart (`Mod+Enter`), `Mod+S` saves. The unsaved draft is kept in `candela.pine-editor.v1`.
  - Phones: `fx` opens the indicators sheet (with an "On chart" tab), tapping a status line opens an action sheet, settings are a full-screen sheet (Cancel/Done), and More → Pine scripts lists user scripts (paste, file, link import; view source, export, delete, add or update on chart). No code editor on phones.
- Market data (`src/market/`): REST helpers, one shared WebSocket (`stream.ts`: auth message, re-auth before expiry, reference-counted subscriptions, reconnect with backoff, resubscribe), live quotes store (`quotes.ts`: change against the previous daily close).
- Workspace (`src/state/workspace.ts`): symbol, timeframe, watchlist and theme in `localStorage` until the server has a watchlists API.
- PWA (`src/pwa/`, `src/sw/`, `scripts/pwa-plugin.ts`): manifest and theme-color metas from the design tokens, hand-written service worker (see "PWA" below), "New version available · Reload" prompt, offline banner and an offline state on the sign-in check, "Install app" in the desktop account menu and under More on phones (`beforeinstallprompt`), a one-time dismissible "Add to Home Screen" hint in iOS Safari (never inside the installed app). Tested in the iOS Simulator (Safari and the installed app) and Chrome mobile emulation.
- Pending: passkeys (M3), Web Push (M3), account settings page, indicator Style/Visibility tabs, syncing scripts and indicators to the server (needs layouts/scripts APIs), testing on physical iOS and Android devices.

Run it (Node 22+, pnpm via corepack; the version is pinned in `package.json`):

```bash
cd apps/web
corepack enable        # once; on Node 25+ install pnpm yourself (npm i -g pnpm)
pnpm install
pnpm dev               # http://localhost:5173, /api is proxied to http://localhost:8080
pnpm typecheck         # tsc --noEmit (app, then the service worker with the WebWorker lib)
pnpm lint              # typecheck + prettier --check
pnpm test              # vitest (node environment)
pnpm build             # output in dist/ (with manifest.webmanifest and sw.js)
pnpm preview           # serve dist/ on :4173, /api proxied to :8080 (the service worker runs here, never in dev)
pnpm icons             # regenerate every icon from brand/icon.svg
pnpm gen:api           # regenerate src/api/schema.ts + openapi.json (needs cargo, no DB)
pnpm wasm              # build the chart engine into src/wasm-pkg (needs Rust, see below)
```

### Chart engine (WASM)

`pnpm wasm` builds `crates/wasm` for `wasm32-unknown-unknown` and runs `wasm-bindgen --target web` into `src/wasm-pkg/` (git-ignored). It needs `rustup target add wasm32-unknown-unknown` and the `wasm-bindgen-cli` version that matches `wasm-bindgen` in `Cargo.lock` (the script checks and prints the install command). Re-run it after changing `crates/chart` or `crates/wasm`; `pnpm wasm --debug` builds faster. Without it the app still builds and runs, and the chart area says the engine is missing. Release and Docker builds must run `pnpm wasm` before `pnpm build`.

`src/styles/tokens.css` is generated (git-ignored) from `docs/design-tokens.json` by `scripts/generate-tokens.ts`; `dev` and `build` run it first. Edit the JSON, never the CSS. Colours are `var(--c-*)`, spacing `var(--space-*)`, radii `var(--radius-*)`. Force a theme with `data-theme="dark|light"` on `<html>`.

### PWA

- **Service worker** (`src/sw/sw.ts`, routing rules in `src/sw/routing.ts`): hand-written rather than Workbox, so there is no extra dependency and the precache list comes straight from the build output. `scripts/pwa-plugin.ts` bundles it as `dist/sw.js` after the app build, injecting the list of files (bundle plus `public/`) and a version hash of their names and contents. Without the chart engine the list simply has no WASM, so CI builds without Rust still work. Rules: one cache per version (`candela-shell-<hash>`), older `candela-*` caches deleted on activate; precached files from the cache; `/api/*`, `/healthz`, the WebSocket and other origins straight to the network; navigations get the cached `index.html` (an offline page if even that is missing). A new worker waits; the page shows "New version available" and only "Reload" activates it (`SKIP_WAITING`). Installed apps look for updates hourly and whenever they come back to the foreground.
- **Dev vs production:** the worker is registered only in production builds. `pnpm dev` unregisters any worker left over from `pnpm preview` on the same origin. Test PWA behaviour with `pnpm build && pnpm preview`.
- **Serving it** (`candela-server` or a reverse proxy): serve `/sw.js` and `/index.html` with `Cache-Control: no-cache` so updates are seen; hashed files under `/assets/` can be cached forever. `/manifest.webmanifest` should be `application/manifest+json`.
- **App icon:** the only source is `brand/icon.svg` (temporary design; do not use the owner's `logo.ai` file). To change the logo, replace that SVG (keep the 512×512 viewBox and a full-bleed background) and run `pnpm icons`; commit the regenerated files in `public/` (`favicon.svg`, `favicon-32.png`, `apple-touch-icon.png`, `icons/icon-192.png`, `icons/icon-512.png`, `icons/icon-maskable-512.png`). The maskable icon shrinks the artwork to the 80 % safe zone; put a custom one in `brand/icon-maskable.svg` if the logo needs it.
- **iOS:** `apple-mobile-web-app-status-bar-style` is `default`: the page starts below the status bar, so `100dvh` fills the screen exactly and the bar follows the theme colour. With `black-translucent` iOS leaves a gap under the tab bar. iOS reads these tags only when the app is added to the Home Screen, so re-add it after changing them. Inputs on phones need `font-size` ≥ 16 px or Safari zooms in when they are focused.
- **Testing in the iOS Simulator:** run preview on IPv4 (`pnpm preview --host 127.0.0.1`), open `http://localhost:4173` in Safari, Share → Add to Home Screen. The installed app has its own storage, so sign in again there. To see a new version, rebuild and bring the app back to the foreground; the prompt appears once the new worker has installed.

### API types

Run `pnpm gen:api` after any server API change and commit `src/api/schema.ts` and `src/api/openapi.json`. By default it builds `scripts/openapi-export`, a tiny standalone crate (not a workspace member) that prints `candela_server::openapi::ApiDoc` without a database, using a copy of the root `Cargo.lock`. `pnpm gen:api --url http://localhost:8080/api/v1/openapi.json` reads a running server instead. Never edit the generated files; add friendly aliases in `src/api/types.ts`.
