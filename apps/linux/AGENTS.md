# apps/linux: Linux (GTK 4 + libadwaita, Rust)

Read first: [docs/design.md](../../docs/design.md), [docs/keybindings.md](../../docs/keybindings.md), [crates/chart/AGENTS.md](../../crates/chart/AGENTS.md).

## Stack

- Rust with `gtk4-rs` + `libadwaita-rs`, linking the core crates **directly** (no FFI layer). GTK 4.14+, libadwaita 1.5+.
- It is a separate Cargo package, **not** in the root workspace, so the core CI doesn't need GTK dev packages. It gets its own CI job with GTK installed.
- Chart: GTK widget hosting the wgpu surface. The approach is open decision #2 and will be decided by the chart spike.

## UI rules

- `AdwApplicationWindow` + `AdwHeaderBar` (symbol search, interval and chart-type buttons in the header), `AdwOverlaySplitView` for the right panel, adaptive breakpoints for narrow windows (Linux phones are a bonus, not a target).
- Follows GNOME HIG while keeping the trading layout from design.md. Settings: `AdwPreferencesDialog`.
- Shortcuts registered as `GtkShortcutController` actions from the shared keymap; shortcuts window included.

## Platform integration

- Notifications: `GNotification` while running; ntfy otherwise.
- Tokens: Secret Service (`oo7` crate) / libsecret.
- Passkeys: system browser to the server's passkey page + `candela://` URI handler.
- Packaging: Flatpak manifest (`apps/linux/flatpak/`) and AppImage. Updates via Flatpak or AppImageUpdate.

## Status

Not started (begins in M4).
