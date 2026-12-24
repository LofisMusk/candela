# apps/linux: Linux (GTK 4 + WebKitGTK 6, Rust)

**Decision (owner, Dec 2026):** the desktop apps show the web app in a thin native shell around the system's web view (GTK 4 + WebKitGTK 6); see [docs/architecture.md](../../docs/architecture.md#desktop-apps). The GTK app's own screens (chart host, watchlist, drawing bar, sign-in) are retired and deleted; what the user sees is the server's web app.

Read first: [docs/architecture.md](../../docs/architecture.md#desktop-apps) and the Mac shell in `apps/apple/App/macOS`, which this one follows. Change both together when the contract between shell and web app (`apps/web/src/shell.ts`) changes.

## Stack

- Rust with `gtk4-rs`, `libadwaita-rs` and `webkit6` (WebKitGTK 6.0 API). GTK 4.14, libadwaita 1.5, WebKitGTK 2.42 or newer: Ubuntu 24.04 is the baseline.
- A separate Cargo package, **not** in the root workspace, and it uses none of the core crates: everything is in the web app.
- Feature `gui` (default) is the app. Without it only the library builds (`src/lib.rs`: `server.rs`, `bridge.rs`), which needs no GTK, so its tests run on any machine: `cargo test --no-default-features`.

## Files

| File | What |
|---|---|
| `src/server.rs` | The server address as people type it: `https`, or `http` for local hosts only; drops a pasted `/healthz` or `/api/v1`; keeps a path prefix; ends with `/`; refuses spaces and credentials. Same rules and test cases as `ServerAddress.swift`. Saved in `~/.config/candela/server`. |
| `src/bridge.rs` | `window.candelaShell` (the user script) and the messages it sends. Path rules of `openWindow` as in `Bridge.swift`. |
| `src/app.rs` | `adw::Application` (`io.github.lofismusk.Candela`, one process per session): server, windows, app actions, bridge messages, downloads, About, `--smoke`. |
| `src/web.rs` | What all windows share: one persistent `NetworkSession` (`~/.local/share/candela/web`, cache in `~/.cache/candela/web`, cookies in SQLite there), one `Settings`, one `UserContentManager` with the bridge. |
| `src/window.rs` | One window: a web view, a small header bar with the primary menu, the "Can't reach" page, keys, navigation policy. |
| `src/connect.rs` | The server dialog: first start and "Change Server…", checks `GET /healthz` → `{"status":"ok"}` (8 s) before it accepts. |
| `data/io.github.lofismusk.Candela.desktop` | Desktop entry (`candela-linux %u`, `candela://` scheme). |

## How it behaves

- **Windows.** Each is its own `WebView` on the shared session, so they share sign-in and storage like browser tabs. 1440×900, at least 800×560. The title follows the page. In full screen the header bar hides.
- **Keys** are a `ShortcutController` on the window in the **bubble** phase, not application accelerators (those run in the capture phase, before the page). WebKitGTK sends a key back up only when the page did not handle it, so the web app's shortcuts win, as in a browser. Ctrl+N new window, Ctrl+W close, Ctrl+R / F5 reload, Ctrl+0 / Ctrl+= / Ctrl+- zoom (0.5–2, steps of 0.1), F11 full screen, Ctrl+Q quit.
- **Menu** (header bar, F10): New Window, Reload, zoom, Full Screen, Change Server…, About Candela. A new server closes the old windows and opens one.
- **Navigation.** Pages on the server's origin stay; `about:`, `blob:` and `data:` documents too. Other links open in the default browser (`gtk::UriLauncher`), but only on a user gesture, so frames that load by themselves are just blocked. `window.open` on the server opens an app window (`create` with a related view), anything else the browser.
- **Downloads.** Attachments and types WebKit cannot show become downloads; `a[download]` is handled by WebKit. Each asks where to save (`gtk::FileDialog`); cancelling cancels the download.
- **Errors.** A failed main load (not a cancellation or a load turned into a download) shows "Can't reach <server>" with Try Again and Change Server…. A crashed web process reloads once; a second crash within 10 s shows the error page.
- **Settings.** User agent + `CandelaDesktop/<version>`, hardware acceleration always, WebGL on, WebGPU on when the WebKitGTK feature exists (`WebGPUEnabled`; `CANDELA_WEBGPU=0` keeps it off), developer tools in debug builds, no pop-ups without a gesture. File inputs, `alert`/`confirm`/`prompt` and permission requests are WebKitGTK's defaults.
- **Bridge.** A user script at document start, top frame only, defines a frozen `window.candelaShell = { version: 1, platform: "linux", post }`. WebKitGTK does not tell which frame sent a script message, and every frame can reach `window.webkit.messageHandlers.candela`, so `post` wraps the message with a random token of this process: frames of other origins cannot read the top frame's `candelaShell`, and messages without the token are dropped. Accepted: `{ v: 1, type: "openWindow", path }` with a path that starts with `/` (not `//`), is shorter than 2048 characters and stays on the server's origin once taken relative to the server's address.

## Commands

```bash
cd apps/linux                                  # not in the root workspace
cargo run                                      # the app
cargo run -- --smoke                           # loads a page with the bridge, checks it, quits (0 = passed)
cargo test --no-default-features               # address and bridge tests, no GTK needed
cargo clippy --all-targets --locked -- -D warnings && cargo test --locked
```

Packages needed to build: `libgtk-4-dev libadwaita-1-dev libwebkitgtk-6.0-dev`.

On a machine without GTK (macOS), `cargo check` still works with stand-in `.pc` files for the missing libraries (`Name`, `Version: 99.0`, empty `Libs`/`Cflags`) in `PKG_CONFIG_PATH`; it does not link, so it says nothing about running.

CI: `.github/workflows/linux.yml` on Ubuntu 24.04: fmt, clippy, tests (with and without `gui`), and `--smoke` in Xvfb with WebKit's sandbox off (the runner does not allow its namespaces). Not a required check.

## Status

Built: everything above. The smoke test in CI shows the window, the bridge script, the frozen `candelaShell` and a message coming back through the token check.

Not verified (no Linux desktop at hand when it was written): a real session against a server (sign-in, chart, WebGL2/WebGPU drawing, downloads, file inputs, links to the browser, the keys reaching the window after the page, zoom, full screen, the error page), Wayland vs X11, HiDPI.

Not yet:
- Packaging, the app icon (set `application_icon` in the About dialog once it is installed), Flatpak (which also brings WebKit's sandbox), updates.
- `candela://` links reach the app (`HANDLES_OPEN`) but only bring a window up; passkey sign-in through the browser needs the web app's side first.
- Remembered window sizes, native notifications through the bridge.
