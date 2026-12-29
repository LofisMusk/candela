# apps/apple: iOS, iPadOS and macOS (SwiftUI)

Read first: [docs/design.md](../../docs/design.md), [docs/keybindings.md](../../docs/keybindings.md), [crates/AGENTS.md](../../crates/AGENTS.md) (ffi).

## Stack

- Swift 6 (strict concurrency), SwiftUI, Observation (`@Observable`). Minimum: iOS 26 / macOS 26, for current APIs without fallbacks (confirm with the owner if older OS support is wanted).
- One Xcode project with two app targets. iOS (`App/iOS`) uses the shared Swift package `CandelaKit` (view models, services, design tokens). macOS (`App/macOS`) is a shell around the server's web app in `WKWebView`, AppKit and WebKit only, without `CandelaKit` or the Rust core ([architecture.md](../../docs/architecture.md#desktop-apps)).
- Rust core via the UniFFI-generated Swift package `CandelaCore`, built from `crates/ffi` as an XCFramework (`crates/ffi/scripts/build-xcframework.sh`).
- Chart: a `CAMetalLayer`-backed `UIView`/`NSView` wrapped in a representable, driven by `candela-chart`.

## UI rules

- iPhone: **Candela's screens, the system's Liquid Glass bars** (owner, Dec 2026; [design.md](../../docs/design.md#mobile-layout-ios--android) "iPhone app"). Screens from `Design/Components.swift` (`candelaScreen`, `candelaList`, `CandelaButtonStyle`, `CandelaField`, `CandelaSegments`) on the graphite surfaces there (`Color.Candela.surface`, `surfaceRaised`, `line`: Apple-only, not the web's navy `bgPanel`); no segmented pickers or grouped forms on main screens. Bars are glass: the system `TabView`, navigation bars as the system draws them, `.glassEffect` on the chart's bars. System sheets, menus, alerts and the keyboard stay. Indicator search and alert editor are sheets; the order ticket is a sheet on the Trade tab and the Mac.
- The chart opens over the tabs at full screen and is minimized with the arrow in its top left corner (`ChartTopBar`, with logo, symbol, interval and exchange); minimized, it sits in the tab bar's accessory (`MiniChartBar`). Its glass bar (`ChartBottomBar`) holds symbol, interval, Draw, Trade and "…" (`ChartMenuSheet`); holding the symbol or the interval slides through the watchlist or the intervals.
- Chart gestures on iPhone: `setFreeTouchScroll(true)`, so one finger moves the chart freely in time and price, and a pinch only zooms around the fingers (owner, Dec 2026); there is no Auto Scale toggle on iOS ("Fit Chart" in "…" refits). macOS keeps the toggle.
- Trade on the chart (iPhone): the Trade button puts `TradePanel` in place of the chart's bottom bar (not a sheet: a sheet's own pan takes over touches on the chart behind it, so lines could not be dragged). Low, it holds side, type, quantity, TP/SL chips and the send button; the handle (tap or swipe up) adds the exact prices and Day Order, a swipe down lowers it, then closes it. The ticket is drawn on the chart as draft lines (`ChartModel.setTicketDraft`): market orders a faint line at the last price, dragged up or down for a take profit or stop loss; limit and stop lines move with a drag; "×" on TP/SL turns them off. A market order that waits for a trade (market closed) is drawn as "BUY MKT"/"SELL MKT" at the last price with "×", and the TP and SL of any entry that has not filled show as lines that cannot be moved yet; `TradeModel.place` says so when a market order is still open after 3 s. Lines of the account (orders, TP, SL, a TP/SL dragged out of a position) wait after a drag with ✓ and × (`setConfirmLineMoves`), so a slip of the finger changes nothing until ✓. `OrderTicketModel` holds the fields for both (the panel and `OrderTicketView`).
- Drawings: the drawing bar (`DrawingBar`: Select, the tools, keep drawing, hide all; magnet and 45° snapping fixed on the right, both kept in `UserDefaults`). A selected drawing gets `DrawingStyleBar` over the chart (colour, line, extend right where the kind has it, settings, lock, delete) and `DrawingSettingsSheet` (everything `DrawingSettings.options` lists: style, background and opacity, extend left/right, text, levels, labels, lock, hide, clone, reset). Edits go through `ChartModel.updateSelectedStyle` as a merge patch.
- Logos (`LogoStore`, `SymbolLogoView`): the server's pictures are kept on disk for their max age (`LogoDiskCache`, in the caches folder, per server) and shown at once on the next start; "still looking" answers are asked again after 3, 10 and 30 s. Elbstream's pictures only under `.environment(\.elbstreamCredit, true)` with `ElbstreamCredit()` on screen; left to the HTTP cache (`URLCache`), never written to disk by the app. Index and rate markets (`CME:NQ1!`, `YAHOO:^GSPC`, `CBOT:ZN1!`) get a drawn badge at once and the server is not asked (`Design/MarketBadge.swift`, a copy of the web's `marketBadge.ts`; `MarketBadgeTests` reads that file and fails when the two differ). Rows in lists put `.alignmentGuide(.listRowSeparatorLeading)` on their text column, so the line between rows starts there whether a logo, a badge or the letter shows.
- iPad: `NavigationSplitView` (sidebar: watchlist/alerts, detail: chart), keyboard shortcuts via `.keyboardShortcut` and the shared keymap.
- macOS: the web app in a `WKWebView` inside a thin AppKit shell (owner, Dec 2026; [architecture.md](../../docs/architecture.md#desktop-apps)). Tabs are the web app's, so the system's window tabs are off. The SwiftUI screens of `CandelaKit` are for iPhone and iPad and are not built further for the Mac.
  - `AppDelegate` (windows, the server), `ConnectWindowController` (asks for the server on the first start and from Candela → Change Server…, checks `/healthz`), `BrowserWindowController` (one window: navigation, `window.open`, file panels, `alert`/`confirm`/`prompt`, downloads with a save panel, the "Can't reach" view), `Bridge` (`window.candelaShell`, messages `{ v: 1, type }`; today `openWindow` with a `path` on the server), `Menus` (app, File: New Window ⌘N, Edit, View: reload, page zoom, full screen; Window, Help), `ServerAddress` (what people type → the server's URL; tested in `App/macOSTests`).
  - Every window uses the default website data store and one `WKUserContentController`, so the windows share the session like tabs of a browser. Pages of the server stay in the app, other sites open in the default browser. Keys reach the page first, as in Safari; the menus hold only app commands and editing.
  - `Info.plist` has `NSLocalNetworkUsageDescription`: a server at home (or a domain that resolves to a local address) is blocked until the user allows Candela under Privacy & Security → Local Network, and until then `URLSession` and WebKit report "offline". The connect window says so.
  - Not yet: Sparkle, native notifications for alerts, passkeys (the web view cannot use them for a self-hosted domain), reopening the windows of the last run.
- Use SF Symbols where they fit; where SF Symbols has nothing (a magnet), take the Lucide icon the web uses (`apps/web/src/ui/lucide.ts`) into `LucideGlyph` in `Design/LucideIcon.swift`, which draws the same path data. Custom icons follow design.md.
- No chrome that imitates another OS (Android or Windows look on an Apple device).

## Platform integration

- Auth: email/password natively; passkeys via `ASWebAuthenticationSession` to the server's passkey page (see server/AGENTS.md); tokens in the Keychain.
- Push: no APNs (no paid developer account). Alerts reach iOS through the **ntfy app** (deep link to subscribe to the user's topic); on macOS, through local notifications while running and ntfy otherwise.
- Updates: macOS via **Sparkle 2** (EdDSA-signed appcast from GitHub Releases); iOS has no OTA (sideload).

## Build and CI

- `xcodebuild` builds unsigned (`CODE_SIGNING_ALLOWED=NO`) in CI on `macos-26` (the SDKs need Xcode 26); the `apple` job in `release.yml` produces `Candela-<version>-macos.dmg` (ad hoc signed, universal) and an unsigned `Candela-<version>-ios-unsigned.ipa`; it also runs on pull requests that change packaging. The Homebrew cask (`packaging/homebrew`) points at that dmg.
- App icons: `App/macOS/Assets.xcassets` (classic icon set, 16–1024 px, artwork in a rounded square on Apple's 824/1024 grid) and `App/iOS/Assets.xcassets` (one opaque 1024 px image) are generated by `pnpm icons` in `apps/web` from `apps/web/brand/icon.svg`; never edit them by hand. Not yet an Icon Composer `.icon` (Liquid Glass layers); macOS 26 may show the classic icon inside its own rounded tile.
- Signing/notarization steps must be skipped when the secrets are absent (no Apple Developer account today).

## Build and run

```bash
crates/ffi/scripts/build-xcframework.sh --debug --sim   # the core (simulator + macOS); no flags for a release with every slice
cd apps/apple && xcodegen                               # Candela.xcodeproj from project.yml (git-ignored)
xcodebuild -project Candela.xcodeproj -scheme Candela-iOS -destination 'platform=iOS Simulator,name=iPhone 17 Pro' -derivedDataPath build/dd build
xcodebuild -project Candela.xcodeproj -scheme Candela-macOS -destination 'platform=macOS' -derivedDataPath build/dd build   # no core needed
xcodebuild -project Candela.xcodeproj -scheme Candela-macOS -destination 'platform=macOS' -derivedDataPath build/dd test    # the shell's tests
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

- `CandelaKit/Model`: `AppModel` (server, by default candelatrade.online; session, symbol and timeframe; owns the others), `QuoteStore` (prices, day change and exchange for lists), `LogoStore` (logos, the server's also on disk), `WatchlistModel`, `TradeModel` (paper accounts, the selected one live, trading-line requests), `AlertsModel`. All `@MainActor @Observable`; each listens to one stream object of the core in a task and is reset on sign-out.
- `CandelaKit/Chart`: `ChartModel` (state the toolbar shows, commands) and `ChartHost` (the Metal view: display link, touch / mouse / keys to the core).
- `CandelaKit/Design`: tokens (generated), `Format`, `Components` (Candela's controls and the Apple-only graphite surfaces).
- `CandelaKit/Views`: one file per screen or sheet. `MainView` is the glass `TabView` with the full-screen chart on iPhone and a `NavigationSplitView` on iPad and macOS.
- Numbers are formatted like the chart, not by locale (`Format`): thin-space thousands, `.` decimals, `−` minus, so lists and chart agree. Text fields accept `,` too.

## Status

Started in M4 (Dec 2026). Tried in the iOS Simulator against a local server: server field, registration, sign-in, session kept in the Keychain; watchlist with sections and live prices; chart (candles, volume, live price, pan, pinch, intervals); paper trading (new account, market order with take profit, positions, orders, cancel, trading lines on the chart: dragging the position created a take profit); a price alert; ntfy settings and a test notification. After the redesign (own look, full-screen chart): sign-in screen, server change, chart bar, drawing bar (trend line), "…" menu and object tree, minimizing, watchlist with server logos; then glass bars, graphite surfaces, sliding the interval and the symbol by holding them, the Trade button, light mode; drawing settings (45° snapping on a ray, colour, line style, extend left and right on a box, the settings sheet, resizing a box by a side handle) and logos kept on disk. Built but not tried by hand: Elbstream logos and their credit (the local server had none), chart types, password reset and verification emails, symbol search, watchlist editing, indicators and pasted scripts, drawing tools, limit and stop orders, order changes, alert editing, iPad layout. The Mac shell (Dec 2026): the server window (wrong address, the local network block, change of server, which closes the old windows), the web app's sign-in page from candelatrade.online, ⌘N, and with a test page on a local server: WebGPU with an adapter, WebGL2, WebAssembly, service worker, `localStorage`, `window.candelaShell` frozen with `openWindow` opening a second window, a download through the save panel, a file input through the open panel. No Web Push (`PushManager` is missing). Not tried: signed in (chart, trading), page zoom, `alert`/`confirm`/`prompt`, an external link.

Not yet: compare, replay, chart split, chart settings and the Pine editor in the "…" menu (they need more of the core); drawings, scripts and layout synced with the server (drawings are lost when the symbol changes), Pine editor, journal, passkeys, provider keys, local notifications on macOS, Sparkle, multiple windows with their own symbol. The app icon (Dec 2026) was never looked at in the Dock, Finder or on an iPhone.
