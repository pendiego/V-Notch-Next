# Spotlight visual parity

Original: `Windows/SpotlightWindow.xaml` (+ `.xaml.cs`, `UI/SpotlightLayoutMetrics.cs`, `Windows/MainWindow.Spotlight.cs`).
Ours: `rust/crates/vnotch-app/ui/spotlight/spotlight.slint`, `src/spotlight_ui/*`.
Status: done = ported in this branch; skip = deliberately not ported; missing = needs backend/native work.

| element | original | ours before | action | status |
|---|---|---|---|---|
| Panel width | Window 968, Shell margin 124 → 720 (xaml:466) | 720 | none | done (already) |
| Panel radius | `CornerRadius="14"` (xaml:468) | `r-lg` 18 | `r-md` 14 | done |
| Panel material | opaque `#000` shell, no border (xaml:60-64, 470) | black + 1px `hair-strong` outline | drop outline | done |
| Panel shadow | DropShadow blur 20, depth 4, opacity .6 (xaml:455) | none | window is the panel plus a 32 DIP transparent margin (`Metrics.margin`); panel `drop-shadow` black .6, blur 20, y 4; `SetWindowRgn` now clips to that rectangle (`place::clip_rect`) so clicks below the panel pass through; a press on the margin closes the bar (`dismiss`); placement subtracts the margin so the panel stays where it was. Needs per-pixel alpha from the window: proven only in the offscreen snapshot, see the report | done, live alpha unverified |
| Position | top = max(72, 18% of work height) (`MainWindow`/`SpotlightWindow.xaml.cs:2612`) | max(96, 28%) | `place.rs` MIN_TOP 72, TOP_FRACTION .18 | done |
| Search row height | 64 (xaml:693) | 60 | 64 | done |
| Search text | 20 px bold, `#ECFFFFFF`, text left, padding 22/20 (xaml:703-735) | 15 bold, ink | 20 px bold | done |
| Placeholder | 20 bold `#99FFFFFF` (xaml:787) | 15 bold `ink3` | `white-60`, 20 | done |
| Magnifier | right edge, 19 px white (xaml:818) | left, 16 px `ink2` | moved right, 19, white | done |
| Shortcut badge | key badge `#222228`, border `#3C3C46`, r6, pad 9/3.5, 11 bold (xaml:358, 800) | pill `s2`, regular | `KeyChip`: s2 + hair-strong border, r6, bold | done |
| Query caret | custom 2×22 white caret, radius 1, white glow blur 10 opacity .95, blink 1→.15 over 520 ms auto-reversed sine (cs:747-800); hidden with a selection or without focus | Slint caret 2 | Slint caret hidden (`text-cursor-width: 0`); own `Rectangle` at the cursor position with `drop-shadow` white blur 10, opacity `.575+.425·cos` over 1040 ms restarted on each cursor move. The typing glow burst (.65→1→.65 over 140 ms) is not ported | done, burst skipped |
| Selection colour | white at .35 (xaml:742) | accent-soft | `white-30` | done |
| Inline autocomplete | dim `#94FFFFFF` suffix of the top result's title after the typed text; hidden while the field is scrolled, when it would reach the field's edge, or while the rows do not answer the query (cs:1960-2000). The original only displays it: Tab moves the selection | absent | `Spotlight::completion` (`rows::completion`, case-insensitive prefix, strictly longer title) feeds `ghost`/`completion`; ghost anchored at the measured query width. Right at the end of the text accepts it (quick actions are not ported, which owns Right in the original); Tab stays selection | done (wave 2) |
| Separator | 1px `#14FFFFFF` between search and results (xaml:828) | none | `hair` line at region top | done |
| Results visible | only once the user types (`ContentRegion` collapsed, xaml:826) | footer + one empty row always shown under the search row | region height 0 for empty query | done |
| Results region motion | fade 220 + slide −8→0 250, ease out (0.22,0.88,0.28,1) (cs:2535); height follows list 200 ms (cs:2137) | instant | `content` fade/slide, `content-h` animation | done |
| Row pitch | `MinHeight 38` + padding 8/8 + margin 2/2 → 58 (xaml:384-394, 1108) | 46 | row-h 58 | done |
| Row side inset | margin 7 (xaml:386), padding 14 | 10 / 14 | 7 / 14 | done |
| Row icon | 32 px, 46 px column (xaml:1115-1140) | 16 px | 32 px image / 22 px fallback glyph | done |
| Row title | 15 bold `#E6FFFFFF` ellipsis (xaml:1170) | 12.5 regular | `title` bold | done |
| Row subtitle | 11.5 bold `#9EFFFFFF` under title (xaml:1180) | source label right-aligned | now the second line (`source`) | done |
| Hotkey badge | `Ctrl+1..9` key badge, 10 bold (xaml:1186, `SpotlightHotkeyConverter`) | Enter chip on selected row only | badge on first nine rows; Ctrl+digit runs the row (`Key::Digit`) | done |
| Selected row | glide: `AccentSubtleBrush` + 3 px accent bar, r8, y slides 165 ms same ease (xaml:1073, cs:1063) | `s3` fill, jumps | `glide` rectangle with `animate y` 165 ms, accent-soft + bar | done |
| Hover surface | separate `#10FFFFFF` fade in 100 / out 160 ms, drawn under the content; hover never selects (xaml:395-421) | hover selected the row | `hover` callback removed; per-row surface `white` .06 with in 100 / out 160 ms; selection moves only with keys, wheel and press | done (wave 2) |
| Group headers | none in the original UI | "Apps / Files / ..." headers, results regrouped by kind | removed headers and regrouping (`Group`, `group_rows`, `header_above`); engine order kept | done |
| List height | `MaxHeight 440` (xaml:1058) | 8 rows | `max-slots` 7 (7×58 = 406) | done |
| Footer key hints | none; only `PartialSearchHint` 11 bold (xaml:1296) | Up/Down, Enter, Esc hints strip | removed; confirmation/message strip kept (11 bold) | done |
| Empty state | `StatusPanel` MinHeight 112: 24 glyph, title 14 bold `#D8FFFFFF`, hint 11 bold; warning icon on index failure (xaml:1318-1370) | single centred 15 px line | glyph + title + hint panel (`spotlight.noResults(.hint)`) | done (warning icon for unavailable Windows Search not ported: no signal in model) |
| Loading state | 24 px spinner (track `#18FFFFFF`, gradient arc), 1 s per turn, shown after 250 ms grace (cs:32, SearchActivityMotion) | "Searching…" text immediately | spinner + `searching.hint`, 250 ms grace (`SEARCHING_GRACE_MS`) | done |
| Open animation | morph 560 ms from the notch rect, start at 97 % × 82 % size, radius 10→14, ExpOut6 content (cs:2650-2760) | opacity + scale .96→1 over 220 ms | width .97 / height .82 → 1 anchored near top (0.5,0.12), 360 ms, opacity | partial |
| Morph from the notch | shell grows out of the real notch (`ISpotlightMorphHost`: rect, visual capture, return handoff) | none | needs notch window rect + hide/handoff API between `notch_ui` and `spotlight_ui` | missing feature, needs backend (shell-motion area owns the notch side) |
| Close animation | reverse morph back into the notch | fade + scale 120 ms | fade + scale 160 ms | partial |
| Open-shake on no result / error | `ShellShake` X keyframes 0,-10,8,-5,2,0 over 320 ms, 350 ms cooldown; fires on Enter with no row, a finished empty search with a queued Enter, a launch failure (cs:1764, 1541, 182, 1733) | none | `shake_offset` keyframes in `model.rs`, `shake-x` moves the panel (shadow follows); Enter with no row waits for the running search (`pending_launch`) and shakes if it ends empty; launch failure shakes | done (wave 2) |
| Quick actions / right-click menu | `QuickActionsPanel` (xaml:1242): Right at the end of the text, Apps key or Shift+F10 opens a slide-in list of Copy / Open (or the action's name) / Run as administrator / Reveal in folder / Copy path, Left or Esc returns; Ctrl+Enter reveals, Ctrl+Shift+Enter elevates, Ctrl+Shift+C copies (cs:876-925, 1236-1280) | none | needs a second list mode in the window and three engine jobs: elevated launch (`SpotlightLauncher.CanLaunchElevated`, no Rust port), pin/unpin (`prefs_command` op 1 exists) and copy path (`clipboard::set_text` exists). Reveal exists (`Engine::run(reveal)`, today bound to nothing: Ctrl+Enter runs the row). Not built: the panel is a feature of its own | missing feature, needs backend (elevated launch) + UI mode |
| AI chat panel (Tab · AI) | `AiPanel` (xaml:848): see "AI chat backend" below | none | not built (asked not to) | missing feature, needs backend |
| Pinned apps with an empty query | `SpotlightViewModel.SearchAsync("")` lists `GetPinnedApps` (cs:76-90); pin badge on the row (`MediaPinBadge`, xaml:1150) | empty query showed nothing | engine thread answers an empty query with the pinned apps of `spotlight-usage.preferences.json` (same file as the original) as a second batch of the same generation (`engine.rs::pinned_items`); rows keep the Ctrl+digit badges. The pin badge itself is not drawn | done (list), pin badge missing |
| Saved usage and preferences | engine loads `spotlight-usage.json` and `.preferences.json` at start | our FFI engine takes them only inline; `config_json` passed paths only, so launch history was written but never read back and pins never loaded | `config_json(true)` reads both files into the engine config; a file the engine rejects falls back to an empty state | done (wave 2 fix, outside the visual brief) |
| Recent / section titles | none in the UI: `IsRecent` only ranks; the original draws no section titles | n/a | none | skip (nothing to port) |
| Glass / liquid-glass material | `SpotlightWindow.LiquidGlass.cs` (optional setting) | none | out of scope | missing feature |
| Result icon for solid system icons | `SpotlightSolidIcons.cs` path icons | Segoe Fluent glyphs | keeps glyphs | skip |
| Highlight of query inside title | `HighlightedText` attached property: every space-separated word, ignoring case, in `AccentBrush` bold (`HighlightedText.cs`) | none | `rows::title_parts` uses the same mask (`highlighted_text_fill_mask_utf8`); rows carry `parts`, drawn as runs in the accent when they fit, else the whole elided title | done (wave 2) |

## AI chat backend (not built; what it needs)

Original pieces: `Windows/SpotlightWindow.Ai*.cs` (panel, history, motion, providers, toolbar, usage, scroll, memory), `Controls/AgentOrb*.cs`,
`Controls/ThinkingOrb*.cs`, `Services/Spotlight/SpotlightAiService.cs`, `SpotlightChatStore.cs`. Nothing of it exists in
`vnotch-core` or `vnotch-app` (no AI provider client, chat store, orb geometry or AI settings).

1. **Settings** (`NotchSettings.cs:174-190`): `SpotlightDefaultAi`, `SpotlightAiWordsPerSecond` (9), `SpotlightAiProvider`
   (`OpenAI` / `Gemini` / `Claude` / `DeepSeek`) and one API key + model per provider. Keys must go through the app's secret storage.
2. **Streaming client**: the original starts a native stream (`SpotlightAiHandle.TryStartStream`, request JSON built by
   `BuildRequestJson` from the history) and reads text deltas, Gemini "parts" and a usage snapshot (`AiUsageSnapshot`) from a session
   channel. Needs an HTTPS SSE client per provider with cancellation, a privacy gate (`EnsurePrivacy`) and balance lookup (`GetBalanceAsync`).
   `SpotlightAiWordsPerSecond` throttles how fast streamed words are revealed.
3. **Chat store** (`SpotlightChatStore`): encrypted list/load/latest/save/delete under `spotlight-chats.enc.store` (paged `ListAsync`,
   `ChatSummary`); needs an encrypted repository in Rust, plus the history list UI (`ChatHistoryList`).
4. **Markdown renderer** for answers (`AiMarkdown*.cs`); `foundation::markdown` exists in core but there is no Slint rich-text view.
5. **Orb** (`AgentOrbGeometry`, `AgentOrbSequence`, `AgentOrbLabel`, `ThinkingOrb.Agent`): a 24 px dot-sphere (up to 160-208 projected dots
   with x, y, z, radius, ink, alpha) from the native `vn_orb_write_frame(state, size, seconds)`; states Searching 3, Shaping 4, Listening 5,
   Solving 6 (Working 0, Composing 1, Solving 2 are not used by the agent). `AgentOrbSequence` is a shuffled bag: hold 4 s, transition .48 s,
   eased by `vn_orb_agent_transition_ease`; the label under it (`spotlight.ai.agent.<state>`) crossfades with an 8 px slide on the same
   clock and shimmers while active. The dot-frame function is not in our crates: it must be ported (core, pure) and drawn per frame in
   Slint (160 dots from a model, or a `Path` per dot layer).
6. **Window**: `AiPanel` (xaml:848, margin 24,12,24,4) replaces the results region when Tab enters AI mode; the placeholder, caret and
   autocomplete change in AI mode (placeholder brush `AiSecondaryBrush`), `AiQuotaBanner`, `AiStopButton`, `AiSuggestionButton`, provider
   picker with brand marks (`AiProviderBrand`) and an ambient glow (`StopAiAmbientGlow`). Needs the model to carry a second mode (`aiMode`)
   next to the result list, and the window to grow to the panel's height.
