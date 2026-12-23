# Distribution, releases and updates

## Versioning and releases

- One version for the whole repo (`vMAJOR.MINOR.PATCH`). Pre-releases: `v0.3.0-beta.1`.
- Releasing: bump `version` in the root `Cargo.toml` (`[workspace.package]`) and the app manifests, commit, then tag:
  ```bash
  git tag v0.1.0 && git push origin v0.1.0
  ```
- The tag triggers `.github/workflows/release.yml` (artifacts + GitHub Release with generated notes) and `docker.yml` (versioned image tags).

## Artifacts per platform

| Platform | Artifact | Signing today | Updates |
|---|---|---|---|
| Server | `ghcr.io/lofismusk/candela-server:{version,latest,edge}` + Linux/macOS/Windows binaries | — | `docker compose pull && docker compose up -d` |
| Android | `candela-<ver>.apk` (universal + per-ABI) | Release key in GitHub secrets (self-generated, free) | In-app updater checks GitHub Releases; also works with Obtainium. F-Droid repo possible later. |
| Windows | MSIX + App Installer file, or installer (open decision #6) | Unsigned → SmartScreen warning | App Installer auto-update or built-in updater from GitHub Releases |
| macOS | `.dmg` (universal) | **Unsigned / ad-hoc** (no Apple Developer account) → first launch: right-click → Open, or `xattr -dr com.apple.quarantine Candela.app` | Sparkle 2 with an EdDSA key (works without an Apple account); appcast hosted on GitHub Releases/Pages |
| iOS | `.ipa` (unsigned) | None | No OTA without a paid account. Install with Xcode (free account, 7-day signing), AltStore or SideStore |
| Linux | AppImage + Flatpak bundle (Flathub later) | — | AppImageUpdate (zsync) / Flatpak |
| Web (PWA) | Bundled in the server image (`/usr/share/candela/web`, served at `/` via `CANDELA_WEB_DIR`); the main one runs at https://candelatrade.online; fallback copy on GitHub Pages (`pages.yml`); installable to the home screen | — | Updates with the server image (Pages: on every push to `main`); the service worker prompts a reload |

## Secrets needed (added by the owner, never committed)

| Secret | Used for | When |
|---|---|---|
| `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` | Signing APKs (required for updates to install over older versions) | Android workstream |
| `SPARKLE_ED_PRIVATE_KEY` | Signing macOS update feed | Apple workstream |
| `DOCKERHUB_USERNAME`, `DOCKERHUB_TOKEN` | Optional Docker Hub publishing | When Docker Hub is enabled |

GHCR publishing uses the built-in `GITHUB_TOKEN`; nothing to configure.

## If an Apple Developer account is added later

Enable Developer ID signing + notarization for macOS, TestFlight for iOS, and the APNs path for iOS push. The workflow jobs should be written so these steps run only when the corresponding secrets exist.
