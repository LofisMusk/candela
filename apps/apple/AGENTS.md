# apps/apple: iOS, iPadOS and macOS (SwiftUI)

Read first: [docs/design.md](../../docs/design.md), [docs/keybindings.md](../../docs/keybindings.md), [crates/AGENTS.md](../../crates/AGENTS.md) (ffi).

## Stack

- Swift 6 (strict concurrency), SwiftUI, Observation (`@Observable`). Minimum: iOS 26 / macOS 26, to use Liquid Glass and current APIs without fallbacks (confirm with the owner if older OS support is wanted).
- One Xcode project with two app targets (iOS, macOS) and a shared Swift package `CandelaKit` (view models, services, design tokens).
- Rust core via the UniFFI-generated Swift package built from `crates/ffi` as an XCFramework (`scripts/build-xcframework.sh`, to be created).
- Chart: a `CAMetalLayer`-backed `UIView`/`NSView` wrapped in a representable, driven by `candela-chart`.

## UI rules

- iOS: `TabView` with the tabs from design.md (Watchlist, Chart, Trade, Alerts, More), using system **Liquid Glass** materials for the bars, toolbars and sheets. Order ticket, indicator search and alert editor are sheets. Settings are a standard grouped `Form`.
- iPad: `NavigationSplitView` (sidebar: watchlist/alerts, detail: chart), keyboard shortcuts via `.keyboardShortcut` and the shared keymap.
- macOS: a real document-style window, `NavigationSplitView`, menu bar commands (`CommandMenu`) carrying all shortcuts, a Settings scene, multiple windows/tabs.
- Use SF Symbols where they fit; custom icons follow design.md.
- No custom chrome that imitates another OS; let the system provide materials.

## Platform integration

- Auth: email/password natively; passkeys via `ASWebAuthenticationSession` to the server's passkey page (see server/AGENTS.md); tokens in the Keychain.
- Push: no APNs (no paid developer account). Alerts reach iOS through the **ntfy app** (deep link to subscribe to the user's topic); on macOS, through local notifications while running and ntfy otherwise.
- Updates: macOS via **Sparkle 2** (EdDSA-signed appcast from GitHub Releases); iOS has no OTA (sideload).

## Build and CI

- `xcodebuild` builds unsigned (`CODE_SIGNING_ALLOWED=NO`) in CI on `macos-latest`; release job produces `.dmg` and an unsigned `.ipa`. Add the job to `release.yml` at the `# >>> apple` marker.
- Signing/notarization steps must be skipped when the secrets are absent (no Apple Developer account today).

## Status

Not started (begins in M4).
