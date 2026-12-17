# Visual parity: Liquid Glass

Reference: `Windows/MainWindow.LiquidGlass.cs`, `Controllers/LiquidGlassController*.cs`,
`Controllers/MagnifierCaptureSource.cs`, `Windows/MainWindow.xaml` (glass stack, lines 897-945),
`Windows/SettingsWindow.xaml` (sliders, lines 2494-2568), `Windows/SettingsWindow.GlassSettings.cs`, GIF `liquid-glass`.
Ours: `src/glass.rs`, `src/glass_backdrop.rs` (new), `ui/notch/shell.slint` glass layer, `src/settings_ui/pages.rs`.

Before this branch the port drew "smoked glass": a tinted, semi-opaque fill with an outline and a sheen, because
`src/glass.rs` assumed the notch could not sample the desktop. It can: the Rust port of the original's native
capture and optics code already lives in this repo (`vnotch-ffi::sys::m12::{magcap, backdrop_composite}`,
`vnotch-core::glass::{blur, refraction, policy, hash}`), it was just never wired to the Slint notch.

| element | original (file:line, value) | ours before | action | status |
|---|---|---|---|---|
| Backdrop source | `LiquidGlassController.Capture.cs:258` Magnifier (notch in `MagSetWindowFilterList` exclude list), fallback `CaptureCompositeFrame` (wallpaper + windows), BitBlt with `WDA_EXCLUDEFROMCAPTURE` only in Ghost mode | none (smoked fill) | `glass_backdrop.rs`: `MagnifierSource` excluding the notch hwnd, `backdrop_composite::composite_frame` fallback; the notch stays visible in screenshots | done |
| Missed Magnifier frames | `Capture.cs:274` keep the last frame, 60 misses in a row disable Magnifier, retry after 3 s | none | same rule (`MAG_MISSES_TO_DROP` 60, retry 10 s) | done |
| Capture rectangle | `Capture.cs:150-175` notch rect + sampling margin, origin clamped to the virtual desktop, shift fed to the map | none | same: `compute_rim_width`, `compute_sampling_margin`, `clamp_capture_origin`, `capture_shift_*` | done |
| Blur | `LiquidGlassController.cs:464` sigma = 28 * BlurAmount^2 * dpi; `GaussianBoxRadii(sigma, 3)`; H then V box pass x3 | none | same (`Optics::sigma`, `gaussian_box_radii`, `box_blur_horizontal_parallel` + `box_blur_vertical`) | done |
| Refraction + chromatic split + distortion | `CpuRenderer.cs:170-225` LUT 512, `ScaleRefractionB/D` (`Geometry.cs:11-15`), refraction map with top/bottom radii, flat-top lift | none | same core kernels: `build_refraction_lut`, `build_refraction_rows_parallel` (cached per geometry/params), `refract_gather_parallel` | done |
| Saturation / brightness | `CpuRenderer.cs:110` sat factor 1+Saturation, bright add Brightness*255 in the gather | tint mix on the fill | applied in the gather on the real backdrop | done |
| Backdrop opacity | `MainWindow.LiquidGlass.cs:199` `GlassBackdropHost.Opacity = Opacity` | fill alpha = Opacity, floor 25 % | image opacity = Opacity; smoked fill only until the first frame / when capture fails | done |
| Tint overlay | `MainWindow.xaml:926` gradient #0CFFFFFF 0, #06FFFFFF 0.5, #160A0E14 1; opacity `clamp(0.42 + Blur*0.42 - Brightness*0.85, 0.14, 0.96)`, Variant 1: 0.16 (`MainWindow.LiquidGlass.cs:200`) | none | same gradient and opacity over the backdrop | done |
| Shape clip | `GlassContourBorder` CornerRadius 0,0,20,20 (top corners flat under the screen edge) | body rect | backdrop clipped by the body rectangle (same radius, flat top unless island/garland) | done |
| Outline / sheen | rim stack `MainWindow.xaml:940+` (depth rim, spectral split, Fresnel, glint) | edge + sheen approximation | `vnotch_core::glass::rim::render_rim` renders the eight layers (depth, cool/warm spectral split, Fresnel bloom, Fresnel, inner Fresnel, outer rim, specular) with the XAML stops, thicknesses and `compute_cpu_rim_opacities`, as one body-sized image (`glass-rim`), re-rendered only when the body size or a level changes; the old outline and top line are hidden once it exists | done (Fresnel brush is the resting state of `step_dynamic_fresnel`, not following the backdrop tint; the bloom layer's blur is a smoothstep band, not a Gaussian) |
| Grain overlay | `MainWindow.LiquidGlass.cs:211` opacity Noise*1.5 (CPU path) | none | `rim::grain_tile`: 256x256 signed noise (white/black, alpha = abs(n), splitmix64 seed 1337), repeated by a Slint `Image` between backdrop and tint at `Noise * 1.5` | done (native `GenerateGrainPbgra32` bytes are not in the sources: same tile size and seed, own generator; tiles at logical, not physical, pixels) |
| Touch light / interaction | `LiquidGlassInteractionController.cs` | none | root input area (`Forward lights`) sets `touch-x/y/level` on hover/press; a clipped radial spot at `TouchLight` strength follows the pointer with Slint `animate` (no timer: idle cost unchanged) | done (a Slint ease replaces the 6-spring `GlassInteractionState`; soft ambient glow, not the shader's rim-facing specular) |
| Idle cost | `Scheduling.cs` frame history, unchanged frames not re-presented, paused when hidden | n/a | frame hash (`frame_hash_128`): unchanged frames are not reprocessed, probe drops to 5 Hz after 3 unchanged frames; worker parks while the skin is off or the notch hidden; cap 30 fps; with any frost (sigma >= 2 px) blur, refraction and upload run at half resolution, on the worker thread, with reused buffers (see "Per-frame cost") | done |
| GPU path (`UseGpuRefraction`, `UseUltimateGpu`, D3D9/D3D11 presenter) | `LiquidGlassController.DesktopGpu.cs`, `Shaders/LiquidGlassRefraction.hlsl` | none | not ported: the Slint notch renders through femtovg/software, there is no D3D surface to present into; the CPU path is the original's own fallback | open |
| Settings rows | `SettingsWindow.xaml:2496-2538` Blur 0-100, Refraction 0-150, Edge Bend 0-1000, Chrom 0-100, Distortion 0-100, Opacity 0-100 | removed ("needs a backdrop") | restored with the original ranges; Opacity back to 0-100 | done |
| Hide from screen capture | `LiquidGlassController.cs:169` legacy, only Ghost mode hides windows | n/a | not needed: Magnifier/composite exclude the notch without hiding it | done (by design) |

Runtime proof (notebook, 2880x1800 @ 200 %): `/home/diego/refs/shots/glass/` (`glass-folded.png`,
`glass-expanded.png`, `desktop-top.png`, logs). See the branch report for the CPU numbers.

## Measurements (notebook, process CPU over 10 s, notch resting, hover expand off)

| run | default skin | glass | glass frames reprocessed / unchanged in 10 s |
|---|---|---|---|
| 2 (exact hash change test) | 5.6 % of one core | 25.1 % | 102 / 59 |
| 3 (tolerant probe, 12 fps resting cap) | 5.6 % | 15.3 % | 33 / 47 |

In run 3 the content behind the notch was a terminal streaming text (see `refs/shots/glass/run3/capture-raw.png`,
the raw capture dumped with `VNOTCH_GLASS_DUMP`), so the 33 reprocessed frames were real changes. The same dump
shows the notch is not in its own capture: the Magnification API excludes the notch window
(`MagSetWindowFilterList`, the original's mechanism), so a self-capture loop cannot start.

## Per-frame cost (offline benchmark, notebook Core Ultra 7 256V)

Why glass cost 15.3 % vs 5.6 %: the run-3 log shows 33 processed frames in 10 s, and one processed frame cost
30.7 ms of process CPU (17.5 ms wall, rayon threads in parallel), so 3.3 frames/s x 30.7 ms = ~100 ms/s, the
~10 % of a core the glass added. 14 of the 17.5 ms wall were the blur over the full 1088x460 capture: three
horizontal passes on rayon and three vertical passes on the scalar, single-threaded kernel.

Benchmark: `t.exe glass_backdrop::tests::bench --ignored --nocapture` with `VNOTCH_GLASS_BENCH=<capture png>`
(input `refs/shots/glass/run3/capture-raw.png`, 1088x460 -> notch 960x332 at 200 %, default optics, sigma
5.04 px), 200 frames, dev-fast build. Live per-stage totals: `VNOTCH_GLASS_STATS=1` (logged every 10 s).

| ms/frame | wall | process CPU | blur | gather | convert | halve |
|---|---|---|---|---|---|---|
| before (full res, scalar vertical blur, new buffer per frame) | 17.5-20.0 | 30.7-33.4 | 13.7-15.7 | 2.1-2.4 | 1.5-1.6 | - |
| full res, AVX2 + rayon kernels, reused buffer | 4.8-5.4 | 17.4-20.4 | 2.9-3.3 | 1.1-1.3 | 0.55-0.59 | - |
| half res, kernels on rayon | 2.9-3.1 | 7.8-8.0 | 1.0-1.1 | 0.4 | 0.14-0.17 | 1.0-1.3 |
| after: half res, kernels on the worker thread | 4.5-5.8 | 4.5-5.5 | 2.2-2.8 | 1.0-1.4 | 0.12-0.16 | 0.95-1.2 |

The shipped path is the last row: it spends the least CPU (rayon's spin-wait cost more than it saved on a
544x230 frame). Visual check on the same capture: the old pipeline's output is byte-identical to the new
full-res path; half res vs full res differs by a mean 0.20/255 per channel, 0.024 % of channels by more than 8
(`refs/shots/glass-perf/`). Below sigma 2 px (Blur under ~0.19 at 200 %) the full-res path stays, since a clear
glass would visibly soften. Expected idle effect for run 3 [inference, not measured live]: 3.3 frames/s x
~25 ms saved = ~8 % of a core less.
