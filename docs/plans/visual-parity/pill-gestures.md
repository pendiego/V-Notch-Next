# Visual parity: folded pill and gestures

Original: `Windows/MainWindow.Gestures.cs`, `Controllers/GestureController.cs`, `MainWindow.CompactPill.cs`,
`MainWindow.AnimationHelpers.cs` (`PlayTrackChangeBounce`, `AnimateThumbnailHover`), `MainWindow.Media.cs`
(`AnimateThumbnailSwitchOnly`), `MainWindow.Controls.cs` (volume HUD), `MainWindow.PrivacyIndicators.cs`.
Ours: `notch_ui/pill_gesture.rs` (new), `notch_ui/pill.rs`, `notch_ui/shell.rs`, `notch_ui/host.rs`, `ui/notch/pill.slint`,
`ui/notch/shell.slint`, `widgets/privacy_dot.rs`, `widgets/volume_hud.rs`.

Status: done / ported-before (already matched) / needs-backend (not done, sketch below).

| element | original | ours before | action | status |
|---|---|---|---|---|
| swipe left/right on the pill | `GestureController`: 40 px horizontal, 1.6 direction lock, 4 px dead zone, 400 ms cooldown; left = next, right = previous; 500 ms media debounce | core `evaluate_gesture_move` existed, nothing used it | `GestureFx` tracks the press with the core policy; `Shell::gesture_move` skips the track | done |
| swipe down | 35 px vertical, opens Secondary view | missing | opens the notch on the Secondary (clipboard) tab | done |
| double tap | tap < 8 px travel, 2nd tap within 350 ms toggles play/pause (`ExecuteGestureDoubleTapAsync`) | missing | `gesture_end` toggles play/pause; no click on the 2nd tap | done |
| gestures vs window drag | drag wins when `AllowNotchDragging` (`NotchBorder_MouseLeftButtonDown`) | n/a | gesture tracking starts only when dragging is off; needs `EnableGestureControls` and media playing | done |
| drag feedback | pill follows finger: `dx*0.3`, clamp ±20; snap back 350 ms spring (`AnimateGestureSnapBack`) | missing | `Shift::Drag` then `Shift::Snap`; `NotchBridge.gesture-dx` shifts the whole notch (ears included) | done |
| swipe flick | to ±12 in 100 ms QuadOut, back by 400 ms spring | missing | `Shift::Flick` | done |
| swipe squash | scale 0.96 at 80 ms QuadOut, 1.0 at 350 ms spring | missing | `Pulse::Swipe`, scale about the top centre (`transform-origin`) | done |
| swipe-down pull | scaleY 1.08 at 120 ms, 1.0 at 400 ms spring | missing | `Pulse::Down` | done |
| double-tap bounce | 0.92 (80 ms QuadIn), 1.06 (200 ms QuadOut), 1.0 (450 ms spring) | missing | `Pulse::DoubleTap` | done |
| middle-click squash | Y 0.94/1.028/1.0, X 1.022/0.988/1.0 at 75/190/380 ms | middle toggled play/pause, no motion | `Pulse::Middle` | done |
| track-change bounce | `PlayTrackChangeBounce`: X +0.12 at 150 ms QuadOut, Y 0.92, back by 800 ms spring | missing | `take_track_bounce` -> `Pulse::TrackChange` | done |
| artwork crossfade on track change | `AnimateThumbnailSwitchOnly`: old fades 560 ms cubic-in and shrinks to 0.96 (820 ms sine), new waits 220 ms then 600 ms cubic-out, scale 1.05 -> 1 quintic-out | artwork swapped instantly | `ThumbSwitch` + `PillBridge.thumb-prev*` | done (blur radii not ported: Slint has no per-image blur) |
| privacy dot colours | mic `#FF9500`, camera `#30D158`, location `#00AEEF`, screen rec `#FF3B30` | red/amber/accent | original colours | done |
| privacy dot size and margin | 7 px; right margin 27, 34 on the music pill | 6 px; 27 | 7 px; 34 DIPs when the music pill shows | done |
| privacy dot motion | fade 350 ms ExpOut7, pop 1.2 -> 1, breathing 1400 ms, colour 300 ms | `dot_motion.rs` | none | ported-before |
| volume HUD | morph 350/240 ms in, 340/220 ms out, pulse 85/505 ms, hide 1200 ms | `volume_hud.rs` uses the core `volume_hud_transition` | none | ported-before |
| volume HUD blur on enter/exit | blur 10 -> 0 (in), 0 -> 9 (out) on the HUD and 7 on the media content | `blur` flag read, no blur drawn | Slint has no blur on a path group; skipped | needs-backend |
| compact thumbnail hover | `AnimateThumbnailHover`: thumbnail x1.5 (x1.28 island), pill +32x+36 (+24x+22), title/artist text fades in (200 ms in, 240 out), marquee | missing entirely | `notch_ui/pill_hover.rs`: pill +32x36 (+24x22 island) 500 ms ExpOut6 in / 350 QuadOut out, artwork spring scale, radius to 24 (island: height/2), title fade 200/240 ms; pointer on the artwork enters (only when hover-expand is off), leaves 22 DIPs outside the grown pill | done (title only, as the original shows; no marquee, long titles are trimmed; no hover delay timer) |
| pill hover scale | `NotchHoverScaleX = 1.08` on mouse over (the gesture storyboards rest there) | not ported; storyboards rest at 1.0 | needs the hover motion in `Runtime`; storyboards then use `rest_x` | needs-backend |
| play/pause glyph swap on the pill | double tap updates the icon (`UpdatePlayPauseIcon`) | the pill shows bars only; they stop when paused | bars already follow `is_playing` | ported-before |
| `NotchWrapper` squash while the notch is expanded | all storyboards bail when expanded | same | `gesture_begin` refuses while expanded; bounce skipped while expanded | done |

## Notes
- `EnableGestureControls` off: no tracking, no swipes, no middle click (as before).
- The non-Windows dev host (`notch_ui/mod.rs`) was not changed; the shell methods are only called from `host.rs`.
- Shared files touched additively: `shell.slint` (three properties and the transform on the root rectangle),
  `shell.rs` (one field, five `gesture_*` methods, a block in `frame`, thumbnail props in `push_pill`),
  `host.rs` (press routing), `media_page.rs` (`skip`).

## Wave 2 additions
| element | original | ours | status |
|---|---|---|---|
| clipboard copy peek | `PlayClipboardPeek`/`ShowClipboardCopiedState`: pill bounce X 1.06 / Y 0.95 at 100 ms QuadOut, rest by 500 ms spring; artwork fades 150 ms, "Copied" slides in from -8 (250 ms fade, 350 ms ExpOut6), bars morph to a check, reverts after 1600 ms | `Pulse::ClipboardPeek`, `Fx::peek`, `Visualizer::set_copied_feedback`; fed by `clipboard_feed::subscribe()` `Captured`; text is the existing `clipboard.copied` key | done |
| notch widens with lyrics | `SyncExpandedMediaWidth` -> `compute_expanded_width`: 480 normally, 328 only in no-widget mode, lyrics lift it back to 480 | the port has no no-widget mode and the media page is already 480 wide (its lyrics column lives inside it), so nothing widens | not needed; add a width flag in `notch_chrome::page_size` if no-widget mode is ever ported |
| snapshots | n/a | `VNOTCH_PILL_FX=hover|peek vnotch.exe --snapshot-window notch out.png --pill music` | done |
