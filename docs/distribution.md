# Distribution, releases and updates

## Versioning and releases

- One version for the whole repo (`vMAJOR.MINOR.PATCH`). Pre-releases: `v0.3.0-beta.1`.
- Releasing: bump `version` in the root `Cargo.toml` (`[workspace.package]`) and the app manifests, commit, then tag:
  ```bash
  git tag v0.1.0 && git push origin v0.1.0
  ```
- The tag triggers `.github/workflows/release.yml` (artifacts + GitHub Release with generated notes) and `docker.yml` (versioned image tags).
- Pull requests that change packaging (`packaging/`, `apps/linux/{packaging,flatpak,data}`, the Windows project and entry point, `apps/web/brand/`, the workflow) run `release.yml` too, with the version `<repo version>-ci.<run>`: every package is built and uploaded as an artifact of the run, nothing is published. The desktop apps take their version from the tag in CI (`MARKETING_VERSION`, `-p:Version`, `apps/linux/packaging/set-version.sh`); the manifests in the repository keep the last release's.

## Artifacts per platform

| Platform | Artifact | Signing today | Updates |
|---|---|---|---|
| Server | `ghcr.io/lofismusk/candela-server:{version,latest,edge}` + Linux/macOS/Windows binaries | — | `docker compose pull && docker compose up -d` |
| Android | `candela-<ver>.apk` (universal + per-ABI) | Release key in GitHub secrets (self-generated, free) | In-app updater checks GitHub Releases; also works with Obtainium. F-Droid repo possible later. |
| Windows | `Candela.Desktop-win-{x64,arm64}-Setup.exe` made with [Velopack](https://velopack.io) (owner, Dec 2026), plus `-Portable.zip` and Velopack's feed files; Scoop manifest | Unsigned for now (owner, Dec 2026) → SmartScreen warning | Velopack's updater, from GitHub Releases (downloads in the background, installs on quit); `scoop update` |
| macOS | `Candela-<ver>-macos.dmg` (universal); Homebrew cask | **Unsigned / ad-hoc** (no Apple Developer account; owner, Dec 2026) → first launch: System Settings → Privacy & Security → Open Anyway, or `xattr -dr com.apple.quarantine Candela.app` | Sparkle 2 with an EdDSA key (works without an Apple account; not built yet); `brew upgrade` |
| iOS | `.ipa` (unsigned) | None | No OTA without a paid account. Install with Xcode (free account, 7-day signing), AltStore or SideStore |
| Linux | `Candela-<ver>-{x86_64,aarch64}.AppImage` (+ `.zsync`), `Candela-<ver>-<arch>.flatpak` bundle (Flathub later), `candela_<ver>_{amd64,arm64}.deb`, `candela-<ver>-linux-<arch>.tar.gz`; AUR `candela-bin` | — | AppImageUpdate (zsync from GitHub Releases) / next bundle (Flathub later) / AUR helpers |
| Web (PWA) | Bundled in the server image (`/usr/share/candela/web`, served at `/` via `CANDELA_WEB_DIR`); the main one runs at https://candelatrade.online; fallback copy on GitHub Pages (`pages.yml`); installable to the home screen | — | Updates with the server image (Pages: on every push to `main`); the service worker prompts a reload |

## Icons

One source: `apps/web/brand/icon.svg` (512×512 viewBox, full-bleed background). `pnpm icons` in `apps/web` writes every platform's icons from it: the web app's (`apps/web/public`), Linux hicolor SVG and PNGs (`apps/linux/data/icons`), the Windows `.ico` (`apps/windows/src/Candela.Desktop/Assets/Candela.ico`, 16–256 px) and the Apple asset catalogs (`apps/apple/App/{macOS,iOS}/Assets.xcassets`). Desktop icons are the artwork cut into a rounded square with a margin (macOS on Apple's 824/1024 grid). A new logo: replace the SVG, run `pnpm icons`, commit what it lists. The logo (owner's choice, Dec 2026) is a candle that is also a candlestick: an amber flame (`#F2A33A`) over a bone-white body (`#ECE7DC`) on ink (`#0E1116`), the body cut by the bottom edge. It has its own colours, not the UI's accent. `brand/icon-maskable.svg` scales the flame into the safe zone and keeps the body on the edge.

## Package repositories

Owner (Dec 2026): besides the GitHub Release, the easy package repositories. `packaging/` holds their templates; `packaging/render.sh` fills them with a release's version and checksums (job `manifests`, also on pull requests, where `makepkg --printsrcinfo` checks the PKGBUILD), and the job `package-repositories` pushes them for releases (not pre-releases) when the secrets below exist; without a secret its step is skipped.

| Where | What | Users install with | Owner's one-time setup |
|---|---|---|---|
| Homebrew tap `LofisMusk/homebrew-candela` | `Casks/candela.rb` (the dmg) | `brew install --cask lofismusk/candela/candela` | Create the public repo `homebrew-candela`; add `PACKAGES_REPO_TOKEN` |
| Scoop bucket (the same repo) | `bucket/candela.json` (the portable zip, x64 and arm64) | `scoop bucket add candela https://github.com/LofisMusk/homebrew-candela` then `scoop install candela` | — (same repo and token) |
| AUR | `candela-bin` (`PKGBUILD` + `.SRCINFO`, from the tarball) | `yay -S candela-bin` | AUR account with an SSH key; add the private key as `AUR_SSH_PRIVATE_KEY` |
| Flatpak | `.flatpak` bundle on the Release | `flatpak install --user Candela-<ver>-<arch>.flatpak` | Flathub later: submission PR to flathub/flathub with generated cargo sources and screenshots |

Not yet: winget (a PR to microsoft/winget-pkgs per release, e.g. with `wingetcreate` and a token), Flathub, signed Homebrew/Scoop packages. The cask does not remove the quarantine flag itself; it tells the user how (macOS policy for an ad-hoc signed app). Official Homebrew (homebrew/cask) would need a signed and notarized app.

## Secrets needed (added by the owner, never committed)

| Secret | Used for | When |
|---|---|---|
| `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` | Signing APKs (required for updates to install over older versions) | Android workstream |
| `SPARKLE_ED_PRIVATE_KEY` | Signing macOS update feed | Apple workstream |
| `DOCKERHUB_USERNAME`, `DOCKERHUB_TOKEN` | Optional Docker Hub publishing | When Docker Hub is enabled |
| `PACKAGES_REPO_TOKEN` | Fine-grained token with contents read/write on `LofisMusk/homebrew-candela`: updates the Homebrew cask and the Scoop manifest | When the tap repo exists |
| `AUR_SSH_PRIVATE_KEY` | Pushes `candela-bin` to the AUR | When the AUR account exists |

GHCR publishing uses the built-in `GITHUB_TOKEN`; nothing to configure.

## If an Apple Developer account is added later

Enable Developer ID signing + notarization for macOS, TestFlight for iOS, and the APNs path for iOS push. The workflow jobs should be written so these steps run only when the corresponding secrets exist.
