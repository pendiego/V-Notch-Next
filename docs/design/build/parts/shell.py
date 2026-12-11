"""Notch shell: the black silhouette, the navigation row, the pin and the gear, around any page body.

`wrap(body, view, island=False)` is called by the assembler; page agents do not call it. Geometry and glyph paths come
from `ui/notch/shell.slint`, `src/widgets/shell.rs` and `src/icon_data.rs` (read at import, so they never drift)."""
import math, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *
from theme import ACCENT, ACCENT_SOFT, ACCENT_INK, INK2

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", ".."))
ICON_RS = os.path.join(ROOT, "rust", "crates", "vnotch-app", "src", "icon_data.rs")
ICONS = dict(re.findall(r'pub const (\w+): &str = "([^"]*)";', open(ICON_RS, encoding="utf-8").read()))

# Navigation geometry (`Nav` global in shell.slint) and status row (`widgets/shell.rs`).
NAV_LEFT, NAV_TOP, SLOT, GAP, PILL_GAP, PILL_PAD, ICON = 14.0, 0.3, 28.0, 1.0, 2.0, 10.0, 18.0
PITCH, RIGHT_RESERVE, LABEL_SIZE = SLOT + GAP, 40.0, 12.5
GEAR_RIGHT, PIN_RIGHT, PIN_RIGHT_TRAY, STATUS_TOP = 25.6, 81.2, 178.0, 14.3
RADIUS = 34.0                       # expanded bottom corner radius (`EXPANDED_RADIUS_DIP`)
EAR_W, EAR_H, EAR_Y = 17.0, 15.4545, 0.2727
FOLDED_W, FOLDED_H, FOLDED_R = 200.0, 32.0, 10.0
EXPANDED_W, EXPANDED_H = 489.0, 147.0

# Tab order (`NAV_TAB_KEYS`), view -> (index, English label from Locales/en.json, icon constant).
VIEWS = {
    "media": (0, "Media", "NAV_HOME"),
    "secondary": (1, "Clipboard tray", "NAV_TRAY"),
    "timer": (2, "Timer", "NAV_TIMER"),
    "audiomixer": (3, "Audio mixer", "NAV_AUDIO"),
    "camera": (4, "Camera", "NAV_CAMERA"),
    "aiusage": (5, "AI Subscriptions", "NAV_AI"),
    "controls": (6, "Controls", "NAV_CONTROLS"),
    "notes": (7, "Notes", "NAV_NOTES"),
    "battery": (8, "Battery", "NAV_BATTERY"),
}


def glyph(key):
    # The vector node fits its path's own bounds into its box; two sub-pixel dots at the canvas corners make the bounds
    # the 256 canvas, so every Phosphor glyph keeps its place and size as in Slint.
    return "M0,0 L0.01,0 M256,256 L256.01,256 " + ICONS[key]

ORDER = sorted(VIEWS, key=lambda v: VIEWS[v][0])


def _label_w(label):
    # Width of the 12.5px bold Segoe UI label, measured with the installed font ("Media" 36.8, as in page_media.png).
    from PIL import ImageFont
    return round(ImageFont.truetype("C:/Windows/Fonts/segoeuib.ttf", 125).getlength(label) / 10, 1)


def _glyph(name, view_or_const, x, y, color):
    key = VIEWS[view_or_const][2] if view_or_const in VIEWS else view_or_const
    return icon(name, glyph(key), x, y, ICON, color)


def _nav(active, width):
    """The tab strip: plain icon slots, the active one widened into a white pill with its label when it fits."""
    ai = ORDER.index(active)
    pill_w = SLOT + PILL_GAP + _label_w(VIEWS[active][1]) + PILL_PAD
    shown = NAV_LEFT + ai * PITCH + pill_w <= width - RIGHT_RESERVE
    extra = pill_w - SLOT if shown else 0.0
    nodes = []
    for i, v in enumerate(ORDER):
        left = NAV_LEFT + i * PITCH + (extra if i > ai else 0.0)
        if i == ai:
            nodes.append(rect("Tab/Active/Pill", left, NAV_TOP, SLOT + extra, SLOT, ACCENT_SOFT, radius=SLOT / 2))
            nodes.append(_glyph(f"Tab/{v}/Icon", v, left + SLOT / 2 - ICON / 2, NAV_TOP + SLOT / 2 - ICON / 2, ACCENT_INK))
            if shown:
                nodes.append(text(VIEWS[v][1], left + SLOT + PILL_GAP, 6.0, LABEL_SIZE, ACCENT_INK, 700, name="Tab/Active/Label", fontFamily="Segoe UI"))
        else:
            nodes.append(_glyph(f"Tab/{v}/Icon", v, left + SLOT / 2 - ICON / 2, NAV_TOP + SLOT / 2 - ICON / 2, INK2))
    return nodes


def _status(width, pin_right, pinned=False):
    """The pin and the settings gear; the pin is yellow while pinned."""
    pin = icon("Status/Pin", glyph("NAV_PIN_ON" if pinned else "NAV_PIN"), width - pin_right - ICON / 2,
               STATUS_TOP - ICON / 2, ICON, ACCENT if pinned else INK2)
    gear = icon("Status/Gear", glyph("NAV_SETTINGS"), width - GEAR_RIGHT - ICON / 2, STATUS_TOP - ICON / 2, ICON, INK2)
    return [pin, gear]


def _silhouette(w, h, island):
    if island:
        return rect("Shell/Silhouette", 0, 0, w, h, BLACK, radius=RADIUS)
    # The panel starts one radius above the screen edge: only its bottom corners show, the top is cut by the frame.
    return frame("Shell/Silhouette", 0, 0, w, h, clip=True, children=[
        rect("Shell/Body", 0, -RADIUS, w, h + RADIUS, BLACK, radius=RADIUS)])


def _ears(w, x0=0.0, y=EAR_Y):
    # Flares (`EAR_LEFT` / `EAR_RIGHT`, an 11x10 path fitted into 17x15.45 DIPs) joining the notch to the screen edge.
    def ear(name, x, key):
        return {"type": "vector", "name": name, "props": {"fill": BLACK}, "path": ICONS[key],
                "x": x, "y": y, "width": EAR_W, "height": EAR_H}
    return [ear("Shell/Ear/Left", x0 - EAR_W, "EAR_LEFT"), ear("Shell/Ear/Right", x0 + w, "EAR_RIGHT")]


def wrap(body, view, island=False):
    """A new frame the size of `body`: silhouette, flares, nav row, pin and gear, then the body's children."""
    w, h = body["width"], body["height"]
    pin_right = PIN_RIGHT_TRAY if view == "secondary" else PIN_RIGHT
    kids = [_silhouette(w, h, island)] + ([] if island else _ears(w)) + _nav(view, w) + _status(w, pin_right)
    kids += body.get("children", [])
    return frame(body["name"], 0, 0, w, h, fill=None, clip=False, children=kids)


def _expanded():
    n = wrap(frame("Page/media", 0, 0, EXPANDED_W, EXPANDED_H), "media")
    n["name"] = "Part/NotchExpanded"
    return n


def _nav_row():
    return frame("Part/NavRow", 0, 0, EXPANDED_W, 34, clip=False, children=_nav("media", EXPANDED_W))


def _tab_active():
    w = SLOT + PILL_GAP + _label_w("Media") + PILL_PAD
    kids = [rect("Pill", 0, 0, w, SLOT, ACCENT_SOFT, radius=SLOT / 2),
            _glyph("Icon/Home", "media", SLOT / 2 - ICON / 2, SLOT / 2 - ICON / 2, ACCENT_INK),
            text("Media", SLOT + PILL_GAP, 6.0, LABEL_SIZE, ACCENT_INK, 700, name="Label", fontFamily="Segoe UI")]
    return frame("Part/Tab/Active", 0, 0, w, SLOT, clip=False, children=kids)


def _tab_inactive():
    return frame("Part/Tab/Inactive", 0, 0, SLOT, SLOT, clip=False, children=[
        _glyph("Icon/Tray", "secondary", SLOT / 2 - ICON / 2, SLOT / 2 - ICON / 2, INK2)])


def _pin_gear():
    return frame("Part/PinGear", 0, 0, EXPANDED_W, 34, clip=False, children=_status(EXPANDED_W, PIN_RIGHT))


def _liquid_points(w, top, bottom, r):
    """`PillEdge::outline_points` at scale 1, depth 1, no reach or ripple, sag amount 1 (src/gfx/pill.rs)."""
    wave = lambda x: 2.6 * -math.sin(math.tau / 76.0 * x - 0.37) * _smooth(min(x - r, w - r - x) / r)
    pts = [(0, top), (w, top)]
    pts += [(w - r + r * math.cos(math.pi / 2 * i / 10), bottom - r + r * math.sin(math.pi / 2 * i / 10)) for i in range(11)]
    x = w - r
    while x > r:
        x = max(x - 2.0, r)
        pts.append((x, bottom - wave(x)))
    pts += [(r + r * math.cos(math.pi / 2 + math.pi / 2 * i / 10), bottom - r + r * math.sin(math.pi / 2 + math.pi / 2 * i / 10)) for i in range(11)]
    return pts


def _smooth(t):
    t = min(max(t, 0.0), 1.0)
    return t * t * (3 - 2 * t)


def _folded():
    # The folded pill without content: the liquid silhouette (sag path of src/notch_ui/geometry.rs, starting one
    # radius above the screen edge and clipped there) with flares on both sides, centred in the 234-wide frame.
    pts = _liquid_points(FOLDED_W, -FOLDED_R, FOLDED_H, FOLDED_R)
    xs, ys = [p[0] for p in pts], [p[1] for p in pts]
    path = "M" + " L".join(f"{x - min(xs):.2f},{y - min(ys):.2f}" for x, y in pts) + " Z"
    h = FOLDED_H + 5
    vec = {"type": "vector", "name": "Shell/Pill", "props": {"fill": BLACK}, "path": path,
           "x": min(xs), "y": min(ys), "width": max(xs) - min(xs), "height": max(ys) - min(ys)}
    clip = frame("Shell/Silhouette", EAR_W, 0, FOLDED_W, h, clip=True, children=[vec])
    return frame("Part/NotchFolded", 0, 0, FOLDED_W + 2 * EAR_W, h, clip=False,
                 children=[clip] + _ears(FOLDED_W, x0=EAR_W))


def _island():
    # Island mode (settings "Dynamic Island mode"): a floating rounded body, no flares, detached from the screen edge.
    n = wrap(frame("Page/media", 0, 0, EXPANDED_W, EXPANDED_H), "media", island=True)
    n["name"] = "Part/NotchIsland"
    return n


def _island_folded():
    return frame("Part/NotchIslandFolded", 0, 0, FOLDED_W, FOLDED_H, clip=False, children=[
        rect("Shell/Silhouette", 0, 0, FOLDED_W, FOLDED_H, BLACK, radius=FOLDED_H / 2)])


PARTS = {
    "Part/NotchExpanded": _expanded,
    "Part/NotchIsland": _island,
    "Part/NotchIslandFolded": _island_folded,
    "Part/NavRow": _nav_row,
    "Part/Tab/Active": _tab_active,
    "Part/Tab/Inactive": _tab_inactive,
    "Part/PinGear": _pin_gear,
    "Part/NotchFolded": _folded,
}

if __name__ == "__main__":
    for name, build in PARTS.items():
        check(build(), out=f"out_{name.replace('/', '_')}.png")
    # Trivial 489x147 body, to compare with docs/design/assets/page_media.png (2x).
    check(wrap(frame("Page/media", 0, 0, EXPANDED_W, EXPANDED_H), "media"), out="out_wrap_media.png")
