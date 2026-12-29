# Contributing to Candela

Thanks for your interest! Candela is a small hobby project. Contributions are welcome as long as they follow the rules below.

## Licensing of contributions

- Candela is free software under the [GNU Affero General Public License, version 3](LICENSE) (AGPL-3.0-only). You may use, study, change and share it; copies and modified versions, including ones run as a service for others, must stay under the same license and come with their source.
- Every contribution is covered by the [Contributor License Agreement](CLA.md). You agree to it by signing off your commits:

  ```bash
  git commit -s -m "pine: support switch expressions"
  ```

  This adds `Signed-off-by: Your Name <you@example.com>` to the commit. Pull requests with commits that are not signed off are not merged.
- **Never** copy code, icons, images, fonts or other assets from TradingView, and never copy them from projects under a copyleft license (GPL, AGPL, LGPL) or "all rights reserved". Third-party code must be under a permissive license (MIT, Apache-2.0, BSD, ISC, MPL-2.0, Zlib) and be marked as such: copyleft code would tie the project to its authors' terms (and GPL-2.0-only cannot be combined with the AGPL at all). Candela may *behave* like TradingView (layout, keyboard shortcuts, Pine Script semantics), but everything is written from scratch.

## Before you start

1. Read [AGENTS.md](AGENTS.md). It is written for AI agents but is the best short overview of the architecture and the rules for humans too.
2. Read the `AGENTS.md` of the area you are working in (e.g. [crates/pine/AGENTS.md](crates/pine/AGENTS.md), [apps/android/AGENTS.md](apps/android/AGENTS.md)).
3. For anything bigger than a bug fix, open an issue first and describe what you want to do.

## Development setup

| Area | Requirements |
|---|---|
| Rust core + server | Rust (version pinned in `rust-toolchain.toml`), PostgreSQL 16+ or Docker |
| Apple apps | macOS, Xcode 26+ |
| Android | Android Studio / JDK 21+, Android SDK |
| Windows | Windows 11, Visual Studio 2022+ with the WinUI / Windows App SDK workload, .NET 9+ |
| Linux | GTK 4.14+, libadwaita 1.5+ development packages |
| Web | Node.js 22+ |

Core checks, which must pass before every pull request:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Each app directory documents its own build and test commands in its `AGENTS.md`.

## Pull requests

- One logical change per pull request; keep it reviewable.
- Commit messages: `area: short imperative summary`, e.g. `server: add passkey registration`, `apps/apple: watchlist screen`. Areas match the top-level directories (`pine`, `ta`, `chart`, `market`, `paper`, `client`, `server`, `apps/<platform>`, `docs`, `ci`).
- Add tests for logic changes. Pine Script features need golden tests (see [crates/pine/AGENTS.md](crates/pine/AGENTS.md)).
- UI changes: attach screenshots (light and dark theme) and follow [docs/design.md](docs/design.md).
- Update docs when behaviour, configuration or the API changes.

## Reporting bugs and security issues

- Bugs and feature requests: GitHub issues, using the templates.
- Security issues: please **do not** open a public issue. Use GitHub's private vulnerability reporting ("Security" tab → "Report a vulnerability").
