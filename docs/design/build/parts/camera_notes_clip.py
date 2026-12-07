"""Camera, Notes and Clipboard (secondary) pages for the native FigCraft notch board.

Geometry and text come from ui/notch/pages/{camera,notes,clipboard}.slint, clipboard/strip.slint and the 16-unit glyphs
in src/tray_icon_data.rs (read at build time, so they cannot drift). Page boxes: camera 520x328, notes and clipboard
620x302. Widths for centred or right-aligned labels are measured with Segoe UI (the window font's metrics).
"""
import os, random, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *
from fcbuild import _n
from PIL import ImageFont

APP = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "..", "rust", "crates", "vnotch-app"))

def _src(rel):
    return open(os.path.join(APP, rel), encoding="utf-8").read()

TRAY = _src("src/tray_icon_data.rs")
CAMERA_PATH = re.search(r'commands: "(M256,208[^"]*)"', _src("ui/notch/pages/camera.slint")).group(1)

def tray(name):
    return re.search(rf'pub const {name}: &str = "([^"]*)";', TRAY).group(1)

# Colours (literal values of the .slint files).
GOLD, ACCENT, CYAN, GREEN = "#f5c84b", "#8ea2ff", "#5cd6ff", "#6be08c"
TEXT_TINT = "#ffffffd0"
INK, DIM, FAINT, FIELD, WELL = "#ffffff", "#ffffff99", "#ffffff66", "#1c1c1e", "#121214"
DUST_TINTS = [(255, 255, 255), (220, 230, 242), (184, 200, 220)]

_FONTS = {}

def tw(s, size, bold=True):
    """Advance width of `s` in DIPs."""
    key = (size, bold)
    if key not in _FONTS:
        _FONTS[key] = ImageFont.truetype("C:/Windows/Fonts/" + ("segoeuib.ttf" if bold else "segoeui.ttf"), size)
    return _FONTS[key].getlength(s)

def elide(s, w, size, bold=True):
    w *= 1.06  # Segoe UI Variable is a little narrower than the Segoe UI metrics
    if tw(s, size, bold) <= w:
        return s
    while s and tw(s + "…", size, bold) > w:
        s = s[:-1]
    return s + "…"

def wrap(s, w, size, bold=True):
    lines, cur = [], ""
    for word in s.split(" "):
        cand = word if not cur else cur + " " + word
        if not cur or tw(cand, size, bold) <= w:
            cur = cand
        else:
            lines.append(cur)
            cur = word
    return lines + [cur]

def T(t, x, y, w, h, size, color, weight=700, align="left", name=None):
    """A text box of w x h; the text is centred vertically in it."""
    return _n("text", name or t[:24], dict(fontSize=size, fontWeight=weight, fontFamily=("Segoe UI" if weight >= 600 else FONT), fill=color, textAlign=align,
              textAlignVertical="middle", textAutoResize="none"), None, text=t, x=x, y=y, width=w, height=h)

def glyph(name, d, x, y, w, h, color, vw=16, vh=16):
    """A path drawn into a vw x vh box. FigCraft stretches a path over its own bounds, so two specks at the box corners
    keep the whole box (the glyph is not stretched to its ink)."""
    d = re.sub(r"^F[01] ", "", d)
    return _n("vector", name, dict(fill=color), None, path=f"{d} M0,0 l0.001,0 l0,0.001 Z M{vw},{vh} l0.001,0 l0,0.001 Z",
              x=x, y=y, width=w, height=h)

# ---------------------------------------------------------------- Camera

def build_camera():
    well = rect("Well", 16, 36, 488, 276, WELL, radius=22)
    # The 480 x 432 camera glyph fitted into 28 DIPs wide, centred on the well and nudged up by 2 DIPs.
    icon = glyph("Glyph/Camera", CAMERA_PATH, 246, 159.4, 28, 25.2, "#555555", vw=480, vh=432)
    return frame("Page/camera", 0, 0, 520, 328, fill=None, children=[well, icon])

# ---------------------------------------------------------------- Notes

def build_notes():
    kids = [
        # Search row: the field, then the new-note plus.
        rect("Search/Field", 16, 34, 172, 24, FIELD, radius=12),
        T("Search notes", 24, 34, 156, 24, 11.5, FAINT, 400, name="Search/Hint"),
        rect("New note/Plus", 192, 34, 22, 24, FIELD, radius=12),
        T("+", 192, 34, 22, 24, 15, INK, 700, "center", "New note/Label"),
        # Reminder entry and its button.
        rect("Reminder/Field", 232, 34, 254, 24, FIELD, radius=12),
        T(elide("Remind me to … at 15:00, in 10 minutes, tomorrow 9am", 238, 11.5, bold=False), 240, 34, 238, 24, 11.5,
          FAINT, 400, name="Reminder/Hint"),
        rect("Reminder/Button", 494, 34, 110, 24, FIELD, radius=12),
        T("Remind", 494, 34, 110, 24, 11, INK, 700, "center", "Reminder/Label"),
    ]
    # Folder chips: All and General, then the new-folder plus.
    x = 16.0
    for label in ("All", "General"):
        w = tw(label, 10.5) + 16
        kids.append(frame(f"Folder/{label}", x, 64, w, 20, fill=FIELD, radius=10, clip=False, children=[
            T(label, 0, 0, w, 20, 10.5, INK, 700, "center", "Label")]))
        x += w + 4
    kids += [
        rect("Folder/New", 192, 64, 22, 20, FIELD, radius=10),
        T("+", 192, 64, 22, 20, 13, INK, 700, "center", "Folder/New/Label"),
        # The list is empty: its message sits where the first row would be.
        T("No notes yet. Press + to start one.", 16, 92, 198, 40, 11, FAINT, 400, "center", "List/Empty"),
        # The editor has no note selected.
        T("Select a note or create one.", 232, 62, 372, 200, 12, FAINT, 400, "center", "Editor/Empty"),
    ]
    return frame("Page/notes", 0, 0, 620, 302, fill=None, children=kids)

# ---------------------------------------------------------------- Clipboard cards

def _rr(w, h, r):
    return (f"M{r},0 H{w - r} A{r},{r} 0 0 1 {w},{r} V{h - r} A{r},{r} 0 0 1 {w - r},{h} H{r} "
            f"A{r},{r} 0 0 1 0,{h - r} V{r} A{r},{r} 0 0 1 {r},0 Z")

def _halo(tint_rgb):
    """Three translucent discs behind a card's symbol (alpha 0.047, 0.078, 0.125 of the tint)."""
    return [ellipse(f"Halo/{r}", 68 - r, 52 - r, 2 * r, 2 * r, tint_rgb + a) for r, a in ((36, "0c"), (30, "14"), (24, "20"))]

def _symbol(tint, sym, halo_rgb):
    return _halo(halo_rgb) + [glyph("Symbol", tray(sym), 48, 32, 40, 40, tint)]

def _card(name, x, y, body, label, sub, over=()):
    """One 136 x 144 tile: the body, the particles over it, the name and the source line."""
    return frame(name, x, y, 136, 144, clip=False, children=list(body) + list(over) + [
        T(elide(label, 124, 12.5), 6, 100, 124, 20, 12.5, INK, 700, "center", "Label"),
        T(sub, 6, 118, 124, 20, 11, DIM, 700, "center", "Subtitle"),
    ])

def card_text(name="Part/ClipCard/Text", x=0, y=0, label="Meeting notes: ship the clipboard tray on Friday", sub="Notepad · Just now"):
    return _card(name, x, y, _symbol(TEXT_TINT, "TEXT", "#ffffff"), label, sub)

def card_link(name="Part/ClipCard/Link", x=0, y=0, label="https://github.com/pendiego/V-Notch-Next", sub="Edge · Just now"):
    return _card(name, x, y, _symbol(CYAN, "LINKS", CYAN), label, sub)

def card_code(name="Part/ClipCard/Code", x=0, y=0, label="fn main() {", sub="VS Code · Just now"):
    return _card(name, x, y, _symbol(GREEN, "CODE", GREEN), label, sub)

def card_color(name="Part/ClipCard/Color", x=0, y=0, label="#8EA2FF", sub="Figma · Just now"):
    body = _halo(ACCENT) + [ellipse("Swatch", 46, 30, 44, 44, ACCENT)]
    return _card(name, x, y, body, label, sub)

def _dust(seed=11, n=150):
    """The concealed card's particles over its 88 DIP stage (24..112 x 8..96): dense along the three text rows of the
    hidden body, sparse around them. Deterministic, so the board does not change between builds."""
    rnd, out = random.Random(seed), []
    rows = (40.4, 49.5, 58.6)
    for i in range(n):
        if rnd.random() < 0.65:
            x = rnd.uniform(54, 82)
            y = rnd.choice(rows) + rnd.gauss(0, 1.6)
        else:
            x, y = rnd.uniform(24, 112), rnd.uniform(8, 96)
        x, y = min(max(x, 24), 112), min(max(y, 8), 96)
        r = rnd.uniform(0.45, 1.0)
        cr, cg, cb = DUST_TINTS[rnd.randrange(len(DUST_TINTS))]
        a = int(rnd.uniform(0.25, 0.9) * 255)
        out.append(ellipse(f"Dust/{i}", x - r, y - r, 2 * r, 2 * r, f"#{cr:02x}{cg:02x}{cb:02x}{a:02x}"))
    return out

def card_sensitive(name="Part/ClipCard/Sensitive", x=0, y=0, sub="1Password · Just now"):
    # Concealed: the body is faded to 20 % (the blur of a hidden card), the particles and the dots label are not.
    body = [frame("Body", 0, 0, 136, 144, fill=None, clip=False, opacity=0.2,
                  children=_symbol(TEXT_TINT, "TEXT", "#ffffff"))]
    return _card(name, x, y, body, "•" * 8, sub, over=_dust())

def drop_slot(name="Part/ClipCard/DropSlot", x=0, y=0):
    """The dashed 'Drop files on the notch' tile: 1.5 DIP dashes (5 on, 4 off), stroked inside its 136 x 144 box."""
    lines = wrap("Drop files on the notch", 116, 11.5)
    lh = 15.3
    top = 94 + (36 - len(lines) * lh) / 2
    kids = [
        _n("vector", "Outline", dict(fill="none", stroke="#ffffff75", strokeWeight=1.5, dashes=[7.5, 6]), None,
           path=_rr(134.5, 142.5, 16), x=0.75, y=0.75, width=134.5, height=142.5),
        glyph("Plus", tray("ADD"), 55, 45, 26, 26, GOLD),
    ] + [T(s, 10, top + i * lh, 116, lh, 11.5, DIM, 700, "center", "Hint") for i, s in enumerate(lines)]
    return frame(name, x, y, 136, 144, fill=None, clip=False, children=kids)

# ---------------------------------------------------------------- Clipboard page

def _header(count):
    kids = [glyph(f"Header/{n}", tray(d), cx - 8, 6.3, 16, 16, DIM)
            for cx, d, n in ((491, "ADD", "Add label"), (523, "SELECT_ALL", "Select all"), (555, "DELETE", "Delete or empty"))]
    kids.append(glyph("Search/Icon", tray("SEARCH"), 295.5, 39.5, 13, 13, DIM))
    kids.append(T("Search history", 316, 36, 104, 20, 12.5, DIM, 400, name="Search/Hint"))
    title_w = tw("CLIPBOARD", 12)
    kids.append(T("CLIPBOARD", 10.4, 36, title_w + 4, 20, 12, GOLD, name="Title"))
    kids.append(T(f"{count} ITEMS", 10.4 + title_w + 10, 36, tw(f"{count} ITEMS", 11) + 4, 20, 11, DIM, name="Count"))
    clear_w = tw("CLEAR", 12)
    kids.append(T("CLEAR", 609.6 - clear_w, 36, clear_w + 4, 20, 12, GOLD, name="Clear"))
    return kids

def _chips(counts):
    kids, x = [], 10.4
    for (label, icon), count in zip((("All", "ALL"), ("Pinned", "PIN"), ("Links", "LINKS"), ("Text", "TEXT"),
                                     ("Code", "CODE"), ("Images", "IMAGES"), ("Colors", "COLORS")), counts):
        sel = label == "All"
        lw, cw = tw(label, 12), tw(str(count), 12)
        w = 11 + 12 + 6 + lw + 5 + cw + 11
        kids_chip = [
            glyph("Icon", tray(icon), 11, 4, 12, 12, INK if sel else DIM),
            T(label, 29, 0, lw + 4, 20, 12, INK if sel else DIM, name="Label"),
            T(str(count), 29 + lw + 5, 0, cw + 4, 20, 12, ACCENT if sel else FAINT, name="Count"),
        ]
        if sel:
            kids_chip.append(rect("Underline", 11, 18, w - 22, 2, ACCENT, radius=1))
        kids.append(frame(f"Chip/{label}", x, 62, w, 20, fill=None, clip=False, children=kids_chip))
        x += w + 7
    return kids

def _strip(cards, drop_index, empty=False):
    """Cards at 150 DIP steps from x=11, the drop tile after the last one, and the message of an empty tray."""
    kids = []
    if empty:
        kids.append(drop_slot("Strip/DropSlot", 11, 100))
        kids.append(T("Copied items appear here.", 165, 100, 440, 144, 13, "#ffffffa4", 700, name="Strip/Empty"))
        return kids
    for i, c in enumerate(cards):
        kids.append(c(f"Card/{i}", 11 + 150 * i, 100))
    kids.append(drop_slot("Strip/DropSlot", 11 + 150 * drop_index, 100))
    return kids

def build_secondary(empty=False):
    if empty:
        counts = (0, 0, 0, 0, 0, 0, 0)
        strip = _strip([], 0, empty=True)
        count = 0
    else:
        counts = (6, 0, 1, 3, 0, 1, 1)
        strip = _strip([card_sensitive, lambda n, x, y: card_text(n, x, y),
                        lambda n, x, y: card_link(n, x, y, sub="Edge · Just now"),
                        lambda n, x, y: card_text(n, x, y, label="fn main() {", sub="Code · Just now"),
                        lambda n, x, y: card_color(n, x, y)], drop_index=5)
        count = 6
    return frame("Page/secondary" if not empty else "Page/secondary-empty", 0, 0, 620, 302, fill=None,
                 children=_header(count) + _chips(counts) + strip)

PARTS = {
    "Page/camera": build_camera,
    "Page/notes": build_notes,
    "Page/secondary": build_secondary,
    "Page/secondary-empty": lambda: build_secondary(empty=True),
    "Part/ClipCard/Text": card_text,
    "Part/ClipCard/Link": card_link,
    "Part/ClipCard/Code": card_code,
    "Part/ClipCard/Color": card_color,
    "Part/ClipCard/Sensitive": card_sensitive,
    "Part/ClipCard/DropSlot": drop_slot,
}

if __name__ == "__main__":
    for name, build_fn in PARTS.items():
        check(build_fn(), out=f"out_{name.replace('/', '_')}.png")
