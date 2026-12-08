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

Scaffold done: Vite + SolidJS + strict TypeScript + `@solidjs/router`, design tokens generated from `docs/design-tokens.json`, `LayoutSwitch` choosing `DesktopShell` or `MobileShell` (placeholder regions), routes `/` and `/login` (placeholder). Pending: auth screens, API client, WASM chart, PWA, icons.

Run it (Node 22+, pnpm via corepack; the version is pinned in `package.json`):

```bash
cd apps/web
corepack enable        # once; on Node 25+ install pnpm yourself (npm i -g pnpm)
pnpm install
pnpm dev               # http://localhost:5173, /api is proxied to http://localhost:8080
pnpm typecheck         # tsc --noEmit
pnpm lint              # typecheck + prettier --check
pnpm build             # output in dist/
```

`src/styles/tokens.css` is generated (git-ignored) from `docs/design-tokens.json` by `scripts/generate-tokens.ts`; `dev` and `build` run it first. Edit the JSON, never the CSS. Colours are `var(--c-*)`, spacing `var(--space-*)`, radii `var(--radius-*)`. Force a theme with `data-theme="dark|light"` on `<html>`.
