# apps/apple: iOS, iPadOS and macOS (SwiftUI)

Read first: [docs/design.md](../../docs/design.md), [docs/keybindings.md](../../docs/keybindings.md), [crates/AGENTS.md](../../crates/AGENTS.md) (ffi).

## Stack

- Swift 6 (strict concurrency), SwiftUI, Observation (`@Observable`). Minimum: iOS 26 / macOS 26, to use Liquid Glass and current APIs without fallbacks (confirm with the owner if older OS support is wanted).
- One Xcode project with two app targets (iOS, macOS) and a shared Swift package `CandelaKit` (view models, services, design tokens).
- Rust core via the UniFFI-generated Swift package `CandelaCore`, built from `crates/ffi` as an XCFramework (`crates/ffi/scripts/build-xcframework.sh`).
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

- `xcodebuild` builds unsigned (`CODE_SIGNING_ALLOWED=NO`) in CI on `macos-26` (the SDKs need Xcode 26); the `apple` job in `release.yml` produces the `.dmg` and an unsigned `.ipa`.
- Signing/notarization steps must be skipped when the secrets are absent (no Apple Developer account today).

## Build and run

```bash
crates/ffi/scripts/build-xcframework.sh --debug --sim   # the core (simulator + macOS); no flags for a release with every slice
cd apps/apple && xcodegen                               # Candela.xcodeproj from project.yml (git-ignored)
xcodebuild -project Candela.xcodeproj -scheme Candela-iOS -destination 'platform=iOS Simulator,name=iPhone 17 Pro' -derivedDataPath build/dd build
xcodebuild -project Candela.xcodeproj -scheme Candela-macOS -destination 'platform=macOS' -derivedDataPath build/dd build
cd CandelaKit && swift test                             # formatting and text helpers
swift apps/apple/scripts/generate-tokens.swift          # after docs/design-tokens.json changes
```

On a real iPhone (a free Apple ID is enough: Xcode → Settings → Accounts):

```bash
crates/ffi/scripts/build-xcframework.sh --debug          # every slice; --sim has no device slice
cd apps/apple && CANDELA_TEAM=<team id> CANDELA_BUNDLE_SUFFIX=.<anything> xcodegen
open Candela.xcodeproj                                   # scheme Candela-iOS, the iPhone as destination, Run
```

The team id is in Xcode → Settings → Accounts, or `security find-identity -v -p codesigning`. `app.candela.Candela` is taken at Apple, so a personal team needs the suffix. Both variables stay out of the repo; without them the project builds unsigned as in CI. On the phone: Settings → Privacy & Security → Developer Mode on, then General → VPN & Device Management → trust the developer. A free team's app runs for 7 days, then Run again. Close the project in Xcode before running `xcodegen`: regenerated under an open window, Xcode reports `CandelaKit` as "already opened from another project" (close it, then File → Packages → Reset Package Caches). The phone cannot reach a server on the Mac's `localhost`: use an `https` server.

Run the core build again after any change in `crates/`. New files in `CandelaKit` need no `xcodegen`; new files in `App/` do. CI: `.github/workflows/apple.yml` (path-filtered, not a required check); releases: the `apple` job in `release.yml` (`.dmg` signed ad hoc, unsigned `.ipa`).

## Layout

- `CandelaKit/Model`: `AppModel` (server, session, symbol and timeframe, owns the others), `QuoteStore` (prices and day change for lists), `WatchlistModel`, `TradeModel` (paper accounts, the selected one live, trading-line requests), `AlertsModel`. All `@MainActor @Observable`; each listens to one stream object of the core in a task and is reset on sign-out.
- `CandelaKit/Chart`: `ChartModel` (state the toolbar shows, commands) and `ChartHost` (the Metal view: display link, touch / mouse / keys to the core).
- `CandelaKit/Views`: one file per screen or sheet. `MainView` is the `TabView` on iPhone and a `NavigationSplitView` on iPad and macOS.
- Numbers are formatted like the chart, not by locale (`Format`): thin-space thousands, `.` decimals, `−` minus, so lists and chart agree. Text fields accept `,` too.

## Status

Started in M4 (Dec 2026). Tried in the iOS Simulator against a local server: server field, registration, sign-in, session kept in the Keychain; watchlist with sections and live prices; chart (candles, volume, live price, pan, pinch, intervals); paper trading (new account, market order with take profit, positions, orders, cancel, trading lines on the chart: dragging the position created a take profit); a price alert; ntfy settings and a test notification. Built but not tried by hand: password reset and verification emails, symbol search, watchlist editing, indicators and pasted scripts, drawing tools, limit and stop orders, order changes, alert editing, iPad layout. macOS builds and shows the sign-in and server screens; the main window was not tried yet.

Not yet: drawings, scripts and layout synced with the server (drawings are lost when the symbol changes), Pine editor, journal, passkeys, provider keys, local notifications on macOS, Sparkle, multiple windows with their own symbol, an app icon.
