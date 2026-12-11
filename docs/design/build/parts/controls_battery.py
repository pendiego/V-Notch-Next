"""Controls and Battery pages in the Midnight language: Page/controls (600x332), Page/battery (480x188), Page/battery-empty.

Strings come from Locales/en.json, glyph paths from rust/crates/vnotch-app/src (read at import, so they cannot drift).
Pages are transparent: shell.wrap draws the silhouette and the nav row. Content starts at TOP, under the nav row.
"""
import json, os, re, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
from fcbuild import *
from theme import *
from PIL import ImageFont

REPO = os.path.normpath(os.path.join(HERE, "..", "..", "..", ".."))
SRC = os.path.join(REPO, "rust", "crates", "vnotch-app", "src")
LOC = json.load(open(os.path.join(REPO, "Locales", "en.json"), encoding="utf-8"))
LOW_PERCENT = 20  # battery_page.rs


def loc(key):
    return LOC[key]


def rs_const(file, name):
    """The string value of `pub const NAME: &str = "...";` in a Rust source file (line continuations joined)."""
    src = open(os.path.join(SRC, file), encoding="utf-8").read()
    m = re.search(r'pub const ' + name + r'\s*:\s*&str\s*=\s*((?:"(?:[^"\\]|\\.)*"\s*)+);', src, re.S)
    if not m:
        raise KeyError(f"{name} not found in {file}")
    body = "".join(re.findall(r'"((?:[^"\\]|\\.)*)"', m.group(1), re.S))
    return re.sub(r"\\\n\s*", "", body)


ICON, CTRL = "icon_data.rs", "widgets/controls_glyphs.rs"
WIFI, LOCK, POWER, RESTART, MOON = (rs_const(CTRL, n) for n in ("WIFI", "LOCK", "POWER", "RESTART", "MOON"))
BLUETOOTH = rs_const(ICON, "BLUETOOTH")
DEV = {k: rs_const(ICON, "DEV_" + k) for k in ("MOUSE", "KEYBOARD", "HEADPHONES", "GAMEPAD", "PEN", "LAPTOP", "PHONE", "WATCH", "MIC", "BLUETOOTH")}
BAT = {k: rs_const(ICON, "BAT_" + k) for k in ("WARNING", "EMPTY", "LOW", "MEDIUM", "HIGH", "FULL", "CHARGING")}

_FONT = {True: "C:/Windows/Fonts/segoeuib.ttf", False: "C:/Windows/Fonts/segoeui.ttf"}


def tw(s, size, bold=True):
    """Width in DIPs of one line of Segoe UI at `size`, measured with the installed font (as shell.py does)."""
    return ImageFont.truetype(_FONT[bold], round(size * 10)).getlength(s) / 10


def canvas_icon(name, path, x, y, side, color, view=256):
    """A `view`-unit canvas glyph: two sub-pixel dots at the canvas corners pin the bounds to the whole canvas, as shell.py does."""
    return icon(name, f"M0,0 L0.01,0 M{view},{view} L{view + 0.01},{view} " + path, x, y, side, color)


def menu_button(x, y):
    """The list button that opens a network or device list: a 24 DIP S2 disc with three short lines."""
    kids = [ellipse("Disc", 0, 0, 24, 24, S2)] + [rect(f"Line/{k}", 7, 7.25 + 4 * k, 10, 1.5, INK2, 0.75) for k in range(3)]
    return frame("ListButton", x, y, 24, 24, children=kids, clip=False)


# ---------------------------------------------------------------- Page/controls (600 x 332)

COL_X = [PAD + i * 142 for i in range(4)]   # four 134-wide columns, 8 DIP gutters: 20, 162, 304, 446
TILE_W, TILE_H, TILE_TOP = 134, 112, TOP
STAT_TOP, ACTION_TOP, ACTION_H = 168, 268, 40


def quick_tile(i, title, glyph_path, state, on=False, list_btn=False, view=256):
    """A quick toggle: a round icon badge (accent when on), the title and its state, bottom-aligned in an S1 card."""
    kids = [ellipse("Badge", 16, 16, 32, 32, ACCENT if on else S2),
            canvas_icon("Badge/Glyph", glyph_path, 22, 22, 20, ON_ACCENT if on else INK2, view),
            tx(title, 16, 60, "title", INK, w=TILE_W - 32, name="Title"),
            tx(state, 16, 80, "body", ACCENT_INK if on else INK2, w=TILE_W - 32, name="State")]
    if list_btn:
        kids.append(menu_button(TILE_W - 16 - 24, 20))
    return card(f"Tile/{title}", COL_X[i], TILE_TOP, TILE_W, TILE_H, radius=R_LG, children=kids)


def gauge(i, name, value, share=0.0, detail=None):
    """A system column: name left, value right on one line, then a progress bar (or a second right-aligned line)."""
    kids = [tx(name, 0, 2, "body", INK2, w=TILE_W, name="Name"),
            tx(value, 0, 0, "title", INK, w=TILE_W, align="RIGHT", name="Value")]
    if detail is None:
        kids.append(progress(0, 24, TILE_W, share, name="Bar"))
    else:
        kids.append(tx(detail, 0, 25, "caption", INK2, w=TILE_W, align="RIGHT", name="Detail"))
    return frame(f"Gauge/{name}", COL_X[i], STAT_TOP, TILE_W, 40, children=kids, clip=False)


def action(i, key, glyph_path, kind):
    """A power action: a full-column button with its glyph left of a left-aligned label (danger reads in red)."""
    label_text = loc(key)
    b = button(label_text, COL_X[i], ACTION_TOP, TILE_W, ACTION_H, kind=kind, name=f"Action/{label_text}")
    lab = next(c for c in b["children"] if c["name"] == "Label")
    lab["props"]["textAlign"] = "LEFT"
    lab["x"], lab["width"] = 40, TILE_W - 52
    b["children"].insert(0, canvas_icon("Glyph", glyph_path, 14, 10, 20, DANGER if kind == "danger" else INK, view=24))
    return b


def build_controls():
    kids = [
        quick_tile(0, loc("controls.wifi"), WIFI, loc("controls.unknown"), list_btn=True, view=24),
        quick_tile(1, loc("controls.bluetooth"), BLUETOOTH, loc("controls.unknown"), list_btn=True, view=24),
        quick_tile(2, loc("controls.darkTheme"), MOON, loc("controls.unknown"), view=24),
        quick_tile(3, loc("controls.battery"), BAT["MEDIUM"], loc("controls.unknown")),
        gauge(0, loc("controls.cpu"), "0%"),
        gauge(1, loc("controls.memory"), "0%"),
        gauge(2, loc("controls.gpu"), "0%"),
        gauge(3, loc("controls.network"), "↓ 0 B/s", detail="↑ 0 B/s"),
        status_dot(PAD, 226, WARN, 6, name="Note/Dot"),
        tx(loc("controls.noDisplay"), PAD + 14, 222, "caption", INK2, w=540, name="Note"),
        action(0, "controls.lock", LOCK, "secondary"),
        action(1, "controls.sleep", MOON, "secondary"),
        action(2, "controls.restart", RESTART, "secondary"),
        action(3, "controls.shutdown", POWER, "danger"),
    ]
    return frame("Page/controls", 0, 0, 600, 332, fill="none", children=kids)


# ---------------------------------------------------------------- Page/battery (480 x 188)

ROW_W, ROW_H = 212, 34
ROW_X = [PAD, 248]                          # two 212-wide columns, 16 DIP gutter
ROW_Y = [TOP, TOP + 42, TOP + 84]           # three rows per column, 8 DIP gaps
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
    """One device row (origin top-left): badge, name, state word, level glyph, percentage and a level-coloured bar."""
    low = not charging and pct <= LOW_PERCENT
    state, ink = (loc("batteryHub.charging"), OK) if charging else (loc("batteryHub.low"), DANGER) if low else (None, None)
    bar = ink or ACCENT
    badge = OK_SOFT if charging else DANGER_SOFT if low else S2
    pct_text = f"{pct}%"
    glyph_x = ROW_W - tw(pct_text, 11.5) - 8 - 16
    kids = [
        ellipse("Badge", 0, 2, 28, 28, badge),
        canvas_icon("Badge/Glyph", device_icon(name, is_pc), 6, 8, 16, ink or (INK if is_pc else INK2)),
        tx(name, 38, 2, "body", INK if is_pc else INK2, name="Name"),
    ]
    state_x = 38 + tw(name, 12.5, bold=False) + 8
    if state and state_x + tw(state, 11.5) + 8 <= glyph_x:
        kids.append(tx(state, state_x, 3, "label", ink, name="State"))
    kids += [
        canvas_icon("Level", level_icon(pct, charging), glyph_x, 2, 16, ink or INK2),
        tx(pct_text, ROW_W - 60, 2, "label", ink or INK, w=60, align="RIGHT", name="Percent"),
        progress(38, 24, ROW_W - 38, pct / 100, color=bar, name="Bar"),
    ]
    return kids


def build_battery():
    # The six rows of the first page (battery_page.rs sample_rows), two columns of three.
    rows = [
        (loc("batteryHub.pc"), 64, True, True),
        ("Mouse", 15, False, False),
        ("Keyboard", 25, False, False),
        ("Headset", 35, False, False),
        ("Earbuds", 45, False, False),
        ("Gamepad", 55, False, False),
    ]
    kids = []
    for i, (name, pct, charging, is_pc) in enumerate(rows):
        col, slot = divmod(i, 3)
        kids.append(frame(f"Row/{name}", ROW_X[col], ROW_Y[slot], ROW_W, ROW_H,
                          children=battery_row(name, pct, charging, is_pc), clip=False))
    kids.append(tx("1/2", 360, 166, "caption", INK2, w=100, align="RIGHT", name="Mark"))
    return frame("Page/battery", 0, 0, 480, 188, fill="none", children=kids)


def build_battery_empty():
    # Centred block: a calm S1 disc with the warning battery, then the message (content area 44..180).
    kids = [
        ellipse("Disc", 208, 62, 64, 64, S1),
        canvas_icon("Icon/NoDevices", BAT["WARNING"], 224, 78, 32, INK3),
        tx(loc("batteryHub.empty"), 0, 142, "body", INK2, w=480, align="CENTER", name="Message"),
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
