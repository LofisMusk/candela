# apps/windows: Windows (WinUI 3)

**Decision (owner, Dec 2026):** the desktop apps show the web app in a thin native shell around the system's web view (WinUI 3 + WebView2); see [docs/architecture.md](../../docs/architecture.md#desktop-apps). The screens described below are not built further; this guide is rewritten when the shell is built.

Read first: [docs/design.md](../../docs/design.md), [docs/keybindings.md](../../docs/keybindings.md), [crates/AGENTS.md](../../crates/AGENTS.md) (ffi).

## Stack

- C# / .NET 9+, WinUI 3 (Windows App SDK), MVVM with CommunityToolkit.Mvvm. Windows 10 1809+ minimum (WinUI 3 requirement); designed for Windows 11.
- Rust core via `uniffi-bindgen-cs` C# bindings over `candela_ffi.dll` (x64 + arm64).
- Chart: `SwapChainPanel`, with its swap chain created by `candela-chart` (wgpu DX12).

## UI rules

- Mica backdrop on the window, custom title bar with the symbol search box, Fluent controls (`CommandBar`, `NavigationView` used sparingly), dense layout per design.md (left drawing toolbar, right panel, bottom panel).
- All shortcuts are `KeyboardAccelerator`s from the shared keymap.
- Settings in a separate window/page.

## Platform integration

- Notifications: Windows App SDK app notifications while running; ntfy desktop/web otherwise.
- Passkeys: system browser / WebView2 to the server's passkey page with a `candela://` protocol activation callback (Windows Hello handles the passkey).
- Tokens in the Windows Credential Locker (`PasswordVault`).
- Installer and updates: Velopack, updating from GitHub Releases; unsigned for now (owner, Dec 2026).

## Build and CI

- `dotnet build`/`msbuild` on `windows-latest`. Add the job to `release.yml` at the `# >>> windows` marker.

## Status

Not started (begins in M4).
