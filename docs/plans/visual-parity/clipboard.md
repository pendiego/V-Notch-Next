# Clipboard tray: visual parity gap list

Original: `Controls/ClipboardTray.*.cs`, `ClipboardTray.xaml`, `MainWindow.ClipboardPeek.cs`.
Ours: `ui/notch/pages/clipboard.slint` + `clipboard/*.slint`, `src/notch_ui/pages/clipboard/*`, `src/widgets/clipboard_page/*`.
The port keeps its own board layout (136x144 tiles, not the original 210-wide image cards); only motion, feedback and
states are ported. Durations are tokens in `ui/theme/midnight.slint` (`dur-edge/pop/exit/fade/enter/jump`, `ease-in`,
`ease-spring`, `ease-pop`).

| element | original | ours before | action | status |
|---|---|---|---|---|
| Card entrance | `AnimateCardJumpEntrance`: rise 18 DIP, BackEase 0.28 400 ms, fade 280 ms, delay `min(i,7)*40 + 60` (Motion.cs) | none (cards pop in) | `Card.rise/shown` + `Strip.intro` timer (900 ms): cards made in the strip's first moments stagger, scrolled-in cards do not | done |
| Card hover wash | `HoverFeedback` #0CFFFFFF, 180 ms in / 220 out | border only, instant | animated wash + animated border colour | done |
| Card selected wash | `SelectedFeedback` #18FFFFFF, 180 ms | border only, instant | animated wash | done |
| Card press | scale 0.95, 120 ms down / 180 ms up (`AnimateCardPress`) | none | `transform-scale` while pressed and not dragging | done |
| Card actions (pin/more) | fade via `TrayMotion.Opacity` | `if` pop | always present, opacity 180 ms; pinned glyph cross-fades | done |
| Copied mark | scrim #35000000 + badge: scale 0.70 -> 1.10 -> 1 (220 ms), fade 200 ms in; 240 ms ease-in out | `if` pop | state with in/out transitions (scale + opacity), overshoot easing | done |
| Content dim while copied (0.45) | `CardContentGrid` opacity | none | not ported (scrim covers it) | skipped |
| Age labels | `_ageTimer` 1 min refresh (`Age.cs`) | fixed at search time | age recomputed from `copied_utc` against now on every view build | done |
| Cards edge fade | `CardsFadeLeft/Right` 26 DIP gradient #E6/#78/#00, opacity 160 ms, threshold 6 | none | `EdgeFade` over the strip | done |
| Chip row edge fade | 22 DIP opacity mask, 160 ms | none | same `EdgeFade` over the chip row (solid notch colour) | done |
| Chip hover / select | state colours | instant | 180 ms colour animation | done |
| Search focus ring | style trigger | instant | 120 ms border colour | done |
| Clear-search button | `AnimateLayer` 180 ms, drift 3 | instant | fade + 3 DIP drift | done |
| Panels (details, groups, approval) | `AnimateLayer` 380 ms fade, 6 DIP drift | instant | `Enter` wrapper | done (enter only) |
| Lock, reset, delete, label dialogs | full-bleed scrim fade 380 ms, no drift | instant | `Enter` drift 0 | done (enter only) |
| Status toast | `AnimateLayer` 380 ms in, 180 out | instant | fade + 6 DIP drift in | done (enter only) |
| Card menu | `MenuSurfaceSpring`: scale .95-.98, offset +-6/4, opacity spring | instant | scale 0.96 -> 1 + fade, soft-spring easing, centre origin | done (approx.) |
| Menu row press | opacity 0.7 | none | row opacity + 120 ms hover colour | done |
| Layer / card exit (`DismissTransientLayer`, `AnimateCardLifecycle` exit 160 ms, scale .96 + 6 DIP) | animated | instant | Slint drops an `if` item at once; needs Rust to keep rows alive for the exit | missing, needs backend (keep removed rows in the pushed model for 160-240 ms with a `leaving` flag) |
| Delete-dialog card drift | `AnimateModalCardDrift` 6 DIP | none | the dialog surface is positioned by the page | skipped |
| Survivor reflow on delete/insert | `AnimateCardPositions` 240 ms slide | cards jump | needs previous x per card id in `push.rs` | missing, needs backend |
| Results reveal on search/category change | `RevealResults` stagger (base 0) | none | needs a "results replaced" generation from Rust | missing, needs backend |
| Category reorder / card reorder motion | `Reorder*.cs` | not ported | out of scope for this pass | missing feature |
| Header/search/chips entrance on tab open | `BeginEntrance` 300/320 ms stagger | shell page transition | belongs to shell-motion | not mine |
| Copy peek in the pill | `PlayClipboardPeek`: pill bounce (x +0.06, y 0.95, 100 + 400 ms) + "Copied" text slides in 8 DIP (250/350 ms) over the music visualiser for 1600 ms | none; `clipboard_feed::subscribe()` has no consumer | lives in `pill.slint` / notch pill state (owned by ParityPill) | missing, handed off to ParityPill (see report) |
