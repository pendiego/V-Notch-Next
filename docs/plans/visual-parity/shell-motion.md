# Parity: notch shell motion

Original: `Windows/MainWindow.Animation.cs`, `AnimationHelpers.cs`, `Presenters/NotchShellPresenter.cs`,
`NotchContentTransitionPresenter.cs`, `MainWindow.xaml.cs` (visibility), `DesktopEdgeReveal.cs`, `DragDrop.cs`.
Ours: `src/runtime.rs` (tweens), `src/notch_ui/shell.rs`, `host.rs`, `ui/notch/shell.slint`.

| element | original | ours before | action | status |
|---|---|---|---|---|
| Expand | 500 ms, `_easeAppleOut` (Animation.cs `CreateExpandPlan`/`AnimateExpandedShell`) | 400 ms apple-out | 500 ms x speed factor | done |
| Collapse | 500 ms, ExpOut6 (`CreateCollapsePlan`) | 280 ms apple-out | 500 ms ExpOut6 | done |
| Page switch resize | 500 ms apple-out | 300 ms | same clock as expand | done |
| Corner radius | own 400 ms ExpOut6 (`AnimateCornerRadius`) | lerp of size progress | own `radius` motion | done |
| Content fade | page opacity follows the shell curve, revealed by the clip | invisible until 55% progress | alpha = progress | done |
| Page rise | `ExpandedContent` Y 10 -> rest (400 ms ExpOut6), collapse to -10 | none | `page-dy` +-10 DIP | done |
| Nav/status reveal | 340 ms in / 220 out, ExpOut5, Y -6 -> rest, fade (`AnimateStatusBarReveal`) | none | `chrome-alpha/dy` layer | done |
| Settings gear | +56 ms, scale 0.86 -> 1 BackOut 0.22 (460 ms), fade | none | `gear-alpha/scale`; new `Ease::BackOut` | done (the 20 -> 45 deg rotation is not ported: the gear glyph is already upright) |
| Tab switch | enter 320 ms (slide +-22 DIP AppleOut, fade CubicInOut); exit 190 ms (slide -+14, fade QuadInOut) | instant swap | two page layers, `PageSwitch` in shell.rs | done |
| Folded-pill hover | scaleX 1.08, 500 ms damped spring in, 350 ms QuadOut out | none | `hover_grow`, width x1.08 (the original scales the content too; ours relays it out) | done |
| Auto-hide / fullscreen hide | fade 300/220 ms + slide up (height+10) 350 ms CubicOut in / 250 ms CubicIn out | `SW_HIDE` at once | `shown` motion, window hidden when the slide ends (open notch still goes at once) | done |
| Stay behind windows | desktop layer, 3 px top-edge reveal, 220 ms idle demotion, fade/slide when covered | setting ignored | `Behind` state + 50 ms poll in host.rs; z-order via `desktop_probe` | done, see limits |
| File drag opens tray | `DragDrop.cs`: Secondary on drag enter, close 150 ms after leave | opens LocalSend only | Clipboard tray when LocalSend is off/hidden, auto-close | done |
| Liquid glass | refraction shader, blur, chromatic split, fresnel (`LiquidGlass.cs`, `Shaders/`) | tinted body, edge, sheen | added lit top rim + bottom shade | partial: Slint cannot sample the backdrop, so no refraction/blur/chromatic split |
| Compact content cross-fade | collapsed content fades 200 ms out / 400 ms PowerOut3 + scale 0.8 -> 1 in | pill rows vanish/appear at once | `Shell::pill_enter`: opacity + scale on the pill layer from the collapse start; music layout fades after 180 ms over 220 ms with no zoom, other content 400 ms PowerOut3 and a spring zoom from 0.8 (`CollapseNotch`, Animation.cs:2115) | done (rows still appear once the shell is folded, the fade clock starts at the collapse) |
| HoverGlow (opacity 0.35 on hover) | `AnimateNotchHover`: 200 ms QuadOut to 0.35; radial `#28/#08/#00` white from the top centre | none | `glow-alpha` + clipped radial-gradient layer, `Fx::set_glow` | done (a circle gradient scaled to the ellipse; Slint has no elliptical radius) |
| Thumbnail morph (artwork flies compact <-> expanded) | `AnimateThumbnailExpandOverlay` | none | owned by the media page + pill, not the shell | done (`thumb_morph.rs`, see media.md) |
| Nav look | icons 22 px slots at opacity 1 / 0.45, no pill | Midnight accent pill + label | deliberate redesign kept | kept |

## Limits
- Stay-behind probes the whole window rectangle (it includes room for the largest page), the original only the resting notch, so a window near the notch makes the slide play more often.
- The lift waits 60 ms faded out instead of the original DWM cloak + compositor flush.
- Page-switch hit testing is not disabled while the pages glide (original sets `IsHitTestVisible = false`).
- Motion is not visible in static snapshots; judged from timings only.
