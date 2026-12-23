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

## Commands

```bash
cd apps/linux                      # not in the root workspace
cargo run                          # the app
cargo run --release -- --bench 5   # pans the chart for 5 s and prints what a frame costs
cargo clippy --all-targets --locked -- -D warnings && cargo test --locked
```

CI: `.github/workflows/linux.yml`, on Ubuntu 24.04 because it has the oldest GTK and libadwaita we support. It also runs the app in Xvfb without a GPU.

## Status

A window with a chart of generated bars. No input, toolbars or server yet.
