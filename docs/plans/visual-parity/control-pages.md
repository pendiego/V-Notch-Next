# Visual parity: control pages (Controls, Audio mixer, Battery, Bluetooth, system monitor)

Original: `Windows/MainWindow.ControlCenter*.cs`, `MainWindow.Battery*.cs`, `MainWindow.Network.cs`,
`Controls/AudioMixerView.xaml(.cs)`, `Controls/BluetoothMenuView.xaml(.cs)`. Important structural note: upstream has
no "Controls page" or "Battery page". Its control center is a status bar (battery / network / display / wireless
battery / settings buttons) top-right of the expanded notch, plus popup menus. Our Controls (tiles, strip, brightness,
power) and Battery Hub pages are port inventions, so parity here means the original's *motion and interaction
language* applied to them; only the Audio mixer is a direct port (and is already near-exact).

| element | original | ours | action | status |
|---|---|---|---|---|
| Audio slider hover swell, in | `AudioMixerView.xaml.cs:1393` ExpOut6 350 ms, bar 1.75x, thumb 1.18x | `pages/audio.rs` HOVER_IN 200 ms | 350 ms | done |
| Audio slider hover swell, out | `:1395` CubicOut 250 ms | HOVER_OUT 160 ms | 250 ms | done |
| Audio loading / content / row stagger / section fold / menu | `:350-503, :907` 180/360/280 ms, 20 ms stagger, 260 ms fold, 160 ms menu | same constants in `audio.rs:38-51` | none (already ported) | ok |
| Audio device pill hover | `:1504` instant background swap | instant | none | ok |
| Bar fill follows a reading | `MainWindow.Battery.cs:68` ScaleX 300 ms CubicInOut | `MProgress` jumped | `MProgress.animated` (300 ms in-out); on in Battery rows, hero, Controls system strip | done |
| Tone colour change (charging/low/normal) | `Battery.cs:358` ColorAnimation 200 ms CubicInOut | instant | animate tone ink, badge and bar fill 200 ms | done |
| Status-button hover | `Network.cs:299` scale 1.12, 240 ms BackOut(.32) in / 280 ms ExpOut5 out | none | Controls tile icon swells likewise | done |
| Status-button press | `Network.cs:367` 0.90 at 75 ms QuadOut then back 240 ms BackOut | none | tile icon dips to 0.90 while pressed | done |
| Tile / list button / list row / power button hover | WPF ActionBorder hover | instant background | 120 ms `dur-fast` background fade | done |
| Brightness slider hover | none upstream (audio slider language) | static 4 px track / 12 px thumb | swell 1.75x / 1.18x, 350/250 ms like the mixer | done |
| Control-center reorder slide | `ControlCenter.cs:46` 360 ms spring, drag reorder (`ControlCenterDrag.cs`) | no status bar in the page area; the shell's status row holds the battery glyph, pin and gear at fixed spots | does not map: the original reorders five cells (bluetooth, battery, network, display, settings) saved as `ControlCenterOrder`; the port has no such setting and no network/display/bluetooth cells, and the row is shell geometry (`shell.slint` `StatusRow`, `pill.rs` status items) | missing feature, needs the setting plus the cells in the shell |
| Network / Bluetooth / battery popup menus | `Network.cs:570`, `BatteryMenu.cs`, `BluetoothMenuView` submenu rows, `MenuSurfaceSpring` | Controls list mode (rows, no menu spring) | row reveal stagger (10 px rise, 280 ms ExpOut5, 20 ms step) needs per-row enter animation fed from Rust; not doable in pure Slint `for` | needs Rust |
| Battery glyph hover 1.1 | `xaml.cs:2123` 220 ms BackOut(.4) | no glyph on page | n/a | n/a |
| Charging glance, battery pill | `Battery.cs:177-335` | pill area (ParityPill) | out of scope | other area |
| NumberFlow percent text | `NumberFlowText` on battery/volume | static text | needs per-digit roll in Slint; widgets/ has `FlowText` for Direct2D only | needs Rust |

New tokens (additive, `midnight.slint`): `ease-in-out`, `ease-back`, `dur-fill`, `dur-tone`, `dur-pop-in`, `dur-pop-out`,
`dur-swell-in`, `dur-swell-out`, `dur-press`, `dur-none`. `MProgress` gained `animated` (default false).
