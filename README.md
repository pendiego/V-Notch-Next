<div align="center">

# V-Notch Next

**A notch / Dynamic Island overlay for Windows, written in Rust.**

Media, timers, audio, clipboard, AI usage limits and more, folded into a pill at the top of your screen.

[![Release](https://img.shields.io/github/v/release/pendiego/V-Notch-Next?style=flat-square)](https://github.com/pendiego/V-Notch-Next/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/pendiego/V-Notch-Next/ci.yml?style=flat-square&label=build)](https://github.com/pendiego/V-Notch-Next/actions)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows%2010%2B%20x64-0078D4?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-native-orange?style=flat-square&logo=rust)

[Download](#download) · [Features](#features) · [Build](#build-from-source) · [Documentation](#documentation) · [Licence](#licence)

</div>

---

V-Notch Next is a native Windows app with no .NET runtime and no installer. It is a fork of
[w0otdev/V-Notch](https://github.com/w0otdev/V-Notch) (Apache-2.0) with its own branding, settings window and
release pipeline. The application code is Rust. The only non-Rust sources are the HLSL shader of the glass
effect, which is compiled at runtime for Direct3D 11, and a small PowerShell launcher string for the Claude
Code status line (see below); the rest are assets (fonts, icons, locales).

## Download

1. Grab `V-Notch-Next-vX.Y.Z-windows-x64.zip` from the [Releases](https://github.com/pendiego/V-Notch-Next/releases) page.
2. Unzip it anywhere and run `vnotch.exe`.

Requires Windows 10 or later, x64. Nothing is installed; the app keeps its settings and data under your user
profile.

## Features

The notch folds into a small pill and expands on hover or click into pages you can reorder in **Settings**.

| Page | What it does |
|---|---|
| **Media** | Now-playing card with artwork, progress, transport controls, lyrics and a visualizer. |
| **Timer** | Countdown timer and reminders, with a completion animation and notification. |
| **Audio mixer** | Per-app volume and output / input device switching. |
| **Clipboard tray** | Recent clipboard history with sensitive-content filtering. |
| **Camera** | Live camera view from the notch, with a selectable camera. |
| **Notes** | Short notes kept next to the rest of your widgets. |
| **Controls** | Wi-Fi, Bluetooth and other quick toggles. |
| **Battery** | Battery status, plus the batteries of connected devices. |
| **AI Subscriptions** | Remaining allowance and reset times of your Codex and Claude Code plans. |

Around the pages:

- **Folded pill:** shows what matters at a glance (music, timer, charging, weather, privacy indicators) with a liquid animation.
- **Dynamic Island mode** and a **Liquid Glass** skin with adjustable bevel and refraction.
- **Spotlight search**, **live translation** (see [Translation](docs/TRANSLATION_LITE.md): offline, CPU-only) and an **agent card** that answers Claude Code / Codex permission requests from the notch.
- **Settings window** with backup and transfer, drag-to-reorder pages, accent colour and per-feature privacy switches.
- **17 languages**: Arabic, Chinese, Dutch, English, French, German, Hindi, Indonesian, Italian, Japanese, Korean, Polish, Portuguese, Russian, Spanish, Turkish and Vietnamese.

### AI usage monitoring

Turn on **Settings → AI Subscriptions → Track my subscriptions** (off by default) to see the limits of your Codex
and Claude Code subscriptions in the expanded notch. It only reads limits; it never sends prompts or opens
sessions.

- **Codex** is read from the local Codex CLI.
- **Claude Code** is read through a status-line bridge. **Connect Claude Code** sets a `statusLine` command that
  launches the Rust subcommand `vnotch.exe --claude-statusline` through `powershell.exe -EncodedCommand`. PowerShell
  is only the launcher, chosen so the command line does not depend on shell quoting rules; no script file is installed.
  If you already have a status line, it is kept and chained, and **Remove Claude bridge** restores it. Nothing but
  quota percentages, reset times and the observation time is stored.

Details, privacy notes and manual setup: [docs/AI_ACCOUNT_USAGE.md](docs/AI_ACCOUNT_USAGE.md).

## Build from source

Needs the stable Rust toolchain for `x86_64-pc-windows-msvc`.

```powershell
cd rust
cargo build --release --locked -p vnotch-app
# -> rust/target/release/vnotch.exe
```

Checks used by CI and during development:

```powershell
cd rust
cargo test -p vnotch-core
cargo clippy -p vnotch-core -p vnotch-app --all-targets
```

The workspace keeps the upstream layout: `Fonts/`, `Locales/`, `Services/icons/`, `Security/`, `Tests/golden/` and
`docs/` are read by the crates at compile time, so build from a full checkout.

### Repository layout

| Path | Contents |
|---|---|
| `rust/crates/vnotch-app` | The `vnotch.exe` shell: windows, widgets, rendering, settings UI. |
| `rust/crates/vnotch-core` | Platform-independent logic: settings, parsers, policies, AI usage, clipboard, translation. |
| `rust/crates/vnotch-ffi` | Win32 and system integration (audio, power, Bluetooth, camera, SIMD paths). |
| `rust/crates/vnotch-uninstall` | The uninstaller, run in-process by `vnotch.exe --uninstall`. |
| `rust/crates/vnotch-bench` | Criterion benchmarks. |
| `Locales/`, `Fonts/`, `Services/icons/` | Translations, bundled fonts, icons. |
| `Tests/golden/` | Golden fixtures shared by the differential tests. |
| `docs/` | Feature docs, privacy policy, terms, third-party notices, performance notes. |

## Releases

`.github/workflows/release.yml` builds and publishes a release automatically:

- On every push to `main` or `master` it reads `version` from `rust/Cargo.toml` (`[workspace.package]`).
- If the release `v<version>` does not exist yet, it builds `vnotch.exe` in release mode with that version stamped
  in, zips it with the licence files and publishes `v<version>`.
- To ship a new release, bump the version in `rust/Cargo.toml` (and `rust/Cargo.lock`) and push.
- It can also be started by hand from the Actions tab (`Run workflow`).

Pull requests and branch pushes run `.github/workflows/ci.yml`, which does a locked release build.

## Documentation

| Document | Topic |
|---|---|
| [AI account usage](docs/AI_ACCOUNT_USAGE.md) | Codex and Claude Code limits, bridge setup, privacy. |
| [Lightweight translation](docs/TRANSLATION_LITE.md) | Offline SMaLL-100 INT8 translation model. |
| [Screen capture validation](docs/SCREEN_CAPTURE_VALIDATION.md) | How capture behaviour is validated. |
| [Privacy policy](docs/PRIVACY_POLICY.md) · [Terms of service](docs/TERMS_OF_SERVICE.md) | Policies inherited from upstream. |
| [Third-party notices](docs/THIRD_PARTY_NOTICES.md) | Bundled fonts, models and libraries. |
| [Performance notes](docs/performance-audit-status.md) | Hot paths, pipeline benchmarks and optimisations. |

## Credits

V-Notch Next builds on [V-Notch](https://github.com/w0otdev/V-Notch) by w0otdev and viper1aa.

## Licence

Apache-2.0, see [LICENSE](LICENSE) and [NOTICE](NOTICE). Bundled fonts are listed in
[docs/THIRD_PARTY_NOTICES.md](docs/THIRD_PARTY_NOTICES.md).
