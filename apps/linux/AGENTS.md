# apps/linux: Linux (GTK 4 + libadwaita, Rust)

Read first: [docs/design.md](../../docs/design.md), [docs/keybindings.md](../../docs/keybindings.md), [crates/chart/AGENTS.md](../../crates/chart/AGENTS.md).

## Stack

- Rust with `gtk4-rs` + `libadwaita-rs`, linking the core crates **directly** (no FFI layer). GTK 4.14+, libadwaita 1.5+.
- It is a separate Cargo package, **not** in the root workspace, so the core CI doesn't need GTK dev packages. It gets its own CI job with GTK installed.
- Chart: `src/chart_view.rs` is the widget, `src/host/` draws the frames it shows (see below).

## UI rules

- `AdwApplicationWindow` + `AdwHeaderBar` (symbol search, interval and chart-type buttons in the header), `AdwOverlaySplitView` for the right panel, adaptive breakpoints for narrow windows (Linux phones are a bonus, not a target).
- Follows GNOME HIG while keeping the trading layout from design.md. Settings: `AdwPreferencesDialog`.
- Shortcuts registered as `GtkShortcutController` actions from the shared keymap; shortcuts window included.

## Platform integration

- Notifications: `GNotification` while running; ntfy otherwise.
- Tokens: Secret Service (`oo7` crate) / libsecret.
- Passkeys: system browser to the server's passkey page + `candela://` URI handler.
- Packaging: Flatpak manifest (`apps/linux/flatpak/`) and AppImage. Updates via Flatpak or AppImageUpdate.

## The chart in GTK (`src/host/`)

Why it is done this way, with measurements: [docs/architecture.md](../../docs/architecture.md#linux-chart-surface).

- `dmabuf.rs`: wgpu (Vulkan) draws into images shared with GTK, no copies. All `unsafe` of the app is here. `memory.rs`: draws with whatever adapter there is, a software one too, and copies the pixels.
- `fallback.rs` switches from the first to the second for good: when the setup fails, when GTK shows a test frame wrong (it only logs a dmabuf it cannot import), when a frame fails, when the GPU device is lost, or when GTK keeps all buffers for 3 s. A new way to fail belongs there, not in the widget. `CANDELA_CHART_HOST=memory` skips dmabufs.
- **Every major version of wgpu means checking `dmabuf.rs`.** It uses `wgpu-hal` below wgpu's API. `ash` must be the version `wgpu-hal` uses. Then: `cargo run --release -- --bench 5` must say `dmabuf (fence)` and take about as long per frame as before (1–2 ms of the main thread at 1440p), and the same with `CANDELA_CHART_HOST=memory` and `GSK_RENDERER=gl`.
- Show frames with `Snapshot::append_texture` on whole device pixels (`device_rect`). `append_scaled_texture` blurs them at fractional scales.

## The window (`src/shell.rs`)

- Everything a button, menu or key does is a window action (`win.…`), and buttons show the action's state; `widgets.rs` makes them. The chart owns what it can change itself (tool, hidden drawings, price scale): `Shell::follow_chart` copies it after input and after each frame.
- Drawing tools, chart types, timeframes and icons are the web app's: `src/generated.rs` is made by `node scripts/generate.mjs` from `apps/web/src`. Run it after changing them there; CI checks it. Icons are drawn as paths (`icon.rs`), because symbolic icons of GTK 4.14 cannot have lines.
- Colours are the design tokens put over libadwaita's names (`style.rs`), shapes are in `style.css`. Don't name a CSS class like a GTK node or style class (`.down` also colours the arrows of menu buttons).
- Keys: the window gets what the focused widget did not want and asks the interval input, then the chart's keymap, then opens the symbol search. The list in `shortcuts.rs` is tested against the keymap.
- Pointer: `input.rs` passes raw events on. Scroll events have no position, and asking an event's own device for it ends the app on X11, so ask the seat. Enter and leave only reach an `EventControllerMotion`.
- `~/.config/candela/settings.json` has what belongs to this computer (theme, window, panel). No secrets, and nothing that belongs to the account.

To see it without a window on your desktop: `xvfb-run` with `GDK_BACKEND=x11`, inside `dbus-run-session` (there is one Candela per session bus) and with its own `XDG_CONFIG_HOME`; `xdotool` for input, `import -window root` for pictures.

## Commands

```bash
cd apps/linux                      # not in the root workspace
cargo run                          # the app
node scripts/generate.mjs          # after changing tools, icons or chart types of the web app
cargo run --release -- --bench 5   # pans the chart for 5 s and prints what a frame costs
cargo clippy --all-targets --locked -- -D warnings && cargo test --locked
```

CI: `.github/workflows/linux.yml`, on Ubuntu 24.04 because it has the oldest GTK and libadwaita we support. It also runs the app in Xvfb without a GPU.

## Status

The window with generated bars: symbol search, intervals, chart types, all drawing tools, watchlist, price scale buttons, light and dark, narrow windows. Drawings are kept until the app closes.

Not yet: the server (sign-in, bars, live prices, synced watchlists and drawings), indicators, a style bar for drawings, context menus, date ranges, undo, several charts, paper trading, alerts, settings dialog, packaging.
