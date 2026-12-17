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
| Content dim while copied (0.45) | `CardContentGrid` opacity | none | preview, name and source dim to 0.45 (220 ms) while the mark shows | done |
| Age labels | `_ageTimer` 1 min refresh (`Age.cs`) | fixed at search time | age recomputed from `copied_utc` against now on every view build | done |
| Cards edge fade | `CardsFadeLeft/Right` 26 DIP gradient #E6/#78/#00, opacity 160 ms, threshold 6 | none | `EdgeFade` over the strip | done |
| Chip row edge fade | 22 DIP opacity mask, 160 ms | none | same `EdgeFade` over the chip row (solid notch colour) | done |
| Chip hover / select | state colours | instant | 180 ms colour animation | done |
| Search focus ring | style trigger | instant | 120 ms border colour | done |
| Clear-search button | `AnimateLayer` 180 ms, drift 3 | instant | fade + 3 DIP drift | done |
| Panels (details, groups, approval) | `AnimateLayer` 380 ms fade, 6 DIP drift | instant | `Enter` wrapper; on close the bridge keeps the panel up and `panel-leaving` fades it out (180 ms ease-in, input swallowed), `push.rs` `Slot` | done |
| Lock, reset, delete, label dialogs | full-bleed scrim fade 380 ms, no drift | instant | `Enter` drift 0; same `dialog-leaving` exit | done |
| Status toast | `AnimateLayer` 380 ms in, 180 out | instant | fade + 6 DIP drift in; `status-leaving` fades it out 180 ms | done |
| Card menu | `MenuSurfaceSpring`: scale .95-.98, offset +-6/4, opacity spring | instant | scale 0.96 -> 1 + fade, soft-spring easing, centre origin | done (approx.) |
| Menu row press | opacity 0.7 | none | row opacity + 120 ms hover colour | done |
| Card exit (`AnimateCardLifecycle` exit 160 ms, scale .96 + 6 DIP, fade) | animated | instant | `motion.rs` keeps the removed card as a `leaving` row at its old slot for 160 ms (fade, scale .96, +6 DIP, no input) | done |
| Layer exit (`DismissTransientLayer`) | animated | instant | Slint drops an `if` item at once | `push.rs` `Slot::step` holds the layer's code on the bridge for 180 ms after the view closes it and sets `panel/dialog/approval/status-leaving`; `Enter` and `StatusToast` fade out (ease-in); reduced motion drops at once. The lock screen still leaves at once | done |
| Delete and label dialog card drift | `AnimateModalCardDrift` 6 DIP | none | the card (not the scrim) rises 6 DIP over 380 ms | done (enter only) |
| Survivor reflow on delete/insert/pin | `AnimateCardPositions` 240 ms slide | cards jump | `motion.rs` compares each card's slot by entry id between pushes and glides it from the old x (240 ms, tray ease-out); a card mid-glide restarts from its rendered offset | done |
| Card added to the tray | `AnimateCardLifecycle` entering fresh: 0.96, 8 DIP, 260 ms | pops in | arrive effect, same values | done |
| Results reveal on search/category change | `RevealResults` stagger (base 0) | none | a changed search text or category arms the reveal; the next different result list rises 18 DIP (BackEase .28, 400 ms) and fades (280 ms), 40 ms apart, at most 8 steps | done |
| Card reorder (pin moves a card to the front) | `AnimateCardPositions` | jump | covered by the survivor glide | done |
| Category chip drag-reorder (ghost 1.04, neighbours slide, landing) | `Reorder.cs`, `ReorderMotion.cs` | no chip drag (a drag on the row only scrolled) | press a chip and drag: ghost (1.04 lift 130 ms, drop shadow, 0.5 opacity outside the row), neighbours slide 170 ms, slot marker, landing 150 ms; order saved by `Job::SetCategoryOrder` (`setCategoryOrder`, `category-order.json`), shown at once while the write is pending. A drag from the row background still scrolls; edge auto-scroll while holding a chip. Maths: `plan_category_drag`/`apply_category_move` in `vnotch-core` `tray_ui.rs`, glue `chip_reorder.rs` | done (no Alt+Left/Right keyboard move: the chips take no focus) |
| Header buttons (add label, select all, delete) | row 0 of the tray, right of the search (`ClipboardHeaderActions`) | on the shell's navigation row at y 0, covering the status row's battery % | moved to the section row, left of the search (y 48), 28 DIP squares | done |
| Header/search/chips entrance on tab open | `BeginEntrance` 300/320 ms stagger | shell page transition | belongs to shell-motion | not mine |
| Drop on a category chip (`Category_DragEnter/Over/Drop`) | accepting chip dims to 0.7 (`TrayMotion.SetOpacity`), a refusing chip shows the reason toast while hovered, a drop assigns that chip's category | every drop went to the shown category | `clipboard_drop.rs`: the sink resolves the chip under the pointer through `set_chip_resolver` (the page measures the row: `chip_reorder.rs` `chip_at`), checks files against the chip (`eval_drop_category_entries`, other content is judged on read), publishes `chip_over`; the view sets `chip-dim` (0.7, 120 ms) or the `categoryOnly*` / `categoryMismatch` toast; a refused drop gets `DROPEFFECT_NONE`. Not checked on Windows (the user's PCs were in use) | done (VPS check only) |
| Reduced motion (`AnimationConfig.ReduceMotion`, set from the battery saver) | motion 80 ms, no spring, exits dropped | clipboard timings fixed | `easing::reduce_motion()` (set by `Shell::set_reduce_motion`) turns `ClipboardBridge.motion` off; every tray `duration:` goes through `ClipboardBridge.dur()` (capped at 80 ms), springs fall back to ease-out, the chip row scroll takes the flag, and the Rust exits/glides/reveals already follow `motion` | done |
| Keyboard chip move (Alt+Left/Right, `Reorder.cs`) | moves the focused chip | chips are `TouchArea`s and take no focus | needs focusable chips and a focus ring in the row; the tray has no chip focus model | missing, documented |
| Copy peek in the pill | `PlayClipboardPeek`: pill bounce (x +0.06, y 0.95, 100 + 400 ms) + "Copied" text slides in 8 DIP (250/350 ms) over the music visualiser for 1600 ms | none; `clipboard_feed::subscribe()` has no consumer | lives in `pill.slint` / notch pill state (owned by ParityPill) | missing, handed off to ParityPill (see report) |
