# Spotlight visual parity

Original: `Windows/SpotlightWindow.xaml` (+ `.xaml.cs`, `UI/SpotlightLayoutMetrics.cs`, `Windows/MainWindow.Spotlight.cs`).
Ours: `rust/crates/vnotch-app/ui/spotlight/spotlight.slint`, `src/spotlight_ui/*`.
Status: done = ported in this branch; skip = deliberately not ported; missing = needs backend/native work.

| element | original | ours before | action | status |
|---|---|---|---|---|
| Panel width | Window 968, Shell margin 124 → 720 (xaml:466) | 720 | none | done (already) |
| Panel radius | `CornerRadius="14"` (xaml:468) | `r-lg` 18 | `r-md` 14 | done |
| Panel material | opaque `#000` shell, no border (xaml:60-64, 470) | black + 1px `hair-strong` outline | drop outline | done |
| Panel shadow | DropShadow blur 20, depth 4, opacity .6 (xaml:455) | none | window is clipped to the panel by `SetWindowRgn`; a shadow needs a larger window + layered alpha | missing (needs native window change) |
| Position | top = max(72, 18% of work height) (`MainWindow`/`SpotlightWindow.xaml.cs:2612`) | max(96, 28%) | `place.rs` MIN_TOP 72, TOP_FRACTION .18 | done |
| Search row height | 64 (xaml:693) | 60 | 64 | done |
| Search text | 20 px bold, `#ECFFFFFF`, text left, padding 22/20 (xaml:703-735) | 15 bold, ink | 20 px bold | done |
| Placeholder | 20 bold `#99FFFFFF` (xaml:787) | 15 bold `ink3` | `white-60`, 20 | done |
| Magnifier | right edge, 19 px white (xaml:818) | left, 16 px `ink2` | moved right, 19, white | done |
| Shortcut badge | key badge `#222228`, border `#3C3C46`, r6, pad 9/3.5, 11 bold (xaml:358, 800) | pill `s2`, regular | `KeyChip`: s2 + hair-strong border, r6, bold | done |
| Query caret | custom 2×22 white glowing caret (xaml:760) | Slint caret 1.5 | width 2 (glow not ported) | partial |
| Selection colour | white at .35 (xaml:742) | accent-soft | `white-30` | done |
| Inline autocomplete | dim suffix at caret (`AutocompleteText`, xaml:720) | absent | needs model: completion candidate from engine | missing feature, needs backend |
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
| Hover surface | separate `#10FFFFFF` fade in 100 / out 160 ms (xaml:395-421) | hover selects the row | hover still selects (selection glide follows the pointer); no separate surface | skip |
| Group headers | none in the original UI | "Apps / Files / ..." headers, results regrouped by kind | removed headers and regrouping (`Group`, `group_rows`, `header_above`); engine order kept | done |
| List height | `MaxHeight 440` (xaml:1058) | 8 rows | `max-slots` 7 (7×58 = 406) | done |
| Footer key hints | none; only `PartialSearchHint` 11 bold (xaml:1296) | Up/Down, Enter, Esc hints strip | removed; confirmation/message strip kept (11 bold) | done |
| Empty state | `StatusPanel` MinHeight 112: 24 glyph, title 14 bold `#D8FFFFFF`, hint 11 bold; warning icon on index failure (xaml:1318-1370) | single centred 15 px line | glyph + title + hint panel (`spotlight.noResults(.hint)`) | done (warning icon for unavailable Windows Search not ported: no signal in model) |
| Loading state | 24 px spinner (track `#18FFFFFF`, gradient arc), 1 s per turn, shown after 250 ms grace (cs:32, SearchActivityMotion) | "Searching…" text immediately | spinner + `searching.hint`, 250 ms grace (`SEARCHING_GRACE_MS`) | done |
| Open animation | morph 560 ms from the notch rect, start at 97 % × 82 % size, radius 10→14, ExpOut6 content (cs:2650-2760) | opacity + scale .96→1 over 220 ms | width .97 / height .82 → 1 anchored near top (0.5,0.12), 360 ms, opacity | partial |
| Morph from the notch | shell grows out of the real notch (`ISpotlightMorphHost`: rect, visual capture, return handoff) | none | needs notch window rect + hide/handoff API between `notch_ui` and `spotlight_ui` | missing feature, needs backend (shell-motion area owns the notch side) |
| Close animation | reverse morph back into the notch | fade + scale 120 ms | fade + scale 160 ms | partial |
| Open-shake on no result / error | `ShellShake` translate (cs:51 `ShakeCooldown`) | none | not ported | missing feature |
| Quick actions / right-click menu | `QuickActionsPanel` (xaml:1242) | none | out of scope (feature) | missing feature |
| AI chat panel (Tab · AI) | `AiPanel`, providers, history (`SpotlightWindow.Ai*.cs`) | none | out of scope (feature) | missing feature |
| Pin/recent sections, usage ranking | `SpotlightUsageStore`, `SectionTitle` | none | out of scope (feature) | missing feature |
| Glass / liquid-glass material | `SpotlightWindow.LiquidGlass.cs` (optional setting) | none | out of scope | missing feature |
| Result icon for solid system icons | `SpotlightSolidIcons.cs` path icons | Segoe Fluent glyphs | keeps glyphs | skip |
| Highlight of query inside title | `HighlightedText` attached property | none | needs per-span styling in Slint `StyledText`; not available as plain `Text` | missing |
