# apps/windows: Windows (WinUI 3 + WebView2)

**Decision (owner, Dec 2026):** the desktop apps show the web app in a thin native shell around the system's web view (WinUI 3 + WebView2); see [docs/architecture.md](../../docs/architecture.md#desktop-apps). This app is that shell. The reference implementation is the macOS shell in `apps/apple/App/macOS`; keep the two alike.

Read first: [docs/architecture.md](../../docs/architecture.md#desktop-apps) (what the shell does and does not do), [docs/keybindings.md](../../docs/keybindings.md) (the web app's keys, which reach the page first).

## Stack

- C# on .NET 10, WinUI 3 from the Windows App SDK 2.x (only the `Microsoft.WindowsAppSDK.WinUI` package, which brings WebView2) and Velopack (installer and updates). No other dependencies; xunit for the tests.
- Unpackaged (`WindowsPackageType=None`) and self-contained Windows App SDK, x64 and arm64. Windows 10 1809+ (WinUI 3's minimum), designed for Windows 11.
- The web view is the system's WebView2 runtime (Evergreen). Windows 11 has it; without it the app shows a window with Microsoft's download link and nothing else.

## Files

| Path | What |
|---|---|
| `Candela.Windows.slnx` | Solution (x64, ARM64) |
| `Directory.Build.props` | Version (the repo's one version), nullable, language version |
| `src/Candela.Shell.Core/` | Plain `net10.0`, no Windows: `ServerAddress` (parsing, origin check, `/healthz` probe), `Bridge` (the injected script, message validation), `ShellSettings`/`SettingsStore` (JSON file) |
| `tests/Candela.Shell.Core.Tests/` | xunit tests of the core; run on any OS. `ServerAddressTests` carries the cases of the Swift `ServerAddressTests` |
| `src/Candela.Desktop/` | The WinUI app (`Candela.exe`): `Program` (entry point: Velopack's hooks, then the XAML app), `App` (windows, server, one WebView2 environment), `BrowserWindow`, `ConnectWindow`, `RuntimeMissingWindow`, `WindowSizing`, `Updates`, `SmokeLog` |
| `src/Candela.Desktop/Assets/Candela.ico` | App icon (16–256 px), generated with every other icon by `pnpm icons` in `apps/web` from `apps/web/brand/icon.svg`; never edit it by hand |
| `smoke/` | Pages for CI's smoke run |

## What the shell does

- **Server.** Asked once in a small window (default `candelatrade.online`), checked with `GET <server>/healthz` (`{"status":"ok"}`, 8 s), kept in `%LOCALAPPDATA%\Candela\settings.json`. "Change Server…" in the menu (and in the "Can't reach" view) asks again; a different server closes the old windows and opens one. The rules are the Swift ones: `https`, or `http` only for local hosts; a pasted `/healthz` or `/api/v1` is dropped; a path prefix is kept; it ends with `/`; whitespace, backslashes and credentials are refused.
- **Windows.** Each window has its own WebView2; all come from one `CoreWebView2Environment` with one user data folder (`%LOCALAPPDATA%\Candela\WebView2`), so they share the session like browser tabs. 1440 × 900 by default, cascaded; the first window's frame is kept for the next start. The title follows the document title. The chrome is a 32 px title bar (Mica) with one menu button: New Window, Reload, Full Screen, Change Server…, About, Close Window.
- **Keys.** The page sees every key first. The bridge script passes on Ctrl+N (new window), Ctrl+W (close) and F11 (full screen) when the page did not `preventDefault()` them; WebView2's own browser keys do reload (Ctrl+R, F5) and zoom (Ctrl+0, Ctrl+=, Ctrl+-, Ctrl+wheel). When focus is outside the web view (title bar, "Can't reach" view), `KeyboardAccelerator`s on the window do the same; they step aside when the web view has focus.
- **Navigation.** Pages of the server's origin stay; other `http(s)`/`mailto` links open in the default browser. `window.open`/`target=_blank` on the server opens a new app window (`NewWindowRequested` with a deferral and `NewWindow`); elsewhere the browser. Downloads use WebView2's own UI. A failed navigation shows "Can't reach <server>" with Try Again and Change Server… (cancellations and downloads are ignored). A crashed or hung render process reloads; when the browser process dies the window starts a new environment and web view.
- **Bridge.** `AddScriptToExecuteOnDocumentCreatedAsync(Bridge.Script)` defines, in the top frame only, a frozen `window.candelaShell = { version: 1, platform: "windows", post }`; `post` calls `chrome.webview.postMessage`. `WebMessageReceived` accepts only messages whose `Source` is on the server's origin and `v === 1`. `{ v: 1, type: "openWindow", path }` opens a window on `path` (starts with `/`, not `//`, no backslash, under 2048 characters, taken relative to the server address, must stay on its origin). `{ v: 1, type: "key", name }` is the shell script's own message for the keys above; it is not part of the web app's contract.
- **Settings of the web view.** User agent + ` CandelaDesktop/<version>`, status bar off, swipe navigation and pinch zoom off, dev tools only in Debug builds, the context menu without Back, Forward, Reload, Save as, Print, Share, Web capture and QR code.

## Build and run

Needs Windows, the .NET 10 SDK and the Windows SDK (Visual Studio 2022 17.14+ with the WinUI workload, or the plain SDKs). From `apps/windows`:

```powershell
dotnet test tests/Candela.Shell.Core.Tests                 # any OS
dotnet build src/Candela.Desktop -c Debug -p:Platform=x64   # or ARM64
src\Candela.Desktop\bin\x64\Debug\net10.0-windows10.0.19041.0\win-x64\Candela.exe
```

The core tests also run on macOS and Linux with the .NET SDK.

## CI

- `.github/workflows/windows.yml`, on pushes to `main` and pull requests that touch `apps/windows/**`: the core tests on ubuntu, and on `windows-latest` the tests, `dotnet build -c Release` for x64 and ARM64, and a smoke run. Not a required check (it is path-filtered).
- The smoke run starts the x64 `Candela.exe` with a saved server `http://127.0.0.1:8080/` (Python's `http.server` serving `smoke/`) and `CANDELA_SMOKE_LOG` set, which makes the app write what its windows do to that file. The page asks for windows through the bridge's `openWindow`, `window.open` and a synthetic Ctrl+N keydown; the step passes when all of them loaded and `window.candelaShell.platform` is `"windows"`. Without the variable the app writes nothing.
- Release: the `windows` job in `release.yml` (x64 and arm64), also run on pull requests that change packaging; see "Packaging and updates".

## Packaging and updates

Decided (owner, Dec 2026): [Velopack](https://velopack.io), updates from GitHub Releases, **unsigned** for now (SmartScreen warns on the first start).

- `release.yml` job `windows`, one per architecture: `dotnet publish -r win-<arch> --self-contained` with the tag's version, then `vpk pack` (the `vpk` tool's version must equal the `Velopack` package version in `Candela.Desktop.csproj`, today 1.2.161). Pack id `Candela.Desktop`, title "Candela", channel `win-x64` or `win-arm64`, so both live in one GitHub Release, and `--framework webview2`, so Setup installs the WebView2 runtime where it is missing (Windows 10).
- Files on the Release, per architecture: `Candela.Desktop-win-<arch>-Setup.exe` (the installer people download), `Candela.Desktop-win-<arch>-Portable.zip` (used by the Scoop manifest), the full `.nupkg` and the feed (`releases.win-<arch>.json`, `assets.win-<arch>.json`, `RELEASES-win-<arch>`) that the updater reads.
- Setup installs per user, without admin rights, into `%LOCALAPPDATA%\Candela.Desktop` (the pack id; deliberately not `%LOCALAPPDATA%\Candela`, where the app keeps its settings and web view data, which an uninstall would otherwise delete), and adds Start menu and desktop shortcuts with the exe's icon. Uninstall from Settings → Apps.
- `Program.Main` runs `VelopackApp.Build().Run()` before anything else (the installer and the updater start the app with their own arguments), so the XAML-generated `Main` is off (`DISABLE_XAML_GENERATED_MAIN`).
- `Updates.CheckAsync` runs once per start in the background: when the app was installed by Velopack, it looks for a newer release of its own channel on GitHub, downloads it and has it installed when the app quits (no dialog, no restart). A pre-release only updates to pre-releases. Builds, the portable copy started from a folder that Velopack did not set up, and the smoke run skip it.
- No delta packages yet (they need the previous release downloaded before `vpk pack`, with `vpk download github`).
- Signing later: a certificate in secrets and `vpk pack --signParams`, run only when the secret exists.

## Not done yet

- `candela://` protocol registration (Velopack's install hooks would be the place).
- Native notifications through the bridge, passkeys through the system browser (see architecture.md, "Limits").
- One instance: starting `Candela.exe` again starts a second process (it shares the web view data, so it works, but it does not hand over to the first one).
- Zoom range: the WinUI `WebView2` control does not expose the zoom factor, so zoom is WebView2's own (25 % to 500 %), not the 50 % to 200 % of the Mac.

## Status

Built: everything under "What the shell does", and the packages under "Packaging and updates" (CI builds them). It builds for x64 and ARM64 and its core tests pass in CI. The CI smoke run (Windows Server 2025, x64) shows the app starting, a window loading a page in WebView2, the bridge script, and new windows from `openWindow`, `window.open` and the Ctrl+N script path, with one shared `localStorage`.

**It has never run on a real Windows machine or been looked at.** Untested: how the title bar, Mica, the menu and the caption buttons look (light and dark), real keyboard input (does WinUI also fire its accelerators while the web view has focus; the code steps aside if so), full screen, the "Can't reach" view, Change Server, the saved window frame, arm64, Windows 10 and the missing-runtime window, and the real web app on candelatrade.online. Check those first.

**Packaging never tried on a real machine:** running `Setup.exe` (SmartScreen, the WebView2 bootstrapper on Windows 10, shortcuts and their icon), the icon in the title bar and taskbar, an update from one release to the next (needs two tagged releases), uninstall, the portable zip and Scoop, arm64.
