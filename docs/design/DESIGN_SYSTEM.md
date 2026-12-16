# Midnight design system

One token set and one component kit shared by every window: notch, settings, setup, What's New, capture,
spotlight, translation, tray, dialog and the uninstaller.

| What | Where |
|---|---|
| Tokens (`Midnight` global) | `rust/crates/vnotch-app/ui/theme/midnight.slint` |
| Components (`M*`) | `rust/crates/vnotch-app/ui/theme/components.slint` |
| Settings-only layout metrics (`Theme`) | `rust/crates/vnotch-app/ui/settings/theme.slint` |
| Lint | `python rust/tools/ds_lint.py` (exit 1 on a violation; `--summary` per file) |
| Board source of the colours | `docs/design/build/theme.py` |

## Rules

1. **No literal where a token exists.** Colours, type sizes, weights, radii, padding/spacing, border widths and
   animation durations come from `Midnight`. `ds_lint.py` rejects literals for exactly these.
2. **Add, do not approximate.** A value the scale lacks is a design decision: add a token to `midnight.slint`
   (and here), never a one-off number or a rounded neighbour.
3. **Pills and circles derive from their size**: `border-radius: self.height / 2;`, never `7px` on a 14px knob.
4. **Escape hatch** (rare, say why): `// ds-allow: reason` on the line or the line above, or
   `// ds-allow-begin: reason` … `// ds-allow-end`. Current uses: the LocalSend brand palette, the debug snapshot
   backdrop, and a dozen one-off geometries measured against the original design (drag ghost, weather hero,
   timer editor wash, dialog glyph, translation corner). `grep -rn ds-allow rust/crates` lists them all.
7. **Settings indents and card metrics** that are not shared live in `Theme` (`settings/theme.slint`) and must
   point at a `Midnight` token whenever their value equals one.
5. **Geometry is not tokenised.** Absolute `x/y/width/height` of notch pages are measured layouts; only the
   control metrics below are shared.
6. A new window imports `Midnight` and the `M*` components; it never declares its own colours or type.

## Colour

Values below are the default theme, Midnight. The colour tokens (everything except `notch`, `white*` and `scrim`) are `in-out`: Rust sets them from the active theme palette (`theme::palette()`, `slint_ui::sync_theme`), so a theme changes colours only; token names and rules stay the same. The notch body stays `#000000` in every theme. With the accent set to "default", `accent` is the theme's accent.

| Token | Value | Use |
|---|---|---|
| `notch` | `#000000` | the notch body |
| `win-bg` / `win-sidebar` | `#0d0e12` / `#111218` | window and sidebar background |
| `s1` / `s2` / `s3` | `#13141a` / `#1c1e26` / `#272a35` | raised surfaces: card, field/control, hover |
| `hair` / `hair-strong` | white 7% / 14% | borders, dividers; strong for control edges |
| `ink` / `ink2` / `ink3` | `#f4f5f8` / white 65% / white 36% | primary, secondary, disabled/placeholder text |
| `track` | white 12% | slider/progress/toggle-off track |
| `accent` | user swatch (set from Rust) | primary actions, focus, selection |
| `accent-soft` / `accent-ink` | accent at 18% / lightened | selected wash / text on that wash |
| `on-accent` | `#050a18` | text on `accent` |
| `ok` `warn` `danger` (+ `-soft`) | green / amber / red (+ 18% wash) | status |
| `scrim` | black 50% | modal veil |
| `white`, `white-60`, `white-30` | white, 60%, 30% | knobs, glyphs on the black notch or photos |

Status colours always pair a solid (`danger`) text/icon with its `-soft` wash as background.

## Spacing

`sp-2 sp-4 sp-6 sp-8 sp-10 sp-12 sp-14 sp-16 sp-18 sp-20 sp-24` (name = pixels), on the 4px `grid`.
Used for `padding*` and `spacing` only. Defaults: inline gap `sp-8`, icon↔label `sp-6`, card padding `sp-16`,
window padding `pad` (20px), `top` (44px) for the window top inset.

## Radius

| Token | px | Use |
|---|---|---|
| `r-hair` | 2 | bar ends, tracks |
| `r-2xs` | 4 | small thumbnails |
| `r-xs` | 6 | small controls |
| `r-ctl` | 8 | buttons, inputs, list rows |
| `r-sm` | 10 | fields |
| `r-pane` | 12 | inner panels |
| `r-md` | 14 | cards |
| `r-xl` | 16 | large cards, sheets |
| `r-lg` | 18 | windows, popovers |
| `r-pill` / `self.height / 2` | full | chips, segmented, toggles, knobs |

## Borders

`bw` 1px for every hairline and focus ring (focus colour = `accent`); `bw-strong` 1.5px for a selected card edge.

## Typography

One family, `font` (Segoe UI); `mono` (Consolas) for code and digits.

| Token | px | Role |
|---|---|---|
| `display` | 40 | hero numbers (timer, clock) |
| `heading` | 24 | window/page titles |
| `title-lg` / `title` / `title-sm` | 16 / 15 / 14 | section and card titles |
| `body-lg` / `body` | 13 / 12.5 | running text, field text |
| `ui` | 12 | button and menu text |
| `label` | 11.5 | row labels, secondary text |
| `small` | 11 | chips, segmented, meta |
| `caption` | 10.5 | smallest hint text |

Weights: `regular` 400, `medium` 500, `semibold` 600, `bold` 700. Titles and button text are `bold`; body is
`regular`; selected chips/segments switch `regular` → `bold`.

## Controls

Heights: `h-chip` 24, `h-seg` 28, `h-ctl` 32 (buttons, settings controls), `h-field` 36, `h-row` 40.
Disabled: `opacity: Midnight.disabled` (0.4). Motion: `dur-slow` 320ms with `ease-out`; most animation is
driven from Rust, so keep new Slint `animate` blocks on these two.

| Component | Notes |
|---|---|
| `MButton` | `kind`: 0 primary (accent fill), 1 secondary (`s2`), 2 danger (`danger-soft`), 3 ghost (hairline). `enabled`, `clicked()`. Space/Enter activate; focus ring `accent`. |
| `MChip` | filter/toggle pill, `h-chip`; `selected` uses accent wash. |
| `MSegmented` | `labels`, `active`, `selected(int)`; `h-seg`. |
| `MToggle` | 34×20 switch, `on`, `toggled()`. |
| `MSlider` / `MProgress` | 4px track, 14px knob; progress takes `fill`. |
| `MField` | `h-field` text display; border `hair` → `accent` focused → `danger` error. |
| `MCard` | `s1` surface, `r-md`; `bordered` adds a `hair` edge. |

Use a component before writing a new rectangle-with-TouchArea. A new control variant becomes an `M*`
component (or a `kind`), with its metrics taken from the tokens above.

## Verifying

1. `python rust/tools/ds_lint.py` → `0 violation(s)`.
2. `cargo build -p vnotch-app` (Slint compile).
3. Visual: render windows offscreen with `vnotch.exe --snapshot-window <window> … out.png` (settings pages,
   setup pages, notch views and pills, spotlight, tray, dialog, translation, changelog, capture) and compare
   against a build from before the change. A token migration must be pixel-identical.
