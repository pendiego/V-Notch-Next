"""Controls and Battery pages as native FigCraft layers (Page/controls, Page/battery, Page/battery-empty).

Geometry, colours, strings and glyphs follow rust/crates/vnotch-app/src/widgets/controls_page.rs,
widgets/battery_page.rs and notch_ui/pages/{controls,battery}.slint. Icon paths are read from the Rust sources at
import time so they cannot drift from the app. Page boxes: controls 600x332, battery 480x188 (DIPs, 1x); the nav row
occupies the top 34 DIPs and is left empty.
"""
import os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import frame, rect, ellipse, text, icon, check

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.normpath(os.path.join(HERE, "..", "..", "..", "..", "rust", "crates", "vnotch-app", "src"))

INK, DIM, FAINT = "#ffffff", "#ffffff99", "#ffffff66"
CARD, FIELD, ACCENT = "#121214", "#1c1c1e", "#8ea2ff"
TRACK, BAR_TRACK, TILE_FILL = "#ffffff22", "#ffffff1c", "#ffffff14"
GREEN, RED = "#30d158", "#ff3b30"
# The variable "Display" face draws a single weight in the CLI; Segoe UI has real bold faces.
BOLD_FONT = "Segoe UI"


def rs_const(file, name):
    """The string value of `pub const NAME: &str = "...";` in a Rust source file (line continuations joined)."""
    src = open(os.path.join(SRC, file), encoding="utf-8").read()
    m = re.search(r'pub const ' + name + r'\s*:\s*&str\s*=\s*((?:"(?:[^"\\]|\\.)*"\s*)+);', src, re.S)
    if not m:
        raise KeyError(f"{name} not found in {file}")
    body = "".join(re.findall(r'"((?:[^"\\]|\\.)*)"', m.group(1), re.S))
    return re.sub(r"\\\n\s*", "", body)


ICON = "icon_data.rs"
CTRL = "widgets/controls_glyphs.rs"
WIFI = rs_const(CTRL, "WIFI")
LOCK = rs_const(CTRL, "LOCK")
POWER = rs_const(CTRL, "POWER")
RESTART = rs_const(CTRL, "RESTART")
MOON = rs_const(CTRL, "MOON")
BLUETOOTH = rs_const(ICON, "BLUETOOTH")
DEV = {k: rs_const(ICON, "DEV_" + k) for k in ("MOUSE", "KEYBOARD", "HEADPHONES", "GAMEPAD", "PEN", "LAPTOP", "PHONE", "WATCH", "MIC", "BLUETOOTH")}
BAT = {k: rs_const(ICON, "BAT_" + k) for k in ("WARNING", "EMPTY", "LOW", "MEDIUM", "HIGH", "FULL", "CHARGING")}



def fit_icon(name, path, cx, cy, side, color):
    """A glyph fitted uniformly (by its path bounds) into a side x side box centred on (cx, cy), as the app's `icon` does."""
    from svgpathtools import parse_path
    x0, x1, y0, y1 = parse_path(path).bbox()
    k = side / max(x1 - x0, y1 - y0)
    w, h = (x1 - x0) * k, (y1 - y0) * k
    return icon(name, path, cx - w / 2, cy - h / 2, w, color) | {"height": h, "width": w}

def canvas_icon(name, path, x, y, side, color):
    """A 256-unit canvas glyph: the path's bounds would shrink it, so two zero-length subpaths pin the canvas corners."""
    return icon(name, path + " M0 0L0 0M256 256L256 256", x, y, side, color)


# Approximate Segoe UI Bold advances in em, used to place text that follows other text.
_EM = {"%": 0.9, " ": 0.27, "·": 0.3, "—": 1.0, "T": 0.6, "C": 0.65, "P": 0.62, "h": 0.6, "i": 0.3, "l": 0.3,
       "o": 0.6, "w": 0.85, "n": 0.6, "k": 0.55, "e": 0.56, "y": 0.55, "a": 0.55, "r": 0.4, "g": 0.6, "s": 0.45,
       "M": 0.9, "W": 0.95, "I": 0.3, "B": 0.65, "F": 0.55, "S": 0.6, "L": 0.5, "D": 0.7, "R": 0.65, "N": 0.75,
       "O": 0.75, "E": 0.55, "A": 0.7, "G": 0.75, "K": 0.65, "u": 0.6, "d": 0.6, "b": 0.6, "p": 0.6, "t": 0.4, "m": 0.9}


def text_width(s, size):
    return sum(_EM.get(c, 0.58 if c.isdigit() else 0.55) for c in s) * size


def label(t, x, cy, size, color, w, align="LEFT", name=None):
    """One line of bold text whose vertical centre is `cy`; `x` is the left edge, or the right edge for RIGHT."""
    left = x - w if align == "RIGHT" else x
    node = text(t, left, cy - 10, size=size, color=color, weight=700, w=w, name=name or t[:24],
                textAlign=align.lower(), textAlignVertical="middle")
    node["props"]["fontFamily"] = BOLD_FONT
    node["height"] = 20
    return node


# ---------------------------------------------------------------- Page/controls (600 x 332)

TILE_W, TILE_H, TILE_TOP = 130.5, 92, 40
TILE_LEFTS = [24, 164.5, 305, 445.5]
BUTTON_TOP, BUTTON_H = 256, 40
COLUMN_LEFTS = [24, 165, 306, 447]
COLUMN_W = 129


def list_button():
    """Three short lines on a disc at the tile's top right (22 DIP), unopened."""
    kids = [ellipse("Disc", 0, 0, 22, 22, FIELD)]
    for k, off in enumerate((-4, 0, 4)):
        kids.append(rect(f"Line/{k}", 6, 11 + off - 0.75, 10, 1.5, DIM, 0.75))
    return frame("ListButton", TILE_W - 36, 14, 22, 22, children=kids, clip=False)


def tile(i, title, glyph=None, list_btn=False, gauge=False):
    kids = [rect("Card", 0, 0, TILE_W, TILE_H, CARD, 20),
            ellipse("Disc", 14, 12, 30, 30, FIELD)]
    if gauge:
        kids += [rect("Gauge/Body", 20.5, 22.5, 15, 9, INK, 2),
                 rect("Gauge/Level", 22.5, 24.5, 8.8, 5, ACCENT, 1),
                 rect("Gauge/Terminal", 35.5, 25, 1.5, 4, INK, 0.5)]
    else:
        kids.append(fit_icon("Glyph", glyph, 29, 27, 16, DIM))
    kids += [label(title, 14, 56, 12, INK, TILE_W - 28, name="Title"),
             label("Unknown", 14, 73, 11, DIM, TILE_W - 28, name="State")]
    if list_btn:
        kids.append(list_button())
    return frame(f"Tile/{title}", TILE_LEFTS[i], TILE_TOP, TILE_W, TILE_H, children=kids, clip=False)


def stat(i, name, value, detail=None):
    """A system column: name, value, bar (CPU/memory/GPU) or a second line (network, which has no bar)."""
    kids = [label(name, 0, 6, 11, DIM, COLUMN_W, name="Name"),
            label(value, 0, 21, 13, INK, COLUMN_W, name="Value")]
    if detail is None:
        kids.append(rect("Bar/Track", 0, 34, COLUMN_W, 4, TRACK, 2))
    else:
        kids.append(label(detail, 0, 36, 11, DIM, COLUMN_W, name="Detail"))
    return frame(f"Stat/{name}", COLUMN_LEFTS[i], 146, COLUMN_W, 40, children=kids, clip=False)


def power(i, caption, path):
    kids = [rect("Card", 0, 0, TILE_W, BUTTON_H, CARD, 14),
            fit_icon("Glyph", path, 20, 20, 16, INK),
            label(caption, 38, 20, 12, INK, TILE_W - 48, name="Label")]
    return frame(f"Button/{caption}", TILE_LEFTS[i], BUTTON_TOP, TILE_W, BUTTON_H, children=kids, clip=False)


def build_controls():
    kids = [
        tile(0, "Wi-Fi", WIFI, list_btn=True),
        tile(1, "Bluetooth", BLUETOOTH, list_btn=True),
        tile(2, "Dark theme", MOON),
        tile(3, "Battery", gauge=True),
        stat(0, "CPU", "0%"),
        stat(1, "Memory", "0%"),
        stat(2, "GPU", "0%"),
        stat(3, "Network", "↓ 0 B/s", detail="↑ 0 B/s"),
        label("No external display answers DDC/CI", 24, 210, 11, DIM, 552, name="Note/NoDisplay"),
        power(0, "Lock", LOCK),
        power(1, "Sleep", MOON),
        power(2, "Restart", RESTART),
        power(3, "Shut down", POWER),
    ]
    return frame("Page/controls", 0, 0, 600, 332, fill="none", children=kids)


# ---------------------------------------------------------------- Page/battery (480 x 188)

ROW_LEFTS = [24, 248]
ROW_TOPS = [38, 84, 130]
DEVICE_KINDS = [  # keys as in battery_page.rs KINDS, first match wins
    (("mouse", "mice", "rato", "signature m", "mx master", "mx anywhere", "pebble"), DEV["MOUSE"]),
    (("keyboard", "teclado", "keypad"), DEV["KEYBOARD"]),
    (("headset", "headphone", "earbud", "buds", "airpods", "fone", "wh-1000", "wf-1000"), DEV["HEADPHONES"]),
    (("gamepad", "controller", "controle", "xbox", "dualsense", "dualshock", "joy-con"), DEV["GAMEPAD"]),
    (("stylus", "pencil", "caneta"), DEV["PEN"]),
    (("watch",), DEV["WATCH"]),
    (("microphone",), DEV["MIC"]),
    (("phone", "galaxy", "pixel"), DEV["PHONE"]),
]


def device_icon(name, is_pc):
    if is_pc:
        return DEV["LAPTOP"]
    low = name.lower()
    if "pen" in low.split():
        return DEV["PEN"]
    for keys, path in DEVICE_KINDS:
        if any(k in low for k in keys):
            return path
    return DEV["BLUETOOTH"]


def level_icon(pct, charging):
    if charging:
        return BAT["CHARGING"]
    for limit, key in ((10, "EMPTY"), (35, "LOW"), (65, "MEDIUM"), (90, "HIGH")):
        if pct <= limit:
            return BAT[key]
    return BAT["FULL"]


def battery_row(name, pct, charging=False, is_pc=False):
    """One device row in a 208 DIP column: tile, name, state word, level glyph, percentage and bar (row origin = top-left)."""
    if charging:
        state, status_ink = "Charging", GREEN
    elif pct <= 20:
        state, status_ink = "Low", RED
    else:
        state, status_ink = None, None
    name_ink = INK if is_pc else DIM
    pct_text = f"{pct}%"
    pct_w = text_width(pct_text, 13)
    glyph_cx = 208 - pct_w - 13  # 5 DIP gap plus half the 16 DIP level glyph
    name_w = min(text_width(name, 13), 80)
    kids = [
        ellipse("Tile", 0, -1, 30, 30, TILE_FILL),
        canvas_icon("Tile/Glyph", device_icon(name, is_pc), 6.5, 5.5, 17, status_ink or name_ink),
        label(name, 40, 8, 13, name_ink, 80, name="Name"),
        label(pct_text, 208, 8, 13, status_ink or INK, 60, align="RIGHT", name="Percent"),
        canvas_icon("Level", level_icon(pct, charging), glyph_cx - 8, 0, 16, status_ink or DIM),
    ]
    if state:
        state_x = 40 + name_w + 8
        if state_x + text_width(state, 11) + 8 <= glyph_cx - 8:
            kids.append(label(state, state_x, 8, 11, status_ink, 80, name="State"))
    kids += [rect("Bar/Track", 40, 22, 168, 6, BAR_TRACK, 3),
             rect("Bar/Fill", 40, 22, 168 * pct / 100, 6, status_ink or INK, 3)]
    return kids


def build_battery():
    # The six rows of the first page (battery_page.rs sample_rows), two columns of three.
    rows = [
        ("This PC", 64, True, True),
        ("Mouse", 15, False, False),
        ("Keyboard", 25, False, False),
        ("Headset", 35, False, False),
        ("Earbuds", 45, False, False),
        ("Gamepad", 55, False, False),
    ]
    kids = []
    for i, (name, pct, charging, is_pc) in enumerate(rows):
        col, slot = divmod(i, 3)
        kids.append(frame(f"Row/{name}", ROW_LEFTS[col], ROW_TOPS[slot], 208, 28,
                          children=battery_row(name, pct, charging, is_pc), clip=False))
    kids.append(label("1/2", 456, 178, 11, DIM, 100, align="RIGHT", name="Mark"))
    return frame("Page/battery", 0, 0, 480, 188, fill="none", children=kids)


def build_battery_empty():
    kids = [
        canvas_icon("Icon/NoDevices", BAT["WARNING"], 225, 65, 30, FAINT),
        label("No battery devices found", 0, 114, 13, DIM, 480, align="CENTER", name="Message"),
    ]
    return frame("Page/battery-empty", 0, 0, 480, 188, fill="none", children=kids)


PARTS = {
    "Page/controls": build_controls,
    "Page/battery": build_battery,
    "Page/battery-empty": build_battery_empty,
}

if __name__ == "__main__":
    for key, build in PARTS.items():
        check(build(), out=f"out_{key.split('/')[1]}.png")
