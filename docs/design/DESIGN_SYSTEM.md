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

## Console language

1. **Deck, key, well.** A deck (`MCard`) groups. A key (`MKey`/`MKeyFace`) is anything you press. A well
   (`well`) is recessed: text fields and the socket of an empty page. Something that cannot be pressed never
   looks like a key.
2. **Light means state.** Unlit = off. Lit from inside (level 1) = selected or on. Solid (level 2) = the
   primary action, or recording/live. Never light for decoration.
3. **Red is on air.** Recording and streaming use `danger`. While either runs, the current scene is red
   (tally); otherwise it takes `accent`.
4. **The number is the headline.** The value is large, its label small (`notch-meta`, `ink2`).
5. **Readings are LED ladders (`MMeter`); things you drag are faders (`MCap` on a thin track).**
6. **No idle frames.** Lamps and halos are static; only state changes and presses animate.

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
| `deck-lit` | `s1` mixed with 8% white | the lit top edge of an `MCard` deck |
| `well` | `s1` darker 0.9 (light: `s2`) | recessed fields and empty-page sockets |
| `key-top`, `key-top-hot` | `s3` (light: `s1` / `s2`); `s3` mixed with 8% white | a key face top, hovered top |
| `key-bottom`, `key-bottom-hot` | `s2` / `s3` | a key face bottom, hovered bottom |
| `key-lip` | `s1` darker 0.7 (light: `s3` darker 0.2) | the unlit lip under a key face |

`deck-lit`, `well`, `key-top*`, `key-bottom*` and `key-lip` are derived inside `Midnight` from `s1`–`s3`
and `light`, so every palette follows without a new Rust palette entry.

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

Every radius token except `r-pill` multiplies its px by `radius-scale` (see Customization).

## Borders

`bw` 1px for every hairline and focus ring (focus colour = `accent`); `bw-strong` 1.5px for a selected card edge.

## Typography

One family, `font` (Segoe UI); `mono` (Consolas) for code and digits.

| Token | px | Role |
|---|---|---|
| `display` | 40 | hero numbers (timer, clock) |
| `hero` | 31 | weather temperature, OBS timecode |
| `readout` | 20 | a value beside its label |
| `heading` | 24 | window/page titles |
| `title-lg` / `title` / `title-sm` | 16 / 15 / 14 | section and card titles |
| `body-lg` / `body` | 13 / 12.5 | running text, field text |
| `ui` | 12 | button and menu text |
| `label` | 11.5 | row labels, secondary text |
| `small` | 11 | chips, segmented, meta |
| `caption` | 10.5 | smallest hint text |

Weights: `regular` 400, `medium` 500, `semibold` 600, `bold` 700. Titles and button text are `bold`; body is
`regular`; selected chips/segments switch `regular` → `bold`.

Every type size token multiplies its px by `text-scale` (see Customization).

## Customization

Three in-out scalars on `Midnight` let the user adjust the notch look in Settings > Appearance > Cards & text:
`text-scale` (default 1), `radius-scale` (default 1), and `card-outline` (default `false`). Only the
notch window pushes non-default values (`slint_ui::sync_notch_look`); the other windows keep the defaults.
Rust that measures or paints notch text (media rows, lyrics, banners, the folded pill, the AI gauge) multiplies its sizes by
`theme::look()`. The option values:

- **Roundness**: square `0.4`, default `1`, round `1.5` (`radius-scale`).
- **Text size**: small `0.92`, default `1`, large `1.12` (`text-scale`).
- **Card style**: filled (`card-outline` false), outlined (`card-outline` true).

Every type token scales with `text-scale`, every radius except pills scales with `radius-scale`, and
`r-pill` and the `self.height / 2` rule stay unchanged. Notch cards use `MCard`: filled draws the
`deck-lit` top edge into `s1`; outlined draws a transparent surface with a `notch-card-edge` hairline.
`card-outline` is `false` when filled and `true` when outlined. A fixed-height text box must grow with the font (for
example `height: max(<old>, self.font-size * 1.45)`) so larger text does not clip.

## Expanded notch

Use `notch-title` for section headings (14, bold), `notch-text` for rows and actions (12), and
`notch-meta` for supporting text (11). Use `ink` for names and values, `ink2` for readable details.
Reserve `ink3` for disabled content and placeholders.

Cards are `MCard` decks with `notch-card-radius` (14); fields and the empty page's socket are `well`
recesses with `notch-control-radius` (8) or `r-pane` (12). Filters stay pill-shaped. Sliders share
`notch-track` (4) and the 12×18 `MCap` fader cap with the component kit. Keep the pointer target larger
than the visible track.

Lists (Agents page) are one grouped `s1` card, not a box per row: rows separated by `hair` lines
inset from the text column, no line after the last row. A row leads with a `notch-tile` (28) icon
tile (`s2`, `notch-control-radius`; `accent-soft` with an `accent-ink` glyph when selected). Status
and tags are `notch-badge` (20) pills: solid dot and text on the matching `-soft` wash; a neutral
state uses `s2` with `ink2`; an off state drops the wash and uses `ink3`.

Page margins are symmetric: the Media page's cover starts 20 DIP from the left edge and every widget
in its slot (calendar, clocks, weather, system monitor, AI usage) uses the same 120×92 box ending
20 DIP from the right edge. Big text in a fixed card (digital and word clocks) scales down to fit
the card less `sp-14` on each side instead of touching its edges.

### Responsive pages

The notch height hugs the page's content. These rules are the contract:

1. The height follows the content. A page ends `pad` (20) under its last card, or `sp-12` under a bare line of text
   (Battery's footer and Controls' error line keep `pad`); Calendar reserves `FOOTER` 28 under its grid or last row,
   Audio ends 8 under its content, and Clipboard ends 32 under its cards. The cap is 378; beyond it the page scrolls or
   turns pages.
2. One owner. The side that places the content computes the height: a page laid out in Rust returns it, a page laid out
   in Slint exposes `page-height` on its bridge and Rust reads it after each push. Never write the same number on both
   sides.
3. Data grows, the user steers. Rows arriving may grow an open page and never shrink it (`FitHeight`); a list the user
   opens or folds resizes it at once. LocalSend follows its connection state both ways.
4. Cards fill their row. Up to three share a row; four or more split into two rows, the longer one first; every row
   spans the content width. Exceptions: AI usage, brightness and LocalSend keep four or more in one row (LocalSend
   beside the QR when it shows), and Clipboard's cards stay in one scrolling strip.
5. Two widths, 480 and 620.
6. Drop targets take the free space.
7. What is idle folds into one line under what is active.
8. Loading shows a compact layout; a placeholder taller than the content keeps its height for the visit (`FitHeight`).
9. An empty page is one deck row (`MEmpty`): a socket, a `title-lg` title, a `notch-text` hint and, when
   something can be done, one key.

The closed pill follows the same idea in width:

1. The pill hugs what it draws. The clock stays centred, so the longer side sets the width (`pill_layout::hug_width`);
   each painter measures its own content next to where it draws it. Never narrower than 120.
2. Changing figures reserve `100%`, or every digit as `8` (`pill_layout::stable`), so the width only moves when the
   digit count does.
3. Stretching content (the download bar, a voice transcript) keeps its fixed width from `PillContent::width_dip`.
   The sensors, AI and timer rows stay centred as a whole: their clock leads the row.
4. The Width setting adds to the content width; only the sensors row can shrink below it, by dropping readouts.

## Controls

Heights: `h-chip` 24, `h-seg` 28, `h-ctl` 32 (buttons, settings controls), `h-field` 36, `h-row` 40.
Console metrics: `key-depth` 2 (a key's lip and press travel), `cap-w` 12 × `cap-h` 18 (fader cap),
`meter` 6 (LED ladder height). Disabled keys are flush and unlit (`ink3`); other disabled controls use
`opacity: Midnight.disabled` (0.4). Motion: `dur-slow` 320ms with `ease-out`; most animation is
driven from Rust, so keep new Slint `animate` blocks on these two.

| Component | Notes |
|---|---|
| `MButton` | `kind`: 0 primary (solid accent key), 1 secondary (unlit key), 2 danger (lit red key), 3 ghost (hairline). `enabled`, `clicked()`. Space/Enter activate; focus ring `accent`. Disabled is flush and unlit. |
| `MChip` | filter/toggle pill, `h-chip`; `selected` uses accent wash, hover uses `s3`. |
| `MSegmented` | `labels`, `active`, `selected(int)`; `h-seg`. |
| `MToggle` | 34×20 switch, `on`, `toggled()`; lit accent gradient on, white gradient knob. |
| `MSlider` | 4px track with the 12×18 `MCap` fader cap; `value`, `changed(float)`. |
| `MProgress` | 4px track; `value` 0..1, `fill`; `animated` follows a reading. |
| `MField` | `h-field` text display on `well`; border `edge` → `accent` focused → `danger` error. |
| `MCard` | the deck: `deck-lit` top edge into `s1`, radius `notch-card-radius`; `edge`/`edged` for the outlined style; children. |
| `MEmpty` | empty page as one deck row: `icon` (256 canvas path), `title`, `hint`, optional `action` key (kind 0), `acted()`. Socket, text block and right-aligned key share one centre line. |
| `MKeyFace` | drawing-only physical key: `tone` (1 accent, 2 danger), `level` (0 unlit, 1 lit from inside, 2 solid), `hot`, `down`, `enabled`, `focused`, `halo`, `radius`; children sink with the face; `ink` out. |
| `MKey` | interactive key: `MKeyFace` plus Space/Enter; `label`, `tone`, `level`, `halo`, `enabled`, `latched`, `radius`, `clicked()`; `latched` stays down and ignores clicks; `ink` and `has-hover` out. |
| `MMeter` | LED ladder, `meter` high: `value` 0..1 (below 0 is no reading), `fill`, `grow`, `animated`; cells light left to right. |
| `MCap` | fader cap, 12×18: white gradient with centre line, `swell` scales 1.18, light border. |
| `MLamp` | status light, 6×6: `hue`, `lit`; lit adds a static radial halo. |

Use a component before writing a new rectangle-with-TouchArea. A new control variant becomes an `M*`
component (or a `kind`), with its metrics taken from the tokens above.

## Verifying

1. `python rust/tools/ds_lint.py` → `0 violation(s)`.
2. `cargo build -p vnotch-app` (Slint compile).
3. Visual: render windows offscreen with `vnotch.exe --snapshot-window <window> … out.png` (settings pages,
   setup pages, notch views and pills, spotlight, tray, dialog, translation, changelog, capture) and compare
   against a build from before the change. A token migration must be pixel-identical.
