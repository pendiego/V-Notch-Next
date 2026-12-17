# Visual parity: info pages (timer, clock, notes, calendar, camera, AI usage, agents, translation, banners)

Original = `/home/diego/refs/V-Notch-orig`. Ours = `rust/crates/vnotch-app`. The port draws these pages on the
"Midnight" board (token colours, 20 DIP page pad, `s1` cards); the original hard-codes its own palette per control.
Where the port made a deliberate token choice (accent follows the theme, not fixed orange `#FF8C00`) it is kept.

| element | original | ours | action | status |
|---|---|---|---|---|
| Timer start button fill | `CountdownView.xaml` StartBtn: vertical gradient `#FFA033`→`#FF7A00`, 1px `#2EFFFFFF` border, glow `#FF8C00` blur 16 op .4 | flat `Midnight.accent` | accent-lightened→accent gradient, hair-strong border, accent glow blur 16 (`timer.slint` start rect) | done |
| Timer reset button | 40px disc, `#10FFFFFF` fill, 1px `#26FFFFFF` border | disc `s2`, no border | 1px `hair-strong` border | done |
| Timer step capsule | `#0EFFFFFF` fill, 1px `#20FFFFFF` border | `s2`, no border | 1px `hair` border | done |
| Timer progress | 3px, fill gradient `#FF9F0A`→`#FF6B00`, 5px glowing head dot (`#FFC24A`, glow blur 8) | flat accent, no head | gradient + glowing head dot while progress>0 | done |
| Timer/calendar card edge | bar border 1px `#18FFFFFF` | none | 1px `hair` on both cards | done |
| Timer layout | single 58px bar: reset 40, start 46, display 46 (28 bold tabular), stepper 34x46 | two 270x218 cards (countdown + month), chips, volume row | different composition by design (Midnight board); hit-test coordinates of `widgets/timer_page.rs` are tied to it | not changed, design divergence |
| Timer display panel | gradient `#F20B0B0B`→`#F7050505`, radius 13, border `#22FFFFFF` | digits on card | the clipped 246x62 digits box now carries the gradient, radius 13 and border; no coordinates changed | done |
| Timer digit roll | `NumberFlowText` | `FlowRow` roll (`flow.rs`) | already ported | ok |
| Timer completion pill | restart/dismiss discs | `TimerCompletionPill` | ported | ok |
| White noise chips | `WhiteNoiseStrip.xaml.cs`: hover fade 180, label scale 1.03/0.93, sliding accent pill with morph | `timer_page.rs` chip motion + selection pill | already ported (`CHIP_FADE`, `CHIP_SLIDE`) | ok |
| White noise strip meters | none: the original strip has no waveform/level animation (only chips, pill, mute, volume bar, sync toggle) | none | nothing to port; the earlier per-chip waveform note was wrong | n/a |
| Volume bar hover | `AnimateVolumeBarHover`: track+fill ScaleY 1.5, 200 ms in / 160 ms out, CubicOut (kept while dragging) | fixed 4px | `StripMotion.bar` Motion, `TimerLook.bar`, bar height `4px * bar` | done |
| Mute/speaker icon swap | shrink 0.6 in 70 ms, swap, back-ease pop 140 ms; button hover 1.12 / press .88 | instant glyph swap | `want-muted`/`icon-muted`/`pop` + Timer in `timer.slint`: shrink 0.6 in 70 ms, swap, `ease-pop` 140 ms ; hover 1.12 in 140 ms and a click dip to .88 (80 ms down, 180 ms back) via `speaker_scale` in `timer_page.rs`/`look.rs` | done |
| Analog clock | `AnalogClock.cs`: ticks 1.0 minor / 1.4 major, markers at r*.70 len r*.18 thick max(2,r*.075), hands .52/.74/.82 r, hub r*.06 with hole, date at r*.56 | `media.slint` `Face` + `face.rs`, same ratios | ported; second hand and date use the theme accent instead of fixed `#E0231F` (deliberate); file owned by the media area | ok |
| Digital/word clock | `DigitalClock.cs` HH:mm Heavy 48, `WordClock.cs` Viewbox DownOnly 92 | `Face` digital/word with fit scale | ported | ok |
| Clock view (150px analog + month grid, 600x376) | `MainWindow.ClockView.cs` | timer page month card | composition differs by design (see Timer layout) | not changed |
| Calendar page | none: the original has only the 7-day strip (`CalendarPresenter`; ours `calendar_strip.rs` in the media slot); the iCal events page is a port feature | `calendar.slint`: month grid, headers, now row, shimmer bones | nothing to port; shimmer and states already present | n/a |
| AI usage | `AiUsageMotion*.cs`: spring spline (0.18,1.24,0.36,1), snappy (0.16,1,0.30,1), view ease (0.22,0.72,0.22,1); header 14/12 font, 28px buttons radius 8 | `ai_usage.slint` + `ai_usage.rs` fixed row constants | bar-fill spring overshoot not compared | not audited |
| Agent orbs | `AgentOrb*.cs`, `ThinkingOrb*.cs` | `agents.slint`, `agent_sessions.slint` | not audited | not audited |
| Translation window | `TranslationWindow.*` (content motion, text reveal, scroll fades) | `ui/translation/translation.slint` | see `info-ai.md` (entrance, exit, height morph, shadow margin, drag handle, reveal, scroll fades done; selection chip needs backend) | done |
| App notification banner | `MainWindow.AppNotification*.cs`: width `max(380,collapsed)-36`, bottom margin 10/14, dismiss 5000ms, open ease Apple-out, blur cover | `src/notch_ui/overlay/banner.rs`, `banner_layout.rs` (owned by shell-motion/overlay) | not in this area's files | owner: shell-motion |
| Camera morph | `CameraMorphInMs` 380 ExpOut6, overlay out 320 delay 40, zoom 1.06, blur 16, corner 16 | `camera_motion.rs` + `camera.slint` | already ported | ok |
| Capture / flip buttons | none in the original (port additions), static | static | hover brighten, press scale 0.92, `dur-fast` | done |
| Notes | none in the original | `notes.slint` | nothing to port; note rows got hover/press wash (`dur-fast`) | done |
