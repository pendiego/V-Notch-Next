# Privacy Policy - V-Notch Next

**Effective date:** December 31, 2026

**Scope:** the current source tree of V-Notch Next (version 0.2.3 plus later changes in the repository). Feature availability depends on the build you installed.

**Maintainer:** pendiego  
**Contact:** [github.com/pendiego/V-Notch-Next/issues](https://github.com/pendiego/V-Notch-Next/issues) (public; do not post secrets or personal data there)

**Languages:** English (canonical) · [Tiếng Việt](PRIVACY_POLICY_VI.md) · [Português (Brasil)](PRIVACY_POLICY_PT.md)

---

## 1. Introduction

V-Notch Next is a free, open-source (Apache-2.0) desktop application for Windows. It recreates a notch / Dynamic Island style overlay that shows now-playing media, battery and Bluetooth status, a clipboard history, a calendar, notes and reminders, a timer, an audio mixer, system monitors, screen capture tools, a Spotlight-style launcher, and other ambient information. It is a Rust and Slint application derived from [V-Notch](https://github.com/w0otdev/V-Notch) by w0otdev and contributors, also under Apache-2.0. The upstream authors are credited as the origin of the project; they do not maintain or operate V-Notch Next.

This policy explains what data the application reads, where it goes, what it stores, and how you control it. It describes the behavior of the publicly available source code at [github.com/pendiego/V-Notch-Next](https://github.com/pendiego/V-Notch-Next).

**Core principle:** V-Notch Next is local-first. It contains no analytics, no telemetry, no advertising, no tracking identifiers, no crash or log upload, and no remote configuration. It needs no account and the maintainer operates no backend server. The application makes network requests only for the specific features listed in section 2, and most of them are off by default or start only when you ask.

This document describes the practices of the application itself. It does not promise that third-party services, operating-system components, or modified builds do not collect data. Third parties that receive a request (for example GitHub or a lyrics provider) always see your public IP address and normal connection metadata, and apply their own policies.

Terms used here:

- **Local**: processed on your computer and not sent anywhere by that feature.
- **Transient**: held in memory only while needed, never written to disk.
- **Default**: the value of the setting for a new installation. A settings file that already exists keeps the value stored in it.

---

## 2. Network destinations at a glance

V-Notch Next uses its own HTTP client (Windows SChannel TLS, honoring the system proxy). Every destination it contacts is in this table. "Local-only mode" is described in section 9.

| Destination | Feature | Data sent (besides your IP address) | Default | Control |
|---|---|---|---|---|
| `github.com`, `api.github.com` (+ `objects.githubusercontent.com`, `release-assets.githubusercontent.com` for downloads) | Update check, "What's New" changelog, installer download | Plain `GET` requests with a fixed user-agent. No token, no installation ID, no version in headers. | **On** (check at app start) | Settings → System → Updates (auto check); local-only mode. Installer is downloaded only after you press download/install. |
| `ipwho.is` | Weather: approximate location from your IP | Nothing (the server infers your location from your IP) | Weather **off** | `enable_weather`, `allow_online_weather`, manual city (skips this call), local-only mode |
| `geocoding-api.open-meteo.com` | Weather: look up a manual city | The city name you typed | Weather **off** | same |
| `api.open-meteo.com` | Weather forecast | Latitude and longitude rounded to 4 decimals (about 11 m) | Weather **off** | same |
| `raw.githubusercontent.com` (AMLL TTML DB) | Synced lyrics | A Spotify track ID in the URL path | Online lyrics **on**; Spotify lyrics **off** for new installations | Online lyrics, Spotify lyrics, local-only mode |
| `music.163.com` (NetEase) | Synced lyrics | Track title and artist (search), then the song ID | Online lyrics **on** | Online lyrics, local-only mode |
| `lyrics.kugou.com` (Kugou) | Synced lyrics | Title, artist, duration | Online lyrics **on** | same |
| `c.y.qq.com` (QQ Music) | Synced lyrics | Title, artist | Online lyrics **on** | same |
| `lrclib.net` | Synced lyrics | Title, artist, album, duration | Online lyrics **on** | same |
| `api.lrcmux.dev` | Synced lyrics | Title, artist, duration | Online lyrics **on** | same |
| `open.spotify.com`, `open.spotifycdn.com`, `api-partner.spotify.com` | Anonymous Spotify track-ID lookup used by the AMLL lyrics provider (section 5) | One-time-password code and timestamps to obtain an anonymous token; then title and artist as a search query | Spotify lyrics **off** for new installations | Spotify lyrics, Online lyrics, local-only mode |
| `www.youtube.com` (`/youtubei/v1/player`, `/api/timedtext`) | YouTube subtitles overlay | The YouTube video ID and client context; later the caption track URL YouTube returns | **On**, only while the Media page is open and a YouTube video is detected. With **Lyrics on the folded pill** on (default off), also while the Media page is closed | Subtitles, YouTube subtitles, Browser URL inspection, local-only mode |
| `open.spotify.com`, `api-partner.spotify.com`, `apic-desktop.musixmatch.com`, `spclient.wg.spotify.com`, `canvaz.scdn.co` | Spotify Canvas: the short looping video shown behind the lyrics (section 5) | Anonymous token request as for Spotify lyrics; title, artist and duration to find the Spotify track (Musixmatch is asked when the Spotify search finds nothing); the Spotify track URI to ask for its Canvas; then a plain download of the video file | **Off**; turning it on shows a notice you must accept. Only while the Media page is open, Spotify plays and Spotify lyrics are on | Spotify Canvas (Settings → Media), Spotify lyrics, Online lyrics, local-only mode |
| `i.ytimg.com`, `www.youtube.com/results`, the active browser tab's site `/favicon.ico`, the page that is playing and the cover image it names | Cover art for browser/YouTube tracks: the YouTube thumbnail takes priority when the video ID is known; otherwise a site favicon replaces the browser icon (or missing cover); on other sites, the cover the page publishes (on Twitch and Kick, the channel picture) | The video ID; if unknown, the track title (and artist) as a YouTube search query; the site host; the page address without query string or fragment, and no cookies | **On** | `enable_online_artwork_lookup` (no Settings row; edit `settings.json`), local-only mode |
| Hosts you enter (`https://`, `webcal://`, `http://`) | Calendar tab: iCal feeds and, while **Next event on the folded pill** is on (default on), with the notch closed | `GET` with `If-None-Match` / `If-Modified-Since`; the feed URL itself | No feeds configured | Calendar sources. **Not blocked by local-only mode.** |
| `api.github.com`, through the GitHub CLI (`gh`) you installed and signed in to | **GitHub checks** on the folded pill (section 3.18) | A GraphQL query for your open pull requests and your most recently pushed repositories, sent by `gh` with its own login; V-Notch Next does not read your token | **Off** | Settings → GitHub checks; local-only mode |
| `storage.openvinotoolkit.org` (Intel NPU PCs), `api.nuget.org` (`Whisper.net.Runtime.Vulkan`, Vulkan GPU PCs) or `github.com` (whisper.cpp, other PCs), plus `huggingface.co` | Voice typing: one-time speech engine and Whisper model download (section 3.7) | `GET` requests; no audio or text from you | Nothing downloaded | You press Install; local-only mode |
| LAN: multicast `224.0.0.167:53317`, every address of your local /24 on port 53317, phone IP and port | LocalSend (send to and receive from phones and PCs; this PC also accepts inbound TCP connections on port 53317) | See section 7 | On | `clipboard_localsend`; receiving: `localsend_receive`. **Not blocked by local-only mode.** |
| `127.0.0.1` only | Coding-agent hooks server; OBS WebSocket client | See sections 6 and 8 | Off | `agents_status` / `agents_ask`; `pill_status_obs` or the OBS tab. **Not blocked by local-only mode.** |
| Your default browser | Links you click (Hugging Face model pages, provider usage pages, project page, Spotlight web search) | The browser, not V-Notch Next, contacts the site. For Spotlight web search the typed query is placed in the search URL (default `https://www.google.com/search?q=%s`). | Click only | Local-only mode blocks V-Notch Next from opening URLs |
| `opencode.ai` (OpenCode Go without OMP), `api.github.com` (GitHub Copilot through the GitHub CLI); programs you launch or enable: Codex, Claude Code, Antigravity CLI, GitHub CLI (`gh`), OMP | AI usage monitoring (section 6) | When OMP is missing or has no OpenCode Go entry and the OpenCode Go switch is on, V-Notch Next itself calls `GET https://opencode.ai/zen/go/v1/usage` with the key saved by the OpenCode CLI (`auth.json`), `OPENCODE_API_KEY`, or, on opencode v2, the key returned by `opencode auth export`, in an `Authorization` header, an app session ID header and a user agent; the key goes only to opencode.ai and is not stored, logged or exported. Otherwise V-Notch Next sends nothing itself; those programs contact their own providers | Off | `enable_ai_usage_monitoring` and per-provider switches; local-only mode |

No other outbound connection exists. There is no telemetry endpoint, no analytics SDK, no installation or device ID, no automatic upload of logs or crash reports, no connectivity or time probes.

---

## 3. Data the application reads on your device

Most of this stays in memory and is never written to disk or sent anywhere. "Stored" below points to section 4.

### 3.1 Media being played
Title, artist, album, duration, position, source app and artwork of the current media session are read from Windows (System Media Transport Controls). Kept in memory. Used for lyrics and artwork lookups only as described in section 2.

### 3.2 Browser windows and URLs
When **Browser URL inspection** is on (default on), V-Notch Next uses Windows UI Automation to read browser window titles and tab/address-bar URLs, to recognize YouTube and Spotify playback, the YouTube video ID and the active site origin for favicon lookup and the address of the page that is playing, for its cover. Kept in memory only. Turn it off in Settings → Privacy. Turning it off also stops YouTube-ID-based subtitles and artwork lookups.

### 3.3 Windows and processes
The foreground/pointer window process and class are read to detect fullscreen apps, auto-hide, and invisible mode. A list of visible windows and process IDs is used to match media apps. The state of the `PrintScreen` and `Win+Shift+S` keys is polled so the notch hides itself in screenshots. V-Notch Next does not install keyboard or mouse hooks and does not log what you type; global hotkeys use the Windows `RegisterHotKey` mechanism, which only reports the hotkey itself.

### 3.4 Clipboard
Text, images, files and HTML copied to the Windows clipboard are captured into the clipboard history (Settings → Clipboard tray: Off, Text only, Images and files, or all; default all on). The name and path of the source program are saved with each entry. Apps listed in `clipboard_excluded_apps` (default: 1Password, Bitwarden, KeePass, KeePassXC, Dashlane, LastPass, Enpass, NordPass) are skipped. Text that looks sensitive (password-manager source, JWT, card numbers, secret file names) is flagged and masked in the preview; automatic deletion of sensitive entries is off by default (60 seconds when on). Storage and limits are in section 4. There is no master switch to stop capture; turn off the kinds you do not want.

### 3.5 Screen capture
Only when you press a capture hotkey. Screenshots, OCR (Windows built-in OCR, local), QR scanning (local), and the colour picker work from a frozen copy of the monitor under the pointer. Screenshots are saved to `Pictures\V-Notch` (or your chosen folder) and/or copied to the clipboard (both default on). Nothing is uploaded. Clicking a QR or web link in a capture card opens it in your default browser. The Liquid Glass skin does not capture the screen behind the notch.

### 3.6 Audio
The audio mixer reads the device list, master volume, per-app sessions (names, icons, peak meters) while the Audio page is open. The music visualizer analyzes system output (loopback) in memory only. Nothing is stored or sent.

**Voice typing** (default off) records the default microphone only between two presses of its shortcut, while you hold its push-to-talk shortcut, or until you press stop or cancel on the notch. The audio is transcribed on this PC by a Whisper engine running in a separate V-Notch Next process, which receives it through a pipe; the text is typed into the focused window. Voice typing does not upload audio or text and does not save either to disk. If the focused window refuses the typed text, the transcript is put on the Windows clipboard instead so it is not lost; from there it is handled like anything else you copy, so V-Notch Next clipboard history (section 3.4) and Windows clipboard history or cloud sync, when you have them on, can keep it. The engine and model you install stay in `%LOCALAPPDATA%\V-Notch\speech\`. The "Send the text to" setting can also put a transcript on the Windows clipboard by choice; from there it is handled like any other copy. A model file that you choose yourself stays in its own folder and is only read.

### 3.7 Bluetooth, batteries, power
Paired Bluetooth devices, their battery levels and radio state; the system battery; and batteries of 2.4 GHz receivers and cabled HID devices (currently AULA and Logitech receivers and generic HID battery reports). For HID devices V-Notch Next sends one battery-level query report to the device and reads the answer; it never writes device settings. Polled only while the Battery page is shown. Device names and levels are cached (section 4).

### 3.8 System monitors, Wi-Fi, VPN, brightness, theme, power
CPU, RAM, GPU and network throughput counters; the connected Wi-Fi network name and visible networks (SSID, signal strength) obtained through the Windows WLAN API (and `netsh wlan` for saved-profile joins); whether a VPN is connected; external monitor brightness (DDC/CI). The Controls tab can change brightness, the system and app light/dark theme (written to `HKCU`), Wi-Fi and Bluetooth radios, turn keep-awake on or off (`SetThreadExecutionState`), change the topmost state of the focused window, and run lock, sleep, restart, shutdown with confirmation. Joining a new Wi-Fi network uses a temporary WLAN profile: the password is passed to Windows for that connection only, no profile is saved and the app does not store or log the password. The folded pill shows a call timer and microphone mute control while a call app uses the microphone; the button only changes the default input mute state. The Calendar tab can open Teams, Zoom or Meet links from events in the default browser. All data stays in memory except where stated above.

### 3.9 Privacy indicators
When **Privacy indicators** is on (default on), V-Notch Next checks which apps have a microphone open (Windows audio sessions) and which apps stream from a camera (Media Foundation sensor activity), and reads the Windows `CapabilityAccessManager` registry entries and some service and registry markers of known recording tools, to show when a microphone, camera, screen capture or location is in use. Only app names are read, never audio or video. Memory only.

### 3.10 Notifications from other apps
When **System notifications** is on (default on), V-Notch Next uses the Windows notification listener (Windows asks for your consent) to show the app name, title, body and logo of toast notifications as a banner. For a browser notification, the sender's attribution line (for example `web.whatsapp.com`) is read; when `enable_online_artwork_lookup` is on and local-only mode is off, V-Notch Next fetches that site's `/favicon.ico` (2-second timeout, 1 MiB cap) and uses it in place of the browser's logo. Memory only.

To notice new notifications without reading the list every second, the app reads only the size and last write time of the notification database's write-ahead log (`wpndatabase.db-wal`), never its contents. Both values are kept in memory only and are not sent anywhere. It applies to the source tree after version 0.5.0.

### 3.11 Steam, downloads, OBS (optional pill chips, default off)
Steam download progress is read from the Steam install location and library manifests (read-only), and from the bytes-written counter Windows keeps for the running `steam.exe` process (a count only; no file contents or memory of Steam are read). Browser download progress is derived from the growth of partial files in your `Downloads` folder (never written). With the **OBS** pill chip or the **OBS** tab on, V-Notch Next connects only to OBS's WebSocket server on `127.0.0.1` (section 8). A port and password you type in Settings take priority; each one left empty is read from OBS's own `obs-studio\plugin_config\obs-websocket\config.json`. It uses them only for that connection and does not copy or log them. The **OBS** tab reads the scene names and sends OBS the commands you click (recording, streaming, scene). **Connect to OBS** changes that config file only when you click it and with OBS closed: it turns the WebSocket server on, requires a password and creates one when none is set; to undo it, turn the server off in OBS under Tools → WebSocket Server Settings.

### 3.12 Files dropped on the pill
Files you drop on the folded notch ("shelf") are kept as a list of paths in memory only.

### 3.14 Spotlight launcher
Installed apps (Start Menu and shell apps folder), files via Windows Search (and Everything, if installed), local folders you add, and a calculator. Launching an item or revealing a file is done by Windows. A usage list (see section 4) is written on every launch. "Search in browser" hands the typed text to your default browser.

### 3.15 Coding agents
When the Agents page is shown or **agents status** is on, V-Notch Next counts processes named `codex`, `claude`, `agy` and `omp` every 2 seconds, and reads the first 4 KiB and last 16 KiB of the newest session file (`*.jsonl`) under `~/.claude/projects`, `~/.codex/sessions` and `~/.omp/agent/sessions` to derive a project name. Memory only. See also section 6.

### 3.17 System identity
The computer name is used as your device name in LocalSend (section 7). Environment variables such as `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `PATH`, `CLAUDE_CONFIG_DIR` are read to locate files and programs. Your Windows user's SID is used to name the single-instance lock. Notes and reminders you type are kept locally (section 4).

### 3.18 Folded-pill notices, teleprompter and reminders
Each item here works on this PC and, unless said otherwise, keeps nothing on disk and sends nothing.

- **Next calendar event** (default on, only with a calendar source configured): the calendar feeds are refreshed with the notch closed, and the pill shows the title (or "Busy" with titles hidden), the time left and the call link. The link opens only when you press Join.
- **GitHub checks** (default off): while on, V-Notch Next runs `gh api graphql` about once a minute (every 20 seconds while a check runs, less often after an error) and reads the number, title and check status of your open pull requests and the default-branch check status of your most recently pushed repositories. Held in memory; nothing from GitHub is written to disk.
- **Teleprompter**: the script is the clipboard text you paste with the button, stored in plain text on this PC (section 4). **Voice** following (default off) uses the default microphone while the teleprompter is playing with it on; the audio is transcribed on this PC by the voice-typing engine (section 3.6), and neither the audio nor the recognized text is saved, typed, copied, logged or sent.
- **Screen-capture exclusion**: while the teleprompter is shown, the notch window asks Windows to leave it out of screen captures and screen sharing. This is best effort, not a guarantee: a camera or some capture tools can still record it.
- **Follow the focused monitor** (default off): twice a second the app reads which window is focused, its window class and the display it is on, to move the notch there.
- **Caps Lock and keyboard layout** (default off): four times a second the app reads whether Caps Lock is on and the layout of the focused window. It does not read what you type.
- **Break and water reminders** (default off): the app reads how long ago the last keyboard or mouse input happened, to count minutes of use. The count is in memory and starts over when the app restarts.

---

## 4. Data stored on your device

Settings are in `%APPDATA%\V-Notch`; everything else is in `%LOCALAPPDATA%\V-Notch`, unless noted.

| Item | Content | Protection / retention |
|---|---|---|
| `settings.json` and backups | All preferences, hotkeys, manual city, folders, calendar sources, provider order. Up to 10 rolling backups `settings.bak-*.json` (verbatim copies). | Five values are sealed with Windows DPAPI (`enc:` prefix, readable only by your Windows user): the calendar feed URLs, OBS WebSocket password, the LocalSend PIN (`localsend_pin`), and the legacy YouTube API key and Spotify cookie fields (not used by the application). Exported `.vns` profiles contain no secrets. |
| Clipboard history (`clipboard\`) | Entries, attachments, images, labels, source program name and path | Encrypted with AES-256-GCM; keys are protected with DPAPI. Defaults: up to 500 entries, 2 GiB, 30 days (adjustable: 10–10000 entries, 64–16384 MB, 1–3650 days); pruned hourly. An optional personal vault uses a 6-digit passcode (PBKDF2-HMAC-SHA256, 600,000 iterations), with rate limiting. Delete entries or the folder at any time. |
| Calendar cache (`calendar\`) | A **plain-text, unencrypted copy** of every iCal feed (event titles, locations, attendees) and its ETag/Last-Modified. File names are a hash of the feed URL; the URL itself is not written. | Kept until you clear caches or delete the folder. |
| Notes and reminders | `notes.json`, `reminders.json` | **Plain JSON, not encrypted.** |
| Teleprompter script (`prompter.json`) | The text you pasted into the Teleprompter tab (up to 20,000 characters) | **Plain JSON, not encrypted.** Kept until you paste another script or delete the file. |
| Runtime log `vnotch-rs.log` (+ `.old`) | Timestamped events and errors: for example host names of calendar feeds (not full URLs), track title and artist of lyrics lookups, file names of failed LocalSend opens | Always on at Info level (no off switch). Rotates when a new session starts and at 5 MiB. Every line passes a scrubber that masks common key, token, bearer, JWT and password patterns. Never uploaded. "Clear log" in Settings deletes it. |
| Weather cache | City, forecast, and the IP-derived location (latitude, longitude, city) with timestamps | Forecast hidden after 6 h; IP location re-resolved after 2 h. |
| Update cache | Release feed cache | – |
| Wireless cache | Device name, battery level, charging state | – |
| Spotlight usage | Launch counts, launched items and the **last query text** (up to 100 entries), pinned apps, aliases | Plain JSON. |
| Capture colours | Last 12 picked colours | – |
| Files received through LocalSend | In the folder of `localsend_save_dir`, or the Windows Downloads folder when it is empty | Managed by you. |
| Screenshots | In your Pictures folder (or a folder you chose) | Managed by you. |
| LocalSend certificate | `localsend-client.pfx`: self-signed, identifies this PC to phones and encrypts the transfers it receives; password is the fixed text `vnotch` (not a secret) | Created once on first LocalSend use by running PowerShell `New-SelfSignedCertificate`; the temporary Windows store entry is removed afterwards. |
| Spotify Canvas cache (`%APPDATA%\V-Notch\canvas_cache`) | Downloaded Canvas videos (`.mp4`), named by a hash of their URL | At most 8 files and 64 MiB; files older than 12 h are deleted. "Clear cache" in Settings deletes them. |
| Claude bridge files | `ai-usage\claude.json`: only observed usage percentages and reset times. `claude-statusline-chain.json`: your previous Claude status-line command. | See section 6. |
| Agents endpoint | `agents-endpoint.json`: loopback port, per-run token, process ID | Rewritten at each start. |
| Temporary files | `%TEMP%\V-Notch\updates\` (downloaded installer), `%TEMP%\vnotch-claude-usage` (empty working folder) | – |
| Windows registry | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\V-Notch` (autostart, **default on**), `HKCU\...\Uninstall\V-Notch`, `HKCU\Software\V-Notch`; `HKCU\...\DirectX\UserGpuPreferences` only if you set a GPU preference; light/dark theme values only if you use that control | Removed by the uninstaller (theme values you changed are not reverted). |
| Install files | `%LOCALAPPDATA%\Programs\V-Notch` (default), shortcuts, `installed-files.json` | Removed by the uninstaller. |

"Clear cache" in Settings deletes the weather and update caches and other cache folders. Application logs, clipboard history, notes, reminders and calendar caches are separate; delete them as described in section 12.

---

## 5. Lyrics, subtitles and artwork providers

All of this is skipped in local-only mode, and lyrics are skipped when **Online lyrics** is off.

- **Lyrics.** For the current track, providers are tried in the order set in `lyrics_provider_priority` (default: AMLL TTML DB, NetEase, Kugou, QQ Music, LRCLIB, lrc mux) until one answers. Each provider receives only the data in section 2.
- **Spotify lyrics (off by default for new installations).** The AMLL provider is indexed by Spotify track ID. When **Spotify lyrics** is enabled and Spotify desktop is playing, V-Notch Next finds that ID by acting like the public Spotify Web Player without logging in: it downloads the web player page and script from `open.spotify.com` / `open.spotifycdn.com`, and requests an **anonymous** access token from `open.spotify.com` using a one-time-password (TOTP) secret that is embedded in the application, while presenting a desktop Chrome user-agent. It then searches the Spotify catalogue at `api-partner.spotify.com` for your track title and artist, with browser-style `Origin` and `Referer` headers. No Spotify account, cookie or password is used or sent, and the token is not stored. This approach is unofficial and is not endorsed by Spotify; it may stop working or violate Spotify's terms for your use. Keep the setting off if you do not want it.
- **YouTube subtitles.** Request caption tracks from YouTube through its internal player interface, using an Android client identity. Needs a detected YouTube video ID.
- **Spotify Canvas (experimental, off by default).** When you turn it on and accept its notice, V-Notch Next uses the same anonymous Spotify Web Player token to find the playing track (by title, artist and duration, falling back to Musixmatch's desktop API), asks Spotify's Canvas service for that track's Canvas, and downloads the video (at most 16 MiB) from `canvaz.scdn.co`. No Spotify account, cookie or password is used. Turning it off clears the acceptance; you are asked again next time.
- **Artwork.** When a browser or YouTube track has a known YouTube video ID, V-Notch Next fetches that video's YouTube thumbnail first, even when Windows supplies a cover (which can be the browser's own icon). If the ID is unknown, it only fetches the thumbnail when Windows provides no cover, or searches YouTube by track title and artist and reads the first result, with an up to 8-second timeout (2 seconds for the known-ID thumbnail) and a 4 MiB cap. When Windows supplies only the browser's own icon, it fetches the active site's `/favicon.ico` (2-second timeout, 1 MiB cap) from the browser address bar when browser URL inspection is on. On a Twitch or Kick channel, and on any other public HTTPS page when Windows supplies no cover or only the browser's icon, it downloads the page that is playing (first 256 KiB, 5-second timeout, no cookies, no query string) and the cover image named in it (4 MiB cap). Downloaded images are used in memory.

---

## 6. Programs launched and files written in other apps

V-Notch Next starts these programs only when you enable the matching feature. It does not send data to their providers itself, except for the OpenCode Go usage fallback described below.

- **AI usage monitoring (default off).** When **AI usage monitoring** is on and online AI is not blocked, V-Notch Next runs: `codex app-server` (Codex), `claude -p /usage` with session persistence, tools and hooks disabled (Claude Code), `omp usage --json` (OMP, also for OpenCode Go when its switch is on), `opencode auth export` (OpenCode v2, when needed), and, if enabled, `agy -p /usage` (Antigravity CLI) and `gh api /copilot_internal/user` (GitHub Copilot). Their output (plan name, usage percentage, reset times and, if you allow it, the account label) is shown in the notch. Those programs contact OpenAI, Anthropic, Google, OpenCode (Anomaly/opencode.ai), GitHub or other providers under your own accounts and their own terms. If OMP is missing or has no OpenCode Go entry and the OpenCode Go switch is on while online AI is allowed, V-Notch Next itself calls `GET https://opencode.ai/zen/go/v1/usage`, sending the API key saved by the OpenCode CLI (`%USERPROFILE%\.local\share\opencode\auth.json`, entry `opencode-go` or `opencode`), `OPENCODE_API_KEY`, or, on opencode v2, the key returned by `opencode auth export`, in an `Authorization` header, an app session ID header and its user agent. The key is sent only to opencode.ai and is never stored, logged or exported by V-Notch Next. A path you set for the Codex executable is run as a program; imported profiles cannot set it.
- **Claude status-line bridge (only when you press Install).** Writes a `statusLine` entry to your Claude Code `settings.json` so that Claude Code runs `vnotch.exe --claude-statusline`. The bridge reads the status JSON Claude Code provides and stores only usage percentages and reset times. If you already had a status-line command, it is chained and still run (5 s limit). A backup of the file is made. Remove restores your entry. The uninstaller removes the bridge.
- **Coding-agent hooks (only when you press Install hooks).** Adds hook entries to Claude Code `settings.json` and Codex `hooks.json` that run `vnotch.exe --agent-hook`. Each hook forwards to a loopback server on `127.0.0.1` the agent name, event, session ID, **working directory**, tool name, a one-line **tool detail**, and any question the agent asks. The server runs only when **agents status** or **agents ask** is on, accepts requests with a random per-run token, and the data stays on your PC. Backups are made before editing and Remove deletes only the entries V-Notch Next added.
- **Other programs run on your request or for features:** `netsh` (Wi-Fi saved-profile joins and disconnects) and the Windows WLAN API, PowerShell (certificate creation), `shutdown` and the Windows shell (power actions and launching Spotlight results), and the downloaded installer on update.

---

## 7. LocalSend (on by default)

While **LocalSend** is on (`clipboard_localsend`), V-Notch Next implements the LocalSend v2 protocol to send clipboard items and files to phones and PCs on your network and to receive files and text from them. Discovery and the server run in the background; a send starts only when you pick a device, and a received transfer needs your answer unless you turn on automatic acceptance.

- **Discovery:** announces itself by UDP multicast to `224.0.0.167:53317`, scans every other address in each of your local /24 networks on port 53317, and answers requests on a TCP server bound to all network interfaces on port 53317. Announcements contain your computer name (as alias), `Windows` / `desktop`, your certificate fingerprint, port and protocol. Incoming "prepare upload" requests are handled as described under **Receiving**.
- **Sending:** when you choose a phone, the selected items are sent to it, including **file names, sizes, types and the contents of files or text**, over HTTPS (or HTTP if the phone offers only that), authenticated with the certificate in section 4. If the receiving device asks for a PIN, you type it in the notch and it is sent to that device only; V-Notch Next does not store it.
- **Receiving:** while `localsend_receive` is on (the default), other devices on your network can offer files and text to this PC on TCP port 53317. Each offer appears in the notch with the sender's name and the file names and sizes, and nothing is saved until you accept; an offer you do not answer is declined after 120 seconds. Only with `localsend_auto_accept` (default off) are files saved without asking, and text messages are always asked about. Accepted files are written to the folder in `localsend_save_dir` (the Windows Downloads folder when empty) with the sender's file names; if a name exists, a number is added, and V-Notch Next never deletes these files. An accepted text message stays in the memory of the app and is not written to disk. Only one transfer runs at a time. If you set `localsend_pin`, a sender must type that PIN first. File and text transfers use HTTPS with the certificate in section 4; only the announcements and the pairing page opened from the QR code use plain HTTP, which anyone on the network can read. If the app cannot use its certificate, receiving stays off; sending still works. Saved files are marked as downloaded from another computer (the Windows Mark of the Web), so Windows and the programs that open them treat them like downloads, and the Open button in the notch opens only common picture, video, audio, PDF and plain-text files; for any other file it only shows the file in its folder. After you decline an offer, the app ignores offers from that device for 60 seconds, and a device that makes more than 5 offers in 60 seconds is also ignored for 60 seconds. Nothing leaves your local network and nothing is sent to the maintainer. Files you accept come from someone else: scan and treat them like any other download, and turn receiving off on networks you do not trust.
- **Certificates are not pinned.** Phones use self-signed certificates and V-Notch Next accepts them without verifying who signed them, as the protocol allows. Anyone on your network who answers as a LocalSend device could receive what you send, and anyone who can reach port 53317 can offer you files. Use LocalSend only on networks you trust.
- Local-only mode does not stop LocalSend. Turn off `clipboard_localsend` to stop it.

---

## 8. Local connections

- **Agents server:** `127.0.0.1` random port, only when enabled (section 6).
- **OBS:** when the **OBS** pill chip or the **OBS** tab is on, V-Notch Next connects only to OBS's WebSocket server on `127.0.0.1` (the port you typed, else the one in OBS's config file, else 4455). A port and password you type in Settings take priority; each one left empty is read from OBS's own `obs-studio\plugin_config\obs-websocket\config.json`. It uses them only for that connection and does not copy or log them. The **OBS** tab reads the scene names and sends OBS the commands you click (recording, streaming, scene). **Connect to OBS** changes that config file only when you click it and with OBS closed: it turns the WebSocket server on, requires a password and creates one when none is set; to undo it, turn the server off in OBS under Tools → WebSocket Server Settings.

These connections do not leave your PC.

---

## 9. Local-only mode

**Local-only mode** (default off) blocks: weather, update check and changelog, installer download, AI usage polling, artwork lookup, lyrics, subtitles and Spotify Canvas, and opening URLs from the application. If `settings.json` cannot be read, V-Notch Next starts with local-only mode on.

It does **not** block: calendar iCal feeds you configured, LocalSend (network discovery, sending and receiving), the OBS and coding-agent loopback connections, and programs you already installed that run on their own (for example hooks inside Claude Code or Codex). Turn those features off individually if you need a fully offline setup.

---

## 10. Optional downloads and third-party terms

- **Optional runtime libraries.** Smart cover cropping uses ONNX Runtime and an object-detection model. V-Notch Next does not download or ship these files. If you place them next to the application, V-Notch Next loads them; their licences are those of their publishers.
- **Updates.** Installers are downloaded from GitHub Releases and are accepted only if their size and SHA-256 match a manifest signed with the project's key embedded in the application. After you confirm, the application quits and runs the installer.

---

## 11. Children, security, sharing

- **Children.** V-Notch Next is not directed to children and does not knowingly collect data from anyone. It collects no personal data on any server of the maintainer.
- **Security.** Secrets in settings and clipboard history are encrypted with Windows DPAPI and AES-GCM. These protect against other Windows users and copies of the files, not against malware running as you. Calendar caches, notes, reminders, Spotlight usage and logs are not encrypted. Network traffic uses TLS where the destination supports it, except plain `http://` calendar feeds or phones that you or the protocol use. No method is perfectly secure.
- **No sale or sharing.** The maintainer receives none of your data, so cannot sell or share it. Requests described in section 2 go directly from your PC to the destination.
- **Source verification.** The source code is public; you can audit it and build it yourself.

---

## 12. Your controls, deletion and uninstalling

- **Settings → Privacy:** local-only mode, online lyrics, online AI, subtitles, weather, privacy indicators, browser URL inspection, clear log. **Settings → System → Updates:** automatic update check. Other switches are in each feature's settings page (clipboard kinds and exclusions, LocalSend, calendar sources, agents, OBS and so on).
- **Delete data:** use "Clear log" and "Clear cache" in Settings; delete clipboard entries in the clipboard page; delete files in `%APPDATA%\V-Notch` and `%LOCALAPPDATA%\V-Notch` for everything else (settings, notes, reminders, calendar cache, Spotlight usage, certificate).
- **Uninstall:** the uninstaller removes the installed files, shortcuts, the autostart and uninstall registry entries, the whole `%APPDATA%\V-Notch` folder and the `%LOCALAPPDATA%\V-Notch` folder except the `speech\` subfolder when the keep checkbox stays on (settings, backups, clipboard history, notes, reminders, caches, logs, certificate, downloaded voice typing models when not kept), temporary installer files, and the Claude status-line bridge entry. It keeps the `speech\` folder that holds downloaded voice typing models unless you clear the "Keep downloaded voice typing models" checkbox; the silent uninstall also keeps them. It does not delete screenshots (they are in your Pictures folder) or the hook entries added to Codex `hooks.json` and Claude Code `settings.json`: use "Remove" in Settings before uninstalling.
- **Autostart is on by default** after installation; turn it off in Settings.

---

## 13. Changes to this policy

The effective date above changes when this policy changes. The current version is always in the repository, and previous versions are in its history. Material changes will be described in the release notes. Continuing to use V-Notch Next after a change means you accept the updated policy.

---

## 14. Contact

Open an issue at [github.com/pendiego/V-Notch-Next/issues](https://github.com/pendiego/V-Notch-Next/issues). Issues are public: do not include personal data or secrets. See also the [Terms of Service](TERMS_OF_SERVICE.md).
