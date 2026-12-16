# Parity: file shelf and drag-and-drop

Original "File Shelf" (README GIF `file-shelf`) is the Secondary view, today's Clipboard tray: files dragged onto the
notch open it, the tray stores them, items drag back out. There is no separate shelf code in upstream; the pieces are
`Windows/MainWindow.DragDrop.cs`, `MainWindow.DropFeedback.cs`, `MainWindow.xaml` (`ClipboardDropGlow`,
`ClipboardDropBadge`) and `Controls/ClipboardTray.Drop.cs`. Our port already has the OLE target and the store import
(`src/clipboard_drop.rs`, `clipboard_feed`), the drop tile and card drag-out (`widgets/clipboard_page`). Our "shelf"
(`vnotch_core::pill_status::shelf`, folded-pill file count) is a port-only feature with no upstream counterpart.

Paths: orig = `/home/diego/refs/V-Notch-orig/`, ours = `rust/crates/vnotch-app/`.

| element | original | ours (before) | action | status |
|---|---|---|---|---|
| Drop-hover outline | `MainWindow.xaml:878` border inset 2, radius = notch, 1.5 px `#90FFFFFF`, fill `#0CFFFFFF`; opacity to 0.65 in 140 ms `TrayMotion.EaseOut` on DragEnter (`DropFeedback.cs:24`) | none: nothing lit while dragging | `ui/notch/pages/clipboard/drop_feedback.slint` + `DropState.hover` set by the OLE sink (`clipboard_drop.rs track/DragLeave/Drop`) | done |
| Drop-confirm flash | `DropFeedback.cs:33` outline jumps to 1, fades to 0 in 250 ms | none | `View.drop_glow` from `drop_feedback()` (`slint_api.rs`), fed by new `Reply::DropImported` | done |
| Confirm check badge | `xaml:882` 28 px circle `#EEFFFFFF`, top 12 right 14, check `M0,5 L4,9 L11,1` stroke 2 `#151519`; holds 650 ms then fades 180 ms | none | same overlay; ink = `Midnight.on-accent` (token, nearest to `#151519`) | done |
| Badge spring | `DropFeedback.cs:48` scale 0.85 -> 1.035 (150 ms, spline .2 .8 .25 1) -> 1.0 (260 ms, spline .25 1 .5 1) | none | `drop_feedback()` keyframes via `Ease::Bezier` | done |
| Reset on collapse/hide | `ResetClipboardDropFeedback` when view goes Compact | n/a | `set_visible` clears `drop_flash`; `push::clear` zeroes props | done |
| `DropImported` event | `ClipboardHistoryController.cs:372` after stored import with entries, only for drops | n/a | `import()` replies `DropImported` when `ImportMode::Drop` stored entries (not on approval wait) | done |
| Category refusal | `ClipboardTray.Drop.cs:203,228` `CanDropPayloadCategory`; toast `categoryOnlyImages/Links/Files/categoryMismatch` | strings existed, rules existed in core (`eval_drop_category_payload`), never called: any drop was stored in any category | `import_drop` checks it and replies the toast key | done |
| Drag-enter opens tray | `DragDrop.cs:31` `RequestView(Secondary)`, remembers auto-expanded, collapses on leave after 150 ms if cursor is outside | folded notch + file drag opens LocalSend page (`host.rs open_for_file_drag`), not the tray; no collapse-on-leave | needs `host.rs` (shell-motion owned): pick Clipboard when LocalSend is not the target, collapse again if auto-opened | missing, owner: shell-motion/host |
| Drop on category chip | `Category_DragEnter/Over/Drop`: chip dims to 0.7 when it accepts, reject toast while hovering, drop assigns the category | drops always go to the current category | needs chip hit rects in `DropState` (like `set_localsend_recipients`), chip opacity prop in `ChipRow`, `Route::History(Some(chip category))` | missing, backend sketch below |
| Tray dashed drop tile / empty state | GIF: inbox icon + "drop files here", dashed outline | exists (`strip.slint` drop tile, `dash-path`) | none | ok |
| Item tiles (thumbnail, name, add/remove motion) | tray cards, `ClipboardTray.Motion.cs` | exists, owned by the clipboard area | none here | out of scope |
| Drag-out of cards | OLE `DoDragDrop` | `clipboard_drop::drag_out`, `Reply::Drag` | none | ok |
| Reduce-motion (80 ms) | `AnimationConfig.ReduceMotion` shortens to 80 ms, no spring | no setting wired in this page | follow-up when a shared reduce-motion flag reaches the page | open |

## Backend sketch: drop on a category chip

1. `DropState` gets `chips: Mutex<Vec<([i32;4], String)>>` in screen px (same conversion as
   `notch_ui/pages/localsend.rs tile_rects`), refreshed by the page tick.
2. `DropSink::route`: while the page accepts, a point inside a chip rect returns `Route::History(Some(category))`
   instead of the page category; `track` publishes the hovered chip in `DropState.hover_chip`.
3. `ClipboardBridge` gets `drop-chip: int`; `ChipRow` dims that chip to 0.7 (`TrayMotion.EaseOut`, 120 ms).
4. After the import, select the category (`SelectCategory` in `CompleteCategoryItemsDropAsync`).

## Backend sketch: tray opens on a file drag

In `host.rs open_for_file_drag`, when LocalSend is off or not the intended target, set view `Clipboard`, remember
`auto_expanded`, and on drag leave (token stale for 150 ms, cursor outside the notch) collapse if still auto-expanded.
Needs the `shell-motion` owner (`host.rs`).
