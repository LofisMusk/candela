# apps/web: Web app (TypeScript + WebAssembly)

Read first: [docs/design.md](../../docs/design.md), [docs/keybindings.md](../../docs/keybindings.md), [crates/AGENTS.md](../../crates/AGENTS.md) (wasm).

The web app is the **first client** (M1), because it validates the whole core end to end fastest. Treat it as a first-class desktop-style app, not a demo.

## Stack

- TypeScript (strict), Vite, pnpm. UI framework: **open decision #1**; ask the owner first (proposal: SolidJS or Svelte 5).
- Rust core via `candela-wasm` (built with `wasm-pack`/`wasm-bindgen`): chart on `<canvas>` (WebGPU, WebGL2 fallback), Pine, TA.
- Networking in TS (fetch + WebSocket) against the OpenAPI spec; types generated from `/api/v1/openapi.json`.
- Pine editor: CodeMirror 6 with a Pine language mode (our own grammar) and diagnostics from `candela-wasm`.
- Styling: plain CSS with custom properties from the design tokens. **No Tailwind UI kits or component libraries with their own look.** Build the dense trading UI ourselves.

## Rules

- Layout per design.md (top toolbar, left drawing toolbar, right panel with icon rail, bottom panel). Desktop browsers first; a responsive mobile layout is secondary (mobile users have native apps).
- All shortcuts from the shared keymap; never steal browser-critical shortcuts without `preventDefault` reasoning.
- Built output is served by `candela-server` (static files), so routes are under `/` with the API under `/api/v1`.
- Passkeys natively via `navigator.credentials`.
- Web push (optional, later): the server can send Web Push to browsers using the same encryption code as UnifiedPush.

## Status

Not started (M1, after server auth and the chart spike).
