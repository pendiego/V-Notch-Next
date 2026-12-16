# Visual parity: info-ai (AI usage page, stat widget, agent cards/orb, translation window)

Original: `/home/diego/refs/V-Notch-orig` (Controls/AiUsage*.cs, AgentOrb*.cs, Windows/TranslationWindow*.cs/xaml).

| element | original | ours | action | status |
|---|---|---|---|---|
| AI page: card entrance | `AiUsageMotion.Entrance.cs RevealViewPane`: x ±(8+12S)=20, y 20, scale 0.96, delay 40+65·i ms, 560 ms, spline .22 .72 .22 1 | none, cards appear at once | `Reveal`/`arrive` in `ai_usage.slint`, `AiUsageBridge.go` driven from `ai_usage.rs` (go=false for one frame after push, then true) | done |
| AI page: section stagger | `RevealViewSection`: delay 70+65·pane+55·section, rise 0 (first) / 16, 440 ms move, 280 ms fade | none | `Reveal` wrapper per header, focal, row, footer/status block | done |
| AI page: meter grow + light sweep | `RevealViewMeter`: 0→target in 520 ms, delay+65, gradient sweep 600 ms, peak 0.5 | static `MProgress` | own track/fill/sweep in `Row` | done |
| AI page: blur-in of the panes | BlurEffect 3+7S → 0 over 300 ms | none | Slint has no per-element blur | missing, not portable |
| AI page: divider scale-in | `RevealViewDivider` (1 px divider between panes) | no divider, cards instead (board design) | none | deliberate board layout |
| AI page: bar change tween + flash | `BindBar`: 300 ms snappy spline, `AttachBarFlash` white 0.24 peak | rows are rebuilt each second (new model), so width cannot tween | needs in-place model updates in `ai_usage.rs` | open |
| AI page: rolling numbers | `NumberFlow` on percent | plain text | needs per-char cells like `ai_stat.slint` FlowCell | open |
| AI page: typography | percent run emphasised (26/16 px), label 10/9 | board geometry (focal `display`, caption rows) from measured C# layout | kept: layout is pinned by `ai_page::layout` tests | kept |
| Provider brand | `AiProviderBrand` SVG paths | same paths via `PaneLayout.logo` | none | at parity |
| AI stat widget (media page) | `AiUsageStatWidget.cs` | motions (bars easing, flashes, reveal, rolling numbers) already in `widgets/ai_stat_widget` Rust + `ai_stat.slint` FlowCell | none | at parity (not re-audited line by line) |
| Agent orb (`AgentOrb*.cs`: geometry, 4-state shuffled sequence, label slide 8 px / .48 s) | native thinking-orb dots + `AgentOrbLabel` | no orb anywhere in the port; `agents.slint` only has the coding-agent ask card and pill glance (different feature) | needs the Spotlight AI orb feature (dot frame writer + shuffled bag) | missing feature, needs backend (Spotlight owns it) |
| Translation window: entrance | `AnimatePopupEntrance`: x −24→0 and opacity 0→1, 260 ms, ease (.32 .72 0 1) | window appeared instantly | `intro` wrapper in `translation.slint`, `go` set when the native window is up (`session.rs`) | done |
| Translation window: layout/material | 536 px popup + 26 px shadow margin, drop shadow blur 24 / depth 6, `#FA080808`, radius 22, selection chip state, drag handle, expander | 560×372 Midnight panel from board `win_spotlight_translation` (radius 22, notch colour at .98) | board redesign, kept | kept |
| Translation: height morph, text reveal, scroll fades | `TranslationHeightHost`, `TextReveal.cs`, `ScrollFades.cs` | fixed-height window, instant result | needs fixed-size window to resize with content (Rust window sizing) | open |
| Translation: exit | dismiss fade | `hide()` at once | window is hidden by Rust; fade would need deferred hide | open |
