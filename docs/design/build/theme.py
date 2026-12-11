"""Design system of the redesigned notch ("Midnight"): tokens and small native-layer builders shared by every part.
Import with `from theme import *` after `from fcbuild import *`.

Principles
- The notch itself stays pure black (#000): it must melt into the hardware notch and the screen edge.
- Everything inside is a quiet layer on that black: three surface steps, one hairline, three ink steps.
- ONE accent (azure) means "active / selected / progress". Green, amber and red mean state only (ok, warning, danger).
- A 4 DIP grid. Radii come from a short scale. Text uses the 5-step type scale below; nothing else.
- Page content sits 20 DIPs from the left/right edges and starts 44 DIPs below the screen edge (under the nav row).
"""
from fcbuild import frame, rect, ellipse, text, icon, line, BLACK, WHITE

# ---- colour -----------------------------------------------------------------------------------------------------------
NOTCH = BLACK
S1, S2, S3 = "#13141a", "#1c1e26", "#272a35"          # card, raised/field, hover/selected surfaces
HAIR, HAIR_STRONG = "#ffffff12", "#ffffff24"           # 1 DIP outlines
INK, INK2, INK3 = "#f4f5f8", "#ffffffa6", "#ffffff5c"  # primary, secondary, tertiary/disabled text and glyphs
TRACK = "#ffffff1f"                                    # slider / progress track
ACCENT, ACCENT_SOFT, ACCENT_INK, ON_ACCENT = "#6b9bff", "#6b9bff2e", "#a9c4ff", "#050a18"
OK, OK_SOFT = "#34d399", "#34d3992e"
WARN, WARN_SOFT = "#ffb224", "#ffb2242e"
DANGER, DANGER_SOFT = "#ff5f57", "#ff5f572e"

# ---- regular windows (settings, setup, what's new, spotlight, translation): not notch-black, one step lighter so they read as windows
WIN_BG, WIN_SIDEBAR, WIN_TITLE = "#0d0e12", "#111218", "#0d0e12"

# ---- radii, spacing ---------------------------------------------------------------------------------------------------
R_XS, R_SM, R_MD, R_LG, R_PILL = 6, 10, 14, 18, 999
PAD = 20          # page side padding
TOP = 44          # first content y inside an expanded page (below the 36 DIP nav row)
GRID = 4

# ---- type scale (size, bold). Bold is the real "Segoe UI" bold face; the variable Display face has no weights in FigCraft
SANS = "Segoe UI"
TYPE = {"display": (40, True), "heading": (24, True), "title": (15, True), "body": (12.5, False), "label": (11.5, True), "caption": (10.5, False)}


def tx(t, x, y, role="body", color=INK, w=None, name=None, align=None, **props):
    """Text in a scale role (display/title/body/label/caption); x, y = top-left. Optional w wraps, align = LEFT|CENTER|RIGHT."""
    size, bold = TYPE[role]
    if align: props["textAlign"] = align
    return text(t, x, y, size, color, 700 if bold else 400, w=w, name=name or f"Role/{role}", fontFamily=SANS, **props)


def _mid(t, w, h, size, color, weight, name="Label"):
    """Text centred in a w x h box (the text node gets the box height, vertical align middle)."""
    # the CLI ignores textAlignVertical on auto-height text: centre by the Segoe UI line height (1.33 em) instead
    return text(t, 0, round((h - size * 1.33) / 2, 1), size, color, weight, w=w, name=name, fontFamily=SANS, textAlign="CENTER")


def card(name, x, y, w, h, fill=S1, radius=R_MD, stroke=None, children=None):
    """A surface. Cards never nest more than once; separation inside a card is spacing or a hairline, not another card."""
    return frame(name, x, y, w, h, fill=fill, radius=radius, stroke=stroke, clip=False, children=children or [])


def button(label, x, y, w, h=32, kind="secondary", name=None):
    """kind: primary (accent fill), secondary (S2), danger (soft red), ghost (outline only)."""
    fill, ink, stroke = {"primary": (ACCENT, ON_ACCENT, None), "secondary": (S2, INK, None), "danger": (DANGER_SOFT, DANGER, None),
                         "ghost": (None, INK, HAIR_STRONG)}[kind]
    return frame(name or f"Button/{label}", x, y, w, h, fill=fill, radius=min(R_MD, h / 2), stroke=stroke, clip=False,
                 children=[_mid(label, w, h, 12, ink, 700)])


def chip(label, x, y, w, selected=False, h=24, name=None):
    ink = ACCENT_INK if selected else INK2
    return frame(name or f"Chip/{label}", x, y, w, h, fill=ACCENT_SOFT if selected else S2, radius=R_PILL, clip=False,
                 children=[_mid(label, w, h, 11, ink, 700 if selected else 400)])


def slider(x, y, w, value, name="Slider", thumb=14):
    """value 0..1. Track 4 DIP, accent fill, white thumb. y = vertical centre of the track."""
    fw = max(thumb / 2, w * value)
    return frame(name, x, y - thumb / 2, w, thumb, clip=False, children=[
        rect("Track", 0, thumb / 2 - 2, w, 4, TRACK, 2), rect("Fill", 0, thumb / 2 - 2, fw, 4, ACCENT, 2),
        ellipse("Thumb", fw - thumb / 2, 0, thumb, thumb, WHITE)])


def progress(x, y, w, value, color=ACCENT, h=4, name="Progress"):
    return frame(name, x, y, w, h, clip=False, children=[rect("Track", 0, 0, w, h, TRACK, h / 2), rect("Fill", 0, 0, max(h, w * value), h, color, h / 2)])


def toggle(x, y, on=False, name="Toggle"):
    """34 x 20 switch."""
    return frame(name, x, y, 34, 20, clip=False, children=[
        rect("Track", 0, 0, 34, 20, ACCENT if on else TRACK, 10), ellipse("Knob", 16 if on else 2, 2, 16, 16, WHITE)])


def segmented(labels, x, y, w, active=0, h=28, name="Segmented"):
    """Equal-width segments on an S2 rail; the active one is a raised S3 pill."""
    sw = (w - 4) / len(labels)
    kids = [rect("Rail", 0, 0, w, h, S2, h / 2)]
    for i, l in enumerate(labels):
        if i == active: kids.append(rect("Active", 2 + i * sw, 2, sw, h - 4, S3, (h - 4) / 2))
        lab = _mid(l, sw, h - 4, 11, INK if i == active else INK2, 700 if i == active else 400); lab["x"], lab["y"] = 2 + i * sw, 2; kids.append(lab)
    return frame(name, x, y, w, h, clip=False, children=kids)


def divider(x, y, w, name="Divider"):
    return rect(name, x, y, w, 1, HAIR)


def status_dot(x, y, color, size=6, name="Dot"):
    return ellipse(name, x, y, size, size, color)
