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
| Timer display panel | gradient `#F20B0B0B`→`#F7050505`, radius 13, border `#22FFFFFF` | digits on card | would need a layout rewrite of the model's hit coordinates | missing / risky |
| Timer digit roll | `NumberFlowText` | `FlowRow` roll (`flow.rs`) | already ported | ok |
| Timer completion pill | restart/dismiss discs | `TimerCompletionPill` | ported | ok |
| White noise | `WhiteNoiseStrip` (776 lines), `WhiteNoiseService` | chips + volume + sync switch + selection pill | ported as chips; strip's per-chip waveform animation not ported | missing feature, needs backend: per-chip level meter from the noise generator (expose an RMS value, draw 3 bars per playing chip) |
| Clock widgets | `AnalogClock.cs`, `DigitalClock.cs`, `WordClock.cs`, `ClockWidgetPresenter.cs` | `widgets/shell` clock faces (not in this area's files) | not audited here | not audited |
| Calendar | `CalendarPresenter.cs` (FontSize 9/11, highlight circle diameter from `CalendarScrollMath`) | `calendar.slint`: month grid 22x19 cells, day headers, now row, shimmer bones | layout already restructured; token typography | not changed |
| AI usage | `AiUsageMotion*.cs`: spring spline (0.18,1.24,0.36,1), snappy (0.16,1,0.30,1), view ease (0.22,0.72,0.22,1); header 14/12 font, 28px buttons radius 8 | `ai_usage.slint` + `ai_usage.rs` fixed row constants | bar-fill spring overshoot not compared | not audited |
| Agent orbs | `AgentOrb*.cs`, `ThinkingOrb*.cs` | `agents.slint`, `agent_sessions.slint` | not audited | not audited |
| Translation window | `TranslationWindow.*` (content motion, text reveal, scroll fades) | `ui/translation/translation.slint` | not audited | not audited |
| App notification banner | `MainWindow.AppNotification*.cs`: width `max(380,collapsed)-36`, bottom margin 10/14, dismiss 5000ms, open ease Apple-out, blur cover | `src/notch_ui/overlay/banner.rs`, `banner_layout.rs` (owned by shell-motion/overlay) | not in this area's files | owner: shell-motion |
| Camera | `MainWindow.Camera.cs` (668 lines) | `camera.slint` (180) | not audited | not audited |
| Notes | none found in original (`grep -ril note` hits only unrelated) | `notes.slint` | nothing to port | n/a |

Backend sketch for white-noise meters: `Services/WhiteNoiseService.cs` mixes generators; our equivalent should publish
a smoothed 0..1 level per chip into `TimerBridge.chips[i]` (new `level: float`), drawn as three 2px bars at
`x=chip centre ± 5`, height `4 + 8*level`, using `Midnight.accent-ink`.
