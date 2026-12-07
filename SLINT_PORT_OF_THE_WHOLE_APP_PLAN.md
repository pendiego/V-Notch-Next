# Port the whole app to Slint

Branch `port-slint`. Done: settings, What's New, setup wizard (shared runtime in `src/slint_ui/`). Ground rules are the ones in `SLINT_PORT_OF_WHAT_S_NEW_AND_PLAN.md` (rustfmt per file, deny-level clippy, `reason =` on every allow, `// SAFETY:`, doc comments, integrator builds and commits).

## Spike verdict (`vnotch.exe --slint-notch-spike`, release, 180 Hz monitor)

| Question | Result |
|---|---|
| Transparent borderless topmost window with per-pixel alpha | Works. Screenshot shows the rounded pill with the desktop visible around it. |
| `WS_EX_NOACTIVATE` / `TOOLWINDOW` on Slint's HWND | Works after a raw `SetWindowLongPtrW`. Slint loses them on hide/show (`exstyle after show=0x40118`), so they must be reapplied on every show. |
| Frame pacing | 168 fps measured against a 180 Hz monitor, p99 6.4 ms. |
| CPU | Fixed 420x180: 16% of one core. Resizing between pill and panel: 27 to 37% of one core. The shell must cap its own animation rate and stop requesting frames when idle. |
| Stall | One 511 ms render stall around the surface cycle (hide/show). N0 must find out whether it is the first frame after show. |
| Not verified | Click-through region (`SetWindowRgn`) against input, keyboard focus switch, multi-monitor DPI change. They are N0 acceptance items. |

Verdict: green. The notch becomes one Slint window. The hybrid fallback (native DirectComposition shell hosting offscreen Slint pages) is not needed unless N0 fails an acceptance item.

## Correction to the first survey

Notes, clipboard, calendar, timer, media, controls, battery, AI, audio and camera are notch pages drawn by `widgets/shell.rs` into the notch's own surface, not popups. They cannot be ported as windows: they ship as components inside the notch window. Only Spotlight, translation, the capture overlay and the (already ported) settings, What's New and wizard are real windows.

## Waves

| Wave | Content | Agents (all Sonnet or Opus) |
|---|---|---|
| A, now | Independent windows: capture overlay, Spotlight, translation/hub | 3 Sonnet, own ovnfs checkouts |
| N0 | Notch host and shell on Slint: window, pill and panel shape, expand/collapse animation, hit region, click-through, pacing, navigation, one stub page (clock), input and keyboard-focus routing, tick-driven bridge | 1 Opus, then integrator builds and live-checks |
| N1 | Pages on the N0 contract, one agent each: timer; media; controls; battery; ai + audio; camera + recording glance; clipboard + notes; calendar + banners + greeting; volume HUD + pill readout/pet/garland/dust; debug HUD | up to 10 Sonnet in parallel, own checkouts |
| N2 | Liquid Glass skin: decide (user), default is drop the D3D pass or approximate it with a Slint blur layer | 1 Opus |
| N3 | Delete `draw.rs`, `gfx*`, `window_kit` painters, `glass/` if dropped; clippy, tests, V-checks | 1 Sonnet, integrator verifies |

Tray keeps native `TrackPopupMenu` (no Slint equivalent, nothing drawn by us).

## Page contract (fixed by the integrator before N1)

- One Slint component per page in `ui/notch/pages/<name>.slint`, sized to the page box the shell gives it (620x302 DIP today), plus one `export global <Name>Bridge` holding its `in` properties and callbacks. Pointer, wheel and keyboard use Slint events; no `Key`/`Drag` enums survive.
- Rust side in `src/notch_ui/pages/<name>.rs`: a pure model (existing logic and `*_motion.rs` keyframes stay and keep their tests) and `fn sync(&mut self, now: Instant)` that pushes properties. The shell calls `sync` on the active page only, from its tick.
- A page never touches the window, regions or frame pacing. It asks for frames through the shell's `request_frame`.
- N0 publishes the exact module and trait names; N1 agents code to them and nothing else.

## Not parallel

`ui/app.slint`, `build.rs`, `main.rs`, `slint_ui/runtime.rs` and the notch shell files are edited by one owner at a time (N0 agent, then integrator). Builds and live runs of `vnotch.exe` are integrator-only on the main checkout; each agent builds only inside its own ovnfs checkout.

## Gate: service parity before the default cutover (wave N1.5)

`run_slint_shell` in `main.rs` skips `hub::install` (hub windows need the old notch HWND), and NotchHost reported three more gaps on the Slint path. None is covered by the page ports, Liquid Glass or painter cleanup. The default flips to Slint only when each item below works on the Slint notch, with a test or a logged live check:

- `hub::install` against the Slint window's HWND (translation and other hub windows open and close from it).
- Global hotkeys.
- Clipboard listener (`AddClipboardFormatListener` on the Slint window).
- Second-launch forwarding (looks for the old window class `VNotchRustShell` today).
- Shutdown order: `shutdown_services`, tray, runtime stop.

Owner: one Opus agent after N1 lands; N3 deletions are blocked on this gate.

## Status at pause

N1 page agents (PgTimer, PgMedia, PgControls, PgBattery, PgAi, PgAudio, PgCamera, PgClip, PgPill, PgOverlay) were cancelled after about 2 minutes by the user's request. Their checkouts `O:\pg*` hold partial work; nothing was applied or committed. Restart them from the same briefs.

## Gate addition: Media widget parity (before the default cutover)

`src/notch_ui/pages/media/face.rs` renders System Monitor and AI Usage as `none` and Weather as the analog face, so a Media tab configured with those widgets loses content on the Slint notch. Port the three widget slots (`widgets/system_monitor_widget.rs`, `ai_stat_widget` via the `ai_stat.slint`/`AiStat` components already built in the AI page, and the weather forecast glance) into `ui/notch/pages/media.slint`, with a snapshot for each slot (`VNOTCH_MEDIA_SLOT=sysmon|aiusage|weather`). Also unported on that page: control blur/shadow, tabular time figures, tooltip. The cutover is blocked until each slot renders its configured widget.

## Also open before cutover (from the N1 reports)
- Notch collapse is not signalled to pages (`shown(false)` only on tab change and content fade); Camera, Media, Controls and Timer use watchdog timers. Prefer one shell call on collapse.
- AI page: pin overlaps the tab strip with the long label; compare with the Direct2D shell.
- Pill and Media page run separate media feeds; Notes/clipboard global hotkeys and the compact-pill file shelf are unported.
