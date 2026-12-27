<div align="center">

<img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/Services/icons/logo.png" alt="V-Notch Next logo" width="112">

# V-Notch Next

**A native notch and Dynamic Island overlay for Windows, written in Rust.**

Media, timers, audio mixer, clipboard history, screen capture, voice typing, LocalSend, and AI usage limits folded into a pill at the top of your screen.

[![Release](https://img.shields.io/github/v/release/pendiego/V-Notch-Next?style=flat-square)](https://github.com/pendiego/V-Notch-Next/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/pendiego/V-Notch-Next/ci.yml?style=flat-square&label=build)](https://github.com/pendiego/V-Notch-Next/actions)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows%2010%2B%20x64-0078D4?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-native-orange?style=flat-square&logo=rust)

**[Download](#download)** · [Features](#features) · [Gallery](#gallery) · [Build from source](#build-from-source) · [Documentation](#documentation) · [Licence](#licence)

<br>

<img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_media.png" alt="Expanded notch on the Media page" width="720">

<sub>The expanded notch on the Media page.</sub>

</div>

---

V-Notch Next is a native Windows application with no .NET runtime. It is a fork of
[w0otdev/V-Notch](https://github.com/w0otdev/V-Notch) (Apache-2.0) with its own branding, Slint UI, settings window,
and release pipeline.

> [!NOTE]
> The application code is Rust, with its interface in Slint markup (`.slint` files). The only other code it runs is
> a short PowerShell launcher string for the Claude Code status line ([see below](#ai-usage-monitoring)). The
> remaining files are assets (icons and locale files) and the Python and TypeScript tooling under `docs/design/`
> and `.github/scripts/`.

## Download

Get the latest build from the [Releases](https://github.com/pendiego/V-Notch-Next/releases) page:

| Distribution | File | Notes |
|---|---|---|
| **Installer** | `V-Notch-Setup.exe` | Per-user install (no admin required). Can start with Windows and updates itself from signed releases. |
| **Portable** | `V-Notch-Next-vX.Y.Z-windows-x64.zip` | Unzip anywhere and run `vnotch.exe`. |

Requires Windows 10 or later (x64). Settings and user data are stored under your user profile.

<a href="https://slint.dev">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg">
    <img alt="Made with Slint" src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" width="140">
  </picture>
</a>

## Features

The notch collapses into a small pill at the top of the display and expands into pages when you click it (or on hover, with **Expand on hover** on). In
**Settings -> Expanded notch -> Notch tabs**, you can choose which pages appear and drag to reorder them; any page can be hidden as
long as at least one remains enabled.

### Expanded pages

| Page | Capabilities |
|---|---|
| **Media** | Now-playing card with artwork, progress bar, transport controls, and a visualizer. Synced lyrics sit in their own column with word-by-word karaoke, and Spotify tracks can play their Canvas video behind them (opt-in; see the [privacy policy](docs/PRIVACY_POLICY.md)). |
| **Timer** | Clock, month calendar and countdown with a completion animation and sound, plus white-noise sounds that can follow the timer. |
| **Audio mixer** | Per-application volume sliders and output / input device switching. |
| **Clipboard tray** | Searchable clipboard history with category filters, pinning, a PIN-locked Private space, and sensitive-content filtering. Drag files onto the notch or onto a category chip; drag chips to reorder them. |
| **Notes** | Notes in folders with search, plus reminders typed in plain language ("in 10 minutes", "at 15:00"). |
| **Controls** | Wi-Fi, Bluetooth, dark theme, keep awake and always-on-top tiles, battery, CPU/memory/GPU/network load, external monitor brightness (DDC/CI), and lock, sleep, restart and shut down. |
| **Battery** | System battery status, plus Bluetooth devices, 2.4 GHz receivers, and cabled HID devices that report a battery level (read natively; see [wireless protocol sources](docs/wireless-protocol-sources.md)). |
| **Calendar** | Upcoming events from configured iCal feeds (tab off by default). |
| **LocalSend** | Send the clipboard or files to phones and PCs on your local network running [LocalSend](https://localsend.org), and receive their files and text in the notch (each offer is asked first; optional PIN). |
| **AI Subscriptions** | Remaining allowance and reset times for your Codex, Claude Code, Antigravity, OpenCode Go, and GitHub Copilot plans (off by default). |
| **OBS** | Record, stream and switch scenes in OBS Studio through its local WebSocket server (off by default). |
| **Teleprompter** | Scrolls a pasted script by speed or by following your voice, hidden from screen captures while it shows (tab off by default). |
| **Agents** | Shows which coding-agent CLIs are running (Claude Code, Codex, Antigravity, Oh My Pi), what their sessions are doing, on which project, and which one is active (off by default). |

### Beyond the pages

- **Folded pill:** displays glanceable status (music, timer, charging, weather, call time with a mute button, AI limits, voice-dictation time) and privacy dots for the microphone, camera, screen capture and location, with a liquid animation. While music plays, swipe left or right to skip tracks, double-tap to play or pause, or swipe down to open the clipboard; hover the artwork to show the track title. It can also announce the next calendar event with a Join button, show the current lyric line, GitHub checks in progress and Caps Lock or keyboard layout changes, and the notch can follow the focused monitor; break and water reminders are available as cards.
- **Appearance and visibility:** includes a Dynamic Island mode and a Liquid Glass skin that blurs and refracts the desktop behind the notch, with grain, rim lighting, and a highlight that follows the pointer. Automatically hides over fullscreen games and apps. **Invisible mode** hides the notch from screen captures (`WDA_EXCLUDEFROMCAPTURE`) and the tray icon (see [screen capture validation](docs/SCREEN_CAPTURE_VALIDATION.md)).
- **Motion:** expand, collapse, tab switches, cards, and menus follow the original V-Notch timings and easing curves; battery saver shortens them.
- **Spotlight search (`Alt+Space`):** expands out of the notch with `Ctrl+1..9` quick selection, inline completion, pinned apps, quick actions (open, run as administrator, show in folder, copy path), and an agent card to answer Claude Code and Codex permission requests directly from the notch.
- **Screen capture:** configurable global hotkeys for area screenshots, full-monitor screenshots, OCR text recognition, a screen colour picker, and QR code scanning.
- **Voice typing:** press a shortcut, speak, and the transcribed text is typed into the focused window. Runs locally using OpenVINO on an Intel NPU (from `storage.openvinotoolkit.org`), `whisper.cpp` with Vulkan GPU acceleration via `Whisper.net.Runtime.Vulkan` (from `api.nuget.org` on Vulkan 1.2+ GPUs), or topology-tuned `whisper.cpp` on CPU (from GitHub), with models from Hugging Face (Tiny to Large v3 Turbo, 30 to 570 MB) installed from Settings only after you confirm. You can also use your own Whisper ggml `.bin` model file, set a single-key shortcut such as Right Ctrl, and choose whether the transcript goes to the active window, the clipboard, or both, with a Copy button on the notch. Settings also let you pick the microphone, adjust input gain, and test its level. Downloaded models keep working across in-app updates, and the uninstaller keeps them by default.
- **Settings window:** 15 pages that show one group at a time, with search, backup and transfer, accent colour customization, and per-feature privacy switches.
- **17 languages:** Arabic, Chinese, Dutch, English, French, German, Hindi, Indonesian, Italian, Japanese, Korean, Polish, Portuguese, Russian, Spanish, Turkish, and Vietnamese.

### AI usage monitoring

Turn on **Settings -> AI Subscriptions -> Accounts -> Track subscription limits** (off by default) to view the limits of your Codex,
Claude Code, Antigravity, OpenCode Go, and GitHub Copilot subscriptions in the expanded notch. It only reads usage limits; it never sends prompts or
opens a Claude Code session.

- **Codex** is read from the local Codex CLI.
- **Claude Code** is read from `claude -p "/usage"` every 2 minutes, falling back to a status-line bridge, then Oh My Pi. **Connect Claude Code** configures a `statusLine` command that
  launches the Rust subcommand `vnotch.exe --claude-statusline` via `powershell.exe -EncodedCommand`. PowerShell is
  used solely as the launcher so the command line does not depend on shell quoting rules; no script file is written.
  Any existing status line is preserved and chained, and **Remove Claude bridge** restores the previous configuration.
- **Antigravity** is read from the `/usage` report of the Antigravity CLI (`agy`), every 5 minutes.
- **OpenCode Go** is read every 2 minutes from Oh My Pi (`omp usage`) or, without it, from opencode.ai using the key
  saved by the OpenCode CLI.
- **GitHub Copilot** (off by default) is read every 5 minutes with `gh api /copilot_internal/user`, using the GitHub
  CLI's sign-in.

> [!TIP]
> Only quota percentages, reset times, and observation timestamps are stored. See [docs/AI_ACCOUNT_USAGE.md](docs/AI_ACCOUNT_USAGE.md)
> for details, privacy notes, and manual setup.

## Gallery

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
  <tr>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/pill_meeting.png" alt="Call pill" height="40"><br><sub>Call</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/pill_voice.png" alt="Voice typing pill" height="40"><br><sub>Voice typing</sub></td>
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
  <tr>
    <td align="center" width="50%"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_notes.png" alt="Notes page"><br><sub>Notes</sub></td>
    <td align="center" width="50%"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_localsend.png" alt="LocalSend page"><br><sub>LocalSend</sub></td>
  </tr>
  <tr>
    <td align="center" width="50%"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_calendar.png" alt="Calendar page"><br><sub>Calendar</sub></td>
    <td align="center" width="50%"><img src="https://raw.githubusercontent.com/pendiego/V-Notch-Next/master/docs/design/assets/page_agents.png" alt="Agents page"><br><sub>Agents</sub></td>
  </tr>
</table>

## Build from source

Requires the stable Rust toolchain for `x86_64-pc-windows-msvc`.

```powershell
cd rust
cargo build --release --locked -p vnotch-app
# -> rust/target/release/vnotch.exe
```

Checks used during development:

```powershell
cd rust
cargo test -p vnotch-core
cargo clippy -p vnotch-core -p vnotch-app --all-targets
```

> [!IMPORTANT]
> The workspace keeps the upstream layout: `Locales/`, `Services/icons/`, `Security/`, `Tests/golden/`, and
> `docs/` are read by the crates at compile time, so build from a full checkout.

<details>
<summary><b>Repository layout</b></summary>

<br>

| Path | Contents |
|---|---|
| `rust/crates/vnotch-app` | The `vnotch.exe` shell: windows, Slint UI, widgets, capture, speech, and settings UI. |
| `rust/crates/vnotch-core` | Platform-independent logic: settings, parsers, policies, AI usage, and clipboard. |
| `rust/crates/vnotch-ffi` | Win32 and system integration (audio, power, Bluetooth, SIMD paths). |
| `rust/crates/vnotch-uninstall` | Uninstaller, run in-process by `vnotch.exe --uninstall`. |
| `rust/crates/vnotch-bench` | Criterion benchmarks. |
| `Locales/`, `Services/icons/` | Translation files (17 locales), app icon, and logo. |
| `Tests/golden/` | Golden fixtures shared by the differential tests. |
| `docs/` | Feature docs, privacy policy, terms of use, third-party notices, and performance notes. |

</details>

<details>
<summary><b>How releases are made</b></summary>

<br>

`.github/workflows/release.yml` builds and publishes releases automatically:

- On every push to `main` or `master` (or via manual `workflow_dispatch`), it reads `version` from `rust/Cargo.toml` (`[workspace.package]`).
- If release `v<version>` does not exist yet, it checks the crate licence list, builds `vnotch.exe` in release mode with that version stamped in, and publishes `v<version>` with the portable zip, `SHA256SUMS.txt`, and `V-Notch-Setup.exe`. Because `UPDATE_SIGNING_KEY` is required, it also attaches the signed update manifest and checksums checked by the auto-updater.
- To ship a new release, bump `version` in `rust/Cargo.toml` (and `rust/Cargo.lock`) and push.
- Release notes are generated from Conventional Commits by `.github/scripts/generate_changelog.py`; optional highlights or overrides can be placed in `.github/release-notes/v<version>.md`.

Pull requests and pushes to other branches run `.github/workflows/ci.yml`, which performs a locked release build on `windows-latest`.

</details>

## Documentation

| Document | Topic |
|---|---|
| [AI account usage](docs/AI_ACCOUNT_USAGE.md) | Codex and Claude Code limits, bridge setup, and privacy. |
| [Wireless protocol sources](docs/wireless-protocol-sources.md) | Sources for the 2.4 GHz and HID battery protocols. |
| [Screen capture validation](docs/SCREEN_CAPTURE_VALIDATION.md) | How screen capture exclusion and dismissal behaviour are validated. |
| [Performance notes](docs/performance-audit-status.md) | Hot paths, pipeline benchmarks, and optimizations. |
| [Privacy policy](docs/PRIVACY_POLICY.md) · [Terms of service](docs/TERMS_OF_SERVICE.md) · [Third-party notices](docs/THIRD_PARTY_NOTICES.md) | What the app reads and sends, terms of use, and third-party licences. |

## Credits

V-Notch Next builds on [V-Notch](https://github.com/w0otdev/V-Notch) by w0otdev and viper1aa.

## Licence

Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE). Code derived from [V-Notch](https://github.com/w0otdev/V-Notch)
by w0otdev and contributors retains their copyright. Third-party crates, icons, and brand marks are listed in
[docs/THIRD_PARTY_NOTICES.md](docs/THIRD_PARTY_NOTICES.md). The UI uses [Slint](https://slint.dev) under the Slint
Royalty-free Desktop, Mobile, and Web Applications License 2.0 (attribution badge under [Download](#download));
`rust/vendor/i-slint-renderer-software` is a modified copy of its software renderer under the same licence.
