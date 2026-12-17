<div align="center">

<img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/Services/icons/logo.png" alt="V-Notch Next logo" width="112">

# V-Notch Next

**A notch / Dynamic Island overlay for Windows, written in Rust.**

Media, timers, audio, clipboard, calendar, LocalSend, AI usage limits and more,<br>
folded into a pill at the top of your screen.

[![Release](https://img.shields.io/github/v/release/pendiego/V-Notch-Next?style=flat-square)](https://github.com/pendiego/V-Notch-Next/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/pendiego/V-Notch-Next/ci.yml?style=flat-square&label=build)](https://github.com/pendiego/V-Notch-Next/actions)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows%2010%2B%20x64-0078D4?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-native-orange?style=flat-square&logo=rust)

**[Download](#-download)** · [Features](#-features) · [Gallery](#-gallery) · [Build](#-build-from-source) · [Docs](#-documentation) · [Licence](#-licence)

<br>

<img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_media.png" alt="Expanded notch on the Media page" width="720">

<sub>The expanded notch on the Media page.</sub>

</div>

---

V-Notch Next is a native Windows app with no .NET runtime. It is a fork of
[w0otdev/V-Notch](https://github.com/w0otdev/V-Notch) (Apache-2.0) with its own branding, settings window and
release pipeline.

> [!NOTE]
> The application code is Rust. The only non-Rust sources are the HLSL shader of the glass effect, compiled at
> runtime for Direct3D 11, and a small PowerShell launcher string for the Claude Code status line
> ([see below](#ai-usage-monitoring)). The rest are assets (icons, locales).

## 📦 Download

Get the latest build from the [Releases](https://github.com/pendiego/V-Notch-Next/releases) page:

| | File | Notes |
|---|---|---|
| **Installer** | `V-Notch-Setup.exe` | Per-user install (no admin). Can start with Windows and updates itself from signed releases. |
| **Portable** | `V-Notch-Next-vX.Y.Z-windows-x64.zip` | Unzip anywhere and run `vnotch.exe`. |

Requires Windows 10 or later, x64. Settings and data are kept under your user profile.

<a href="https://slint.dev">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg">
    <img alt="Made with Slint" src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" width="140">
  </picture>
</a>

## ✨ Features

The notch folds into a small pill and expands on hover or click into pages. In **Settings → Appearance** you choose
which pages appear and in what order; any page can be hidden, as long as one stays.

| Page | What it does |
|---|---|
| 🎵 **Media** | Now-playing card with artwork, progress, transport controls and a visualizer. Synced lyrics sit in their own column with word-by-word karaoke, and Spotify tracks can play their Canvas video behind them (opt-in, see [privacy policy](docs/PRIVACY_POLICY.md)). |
| ⏱️ **Timer** | Countdown timer and reminders, with a completion animation and notification. |
| 🔊 **Audio mixer** | Per-app volume and output / input device switching. |
| 📋 **Clipboard tray** | Searchable clipboard history with category filters, pinning, a PIN-locked Private space and sensitive-content filtering. Drag files onto the notch or onto a category chip; drag chips to reorder them. |
| 📷 **Camera** | Live camera view from the notch, with a selectable camera. |
| 📝 **Notes** | Short notes kept next to the rest of your widgets. |
| 🎛️ **Controls** | Wi-Fi, Bluetooth and other quick toggles. |
| 🔋 **Battery** | Battery status, plus Bluetooth devices, 2.4 GHz receivers and cabled HID devices that report a battery level (read natively, see [wireless protocol sources](docs/wireless-protocol-sources.md)). |
| 📅 **Calendar** | Upcoming events from your iCal feeds. |
| 📤 **LocalSend** | Send the clipboard or files to phones and PCs on your network running [LocalSend](https://localsend.org). |
| 🤖 **AI Subscriptions** | Remaining allowance and reset times of your Codex and Claude Code plans. |
| 🧑‍💻 **Agents** | Which coding-agent CLIs run (Claude Code, Codex, Antigravity, Oh My Pi), what their sessions do, on which project, and which one is in use. Off by default. |

Around the pages:

- **Folded pill:** shows what matters at a glance (music, timer, charging, weather, privacy indicators) with a liquid animation. Swipe it left or right to skip tracks, double-tap to play or pause, swipe down for the clipboard; hovering the artwork shows the title.
- **Dynamic Island mode** and a **Liquid Glass** skin that blurs and refracts the desktop behind the notch, with grain, rim lighting and a light that follows the pointer.
- **Spotlight search** (Alt+Space) that grows out of the notch, with Ctrl+1..9, inline completion, pinned apps and quick actions (open, run as administrator, show in folder, copy path), **live translation** ([offline, CPU-only](docs/TRANSLATION_LITE.md)) and an **agent card** that answers Claude Code / Codex permission requests from the notch.
- **Voice typing:** press a shortcut, speak, and the text is typed into the active app. Runs on this PC with Whisper (OpenVINO on an Intel NPU from `storage.openvinotoolkit.org`, whisper.cpp with Vulkan GPU acceleration via `Whisper.net.Runtime.Vulkan` from `api.nuget.org` on Vulkan 1.2+ GPUs, or topology-tuned whisper.cpp on CPU from GitHub, with models from Hugging Face); you pick a model (Tiny to Large v3 Turbo, 30 to 570 MB) and it is installed from Settings only after you confirm. Settings let you pick the microphone, raise its gain and test its level.
- **Motion from the original V-Notch:** expand, collapse, tab switches, cards and menus use the original app's timings and curves; battery saver shortens them.
- **Settings window** with content presets (Minimal, Balanced, Everything), backup and transfer, accent colour and per-feature privacy switches.
- **17 languages:** Arabic, Chinese, Dutch, English, French, German, Hindi, Indonesian, Italian, Japanese, Korean, Polish, Portuguese, Russian, Spanish, Turkish and Vietnamese.

### AI usage monitoring

Turn on **Settings → AI Subscriptions → Track my subscriptions** (off by default) to see the limits of your Codex
and Claude Code subscriptions in the expanded notch. It only reads limits; it never sends prompts or opens
sessions.

- **Codex** is read from the local Codex CLI.
- **Claude Code** is read through a status-line bridge. **Connect Claude Code** sets a `statusLine` command that
  launches the Rust subcommand `vnotch.exe --claude-statusline` through `powershell.exe -EncodedCommand`. PowerShell
  is only the launcher, chosen so the command line does not depend on shell quoting rules; no script file is installed.
  If you already have a status line, it is kept and chained, and **Remove Claude bridge** restores it.

> [!TIP]
> Nothing but quota percentages, reset times and the observation time is stored. Details, privacy notes and manual
> setup: [docs/AI_ACCOUNT_USAGE.md](docs/AI_ACCOUNT_USAGE.md).

## 🖼️ Gallery

### The folded pill

<table>
  <tr>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/pill_music.png" alt="Music pill" height="40"><br><sub>Music</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/pill_timer.png" alt="Timer pill" height="40"><br><sub>Timer</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/pill_ai.png" alt="AI usage pill" height="40"><br><sub>AI usage</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/pill_charging.png" alt="Charging pill" height="40"><br><sub>Charging</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/pill_sensors.png" alt="Sensors pill" height="40"><br><sub>Sensors</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/pill_privacy.png" alt="Privacy indicator pill" height="40"><br><sub>Privacy indicators</sub></td>
  </tr>
</table>

### Expanded pages

<table>
  <tr>
    <td align="center" width="50%"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_timer.png" alt="Timer page"><br><sub>Timer</sub></td>
    <td align="center" width="50%"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_secondary.png" alt="Clipboard tray page"><br><sub>Clipboard tray</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_audiomixer.png" alt="Audio mixer page"><br><sub>Audio mixer</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_controls.png" alt="Controls page"><br><sub>Controls</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_battery_full.png" alt="Battery page"><br><sub>Battery</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_aiusage.png" alt="AI Subscriptions page"><br><sub>AI Subscriptions</sub></td>
  </tr>
</table>

## 🛠️ Build from source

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

> [!IMPORTANT]
> The workspace keeps the upstream layout: `Locales/`, `Services/icons/`, `Security/`, `Tests/golden/` and
> `docs/` are read by the crates at compile time, so build from a full checkout.

<details>
<summary><b>Repository layout</b></summary>

<br>

| Path | Contents |
|---|---|
| `rust/crates/vnotch-app` | The `vnotch.exe` shell: windows, widgets, rendering, settings UI. |
| `rust/crates/vnotch-core` | Platform-independent logic: settings, parsers, policies, AI usage, clipboard, translation. |
| `rust/crates/vnotch-ffi` | Win32 and system integration (audio, power, Bluetooth, camera, SIMD paths). |
| `rust/crates/vnotch-uninstall` | The uninstaller, run in-process by `vnotch.exe --uninstall`. |
| `rust/crates/vnotch-bench` | Criterion benchmarks. |
| `Locales/`, `Services/icons/` | Translations, app icon and logo. |
| `Tests/golden/` | Golden fixtures shared by the differential tests. |
| `docs/` | Feature docs, privacy policy, terms, third-party notices, performance notes. |

</details>

<details>
<summary><b>How releases are made</b></summary>

<br>

`.github/workflows/release.yml` builds and publishes a release automatically:

- On every push to `main` or `master` it reads `version` from `rust/Cargo.toml` (`[workspace.package]`).
- If the release `v<version>` does not exist yet, it builds `vnotch.exe` in release mode with that version stamped
  in and publishes `v<version>` with the portable zip, `SHA256SUMS.txt` and `V-Notch-Setup.exe`. When the
  `UPDATE_SIGNING_KEY` secret is set, it also attaches the signed update manifest the auto-updater checks.
- To ship a new release, bump the version in `rust/Cargo.toml` (and `rust/Cargo.lock`) and push.
- Release notes are generated from Conventional Commits by `.github/scripts/generate_changelog.py`; optional
  highlights or overrides can be placed in `.github/release-notes/v<version>.md`.
- It can also be started by hand from the Actions tab (`Run workflow`).

Pull requests and branch pushes run `.github/workflows/ci.yml`, which does a locked release build.

</details>

## 📚 Documentation

| Document | Topic |
|---|---|
| [AI account usage](docs/AI_ACCOUNT_USAGE.md) | Codex and Claude Code limits, bridge setup, privacy. |
| [Lightweight translation](docs/TRANSLATION_LITE.md) | Offline SMaLL-100 INT8 translation model. |
| [Wireless protocol sources](docs/wireless-protocol-sources.md) | Where the 2.4 GHz / HID battery protocols come from. |
| [Screen capture validation](docs/SCREEN_CAPTURE_VALIDATION.md) | How capture behaviour is validated. |
| [Performance notes](docs/performance-audit-status.md) | Hot paths, pipeline benchmarks and optimisations. |
| [Privacy policy](docs/PRIVACY_POLICY.md) · [Terms of service](docs/TERMS_OF_SERVICE.md) · [Third-party notices](docs/THIRD_PARTY_NOTICES.md) | What the app reads and sends, the terms of use, and third-party licences. |

## 🙏 Credits

V-Notch Next builds on [V-Notch](https://github.com/w0otdev/V-Notch) by w0otdev and viper1aa.

## 📄 Licence

Apache-2.0, see [LICENSE](LICENSE) and [NOTICE](NOTICE). Code derived from [V-Notch](https://github.com/w0otdev/V-Notch)
by w0otdev and contributors keeps their copyright. Third-party crates, icons and brand marks are listed in
[docs/THIRD_PARTY_NOTICES.md](docs/THIRD_PARTY_NOTICES.md). The UI uses [Slint](https://slint.dev) under the Slint
Royalty-free Desktop, Mobile, and Web Applications License 2.0 (attribution badge under [Download](#-download));
`rust/vendor/i-slint-renderer-software` is a modified copy of its software renderer under the same licence.
