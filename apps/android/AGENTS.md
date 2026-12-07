# apps/android: Android (Jetpack Compose)

Read first: [docs/design.md](../../docs/design.md), [docs/keybindings.md](../../docs/keybindings.md), [crates/AGENTS.md](../../crates/AGENTS.md) (ffi).

## Stack

- Kotlin, Jetpack Compose, Material 3 (Material You colours for chrome only, never chart colours), Navigation Compose, Coroutines/Flow, Gradle Kotlin DSL with version catalog.
- **No Google Play Services dependency anywhere.** The app must work fully on de-Googled devices (GrapheneOS, LineageOS without GApps).
- Rust core via UniFFI Kotlin bindings; native libs built with `cargo-ndk` for `arm64-v8a`, `armeabi-v7a` and `x86_64`.
- Chart: `AndroidView` hosting a `SurfaceView`, whose `Surface` is passed to `candela-chart`.

## UI rules

- Phone: `NavigationBar` with Watchlist, Chart, Trade, Alerts, More. Tablet and foldable: `NavigationSuiteScaffold` / list-detail adaptive layouts.
- Order ticket, indicator search and alert editor: modal bottom sheets. Settings: preference-style screens.
- Edge-to-edge, predictive back, hardware keyboard shortcuts (shared keymap) on tablets and ChromeOS.

## Platform integration

- Push: **UnifiedPush** (`org.unifiedpush.android:connector`), so the user picks a distributor, e.g. ntfy; the endpoint is registered with the server. No FCM.
- Passkeys: Custom Tabs to the server's passkey page (Credential Manager can be added later as an option; it relies on the provider on the device).
- Tokens in EncryptedSharedPreferences / Keystore-backed storage.
- **Self-update:** check GitHub Releases for a newer signed APK, download it and install via `PackageInstaller` (`REQUEST_INSTALL_PACKAGES`). Keep it compatible with Obtainium.

## Build and CI

- `./gradlew assembleRelease` signed with the release keystore from secrets (see docs/distribution.md); debug builds for PRs. Add the job to `release.yml` at the `# >>> android` marker.

## Status

Not started (begins in M4).
