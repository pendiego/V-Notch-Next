"""Camera, Notes and Clipboard (secondary) pages for the native FigCraft notch board, in the Midnight language.

Built only from `theme.py` tokens and builders. Glyph paths and strings come from the sources: the 16-unit tray glyphs in
src/tray_icon_data.rs, the camera path in ui/notch/pages/camera.slint and the strings in Locales/en.json. Page boxes:
camera 520x328, notes and clipboard 620x302. Content starts at TOP (44) under the nav row and keeps PAD (20) at the sides.
"""
import os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *
from fcbuild import _n
from theme import *
from PIL import ImageFont

APP = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "..", "rust", "crates", "vnotch-app"))

def _src(rel):
    return open(os.path.join(APP, rel), encoding="utf-8").read()

TRAY = _src("src/tray_icon_data.rs")
CAMERA_PATH = re.search(r'commands: "(M256,208[^"]*)"', _src("ui/notch/pages/camera.slint")).group(1)

def tray(name):
    return re.search(rf'pub const {name}: &str = "([^"]*)";', TRAY).group(1)

SAMPLE_ACCENT = "#8ea2ff"   # the colour of the sample Color clip (real clipboard data)

# ---------------------------------------------------------------- measuring and small builders

_FONTS = {}

def tw(s, size, bold=True):
    """Advance width of `s` in DIPs, with the Segoe UI metrics the window uses."""
    key = (size, bold)
    if key not in _FONTS:
        _FONTS[key] = ImageFont.truetype("C:/Windows/Fonts/" + ("segoeuib.ttf" if bold else "segoeui.ttf"), size)
    return _FONTS[key].getlength(s)

def role_w(s, role):
    size, bold = TYPE[role]
    return tw(s, size, bold)

def elide(s, w, size, bold=True):
    w *= 0.92  # the renderer sets text a little wider than these metrics: keep 8% spare so titles never wrap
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

def tmid(t, x, y, h, role, color, w, align=None, name=None):
    """A scale-role text box of w x h with its text centred vertically; align LEFT (default), CENTER or RIGHT."""
    n = tx(t, x, y, role, color, w=w, name=name, align=align)
    n["height"] = h
    n["props"].update(textAlignVertical="middle", textAutoResize="none")  # auto-height text ignores the box's vertical centre
    return n

def glyph(name, d, x, y, w, h, color, vw=16, vh=16):
    """A path drawn into a vw x vh box. FigCraft stretches a path over its own bounds, so two specks at the box corners
    keep the whole box (the glyph is not stretched to its ink)."""
    d = re.sub(r"^F[01] ", "", d)
    return _n("vector", name, dict(fill=color), None, path=f"{d} M0,0 l0.001,0 l0,0.001 Z M{vw},{vh} l0.001,0 l0,0.001 Z",
              x=x, y=y, width=w, height=h)

def field(name, x, y, w, h, icon_key, hint):
    """A search or entry field: S2 pill, optional 13 DIP glyph, hint text in INK3."""
    kids = []
    hx = 12
    if icon_key:
        kids.append(glyph("Icon", tray(icon_key), 11, (h - 13) / 2, 13, 13, INK3))
        hx = 30
    kids.append(tmid(elide(hint, w - hx - 10, 12.5, False), hx, 0, h, "body", INK3, w=w - hx - 10, name="Hint"))
    return frame(name, x, y, w, h, fill=S2, radius=R_MD, clip=False, children=kids)

def chip_w(label, selected):
    return round(tw(label, 11, selected) + 22)

# ---------------------------------------------------------------- Camera

def build_camera():
    # The preview area: an S1 surface with the camera glyph centred, and the primary capture with the flip beside it.
    well = frame("Well", 20, 44, 480, 212, fill=S1, radius=R_LG, clip=True, children=[
        glyph("Glyph/Camera", CAMERA_PATH, 223, 90.7, 34, 30.6, INK3, vw=480, vh=432)])
    capture = frame("Capture", 242, 272, 36, 36, clip=False, children=[
        ellipse("Capture/Ring", 0, 0, 36, 36, ACCENT),
        ellipse("Capture/Dot", 11, 11, 14, 14, ON_ACCENT)])
    flip = frame("Flip", 294, 274, 32, 32, clip=False, children=[
        ellipse("Flip/Disc", 0, 0, 32, 32, S2),
        glyph("Flip/Icon", tray("ARROW"), 8, 8, 16, 16, INK)])
    return frame("Page/camera", 0, 0, 520, 328, fill=None, children=[well, capture, flip])

# ---------------------------------------------------------------- Notes

NOTE_ROWS = [
    # (title, preview or "", time, selected)
    ("Untitled", "", "Now", True),
    ("Meeting notes", "Ship the clipboard tray on Friday", "Mon", False),
    ("Groceries", "Milk, eggs, coffee", "Sun", False),
]

def _note_row(i, title, preview, stamp, selected):
    y = 114 + i * 42
    time_w = role_w(stamp, "caption") + 4
    title_w = 240 - 24 - time_w - 8
    kids = [tmid(elide(title, title_w, 11.5, True), 12, 6 if preview else 0, 16 if preview else 40, "label", INK, w=title_w, name="Title")]
    if preview:
        kids.append(tmid(elide(preview, 216, 10.5, False), 12, 22, 14, "caption", INK3, w=216, name="Preview"))
    kids.append(tmid(stamp, 240 - 12 - time_w, 0, 40, "caption", INK3, w=time_w, align="RIGHT", name="Time"))
    return frame(f"Note/{i}", 20, y, 240, 40, fill=S3 if selected else None, radius=R_SM, clip=False, children=kids)

def build_notes():
    kids = [
        # List pane: search, the new-note primary, folder chips, then the rows (the first one is selected).
        field("Search", 20, 44, 204, 28, "SEARCH", "Search notes"),
        button("+", 232, 44, 28, 28, "primary", name="New note"),
        chip("All", 20, 80, chip_w("All", True), True, name="Folder/All"),
        chip("General", 20 + chip_w("All", True) + 6, 80, chip_w("General", False), name="Folder/General"),
        chip("+", 20 + chip_w("All", True) + chip_w("General", False) + 12, 80, 24, name="Folder/New"),
        rect("Divider", 276, 44, 1, 230, HAIR),
        # Editor pane: the reminder entry with its primary action, then the note being written.
        field("Reminder", 292, 44, 216, 28, None, "Remind me to … at 15:00, in 10 minutes, tomorrow 9am"),
        button("Remind", 516, 44, 84, 28, "primary", name="Reminder/Button"),
        frame("Editor", 292, 84, 308, 190, fill=S1, radius=R_MD, clip=False, children=[
            tmid("Untitled", 16, 14, 24, "title", INK2, w=276, name="Title"),
            tmid("Write a note…", 16, 44, 18, "body", INK3, w=276, name="Body/Hint"),
        ]),
    ]
    kids += [_note_row(i, *row) for i, row in enumerate(NOTE_ROWS)]
    return frame("Page/notes", 0, 0, 620, 302, fill=None, children=kids)

# ---------------------------------------------------------------- Clipboard cards

CARD_W, CARD_H, CARD_GAP, STRIP_Y = 136, 150, 10, 124

def _rr(w, h, r):
    return (f"M{r},0 H{w - r} A{r},{r} 0 0 1 {w},{r} V{h - r} A{r},{r} 0 0 1 {w - r},{h} H{r} "
            f"A{r},{r} 0 0 1 0,{h - r} V{r} A{r},{r} 0 0 1 {r},0 Z")

def _bars(x, y, widths):
    return [rect("Line", x, y + i * 10, w, 5, INK3, 2.5) for i, w in enumerate(widths)]

def _preview_text():
    return _bars(16, 46, (92, 70, 82))

def _preview_link():
    return [glyph("Icon", tray("LINKS"), 51, 52, 22, 22, INK2)]

def _preview_code():
    return [text(s, 14, 36 + i * 15, 10.5, INK2, 400, name="Code", fontFamily="Consolas")
            for i, s in enumerate(("fn main() {", "    run();", "}"))]

def _preview_color(color):
    return [ellipse("Swatch", 42, 43, 40, 40, color)]

def _preview_locked():
    return [glyph("Icon", tray("LOCK"), 51, 52, 22, 22, INK3)]

def _clip_card(name, x, y, badge, preview, label, sub):
    """One 136 x 150 clip card: an S2 preview tile with its type badge, then the title and the source line."""
    bw = round(tw(badge, 10.5, False) + 14)
    tile = frame("Preview", 6, 6, 124, 96, fill=S2, radius=R_SM, clip=True, children=[
        frame("Badge", 8, 8, bw, 18, fill=S3, radius=R_PILL, clip=False,
              children=[tmid(badge, 0, 0, 18, "caption", INK2, w=bw, align="CENTER", name="Badge/Label")]),
    ] + preview)
    return card(name, x, y, CARD_W, CARD_H, children=[
        tile,
        tmid(elide(label, 112, 11.5, True), 12, 110, 16, "label", INK, w=112, align="CENTER", name="Title"),
        tmid(elide(sub, 112, 10.5, False), 12, 128, 14, "caption", INK3, w=112, align="CENTER", name="Source"),
    ])

def card_text(name="Part/ClipCard/Text", x=0, y=0, label="Meeting notes: ship the clipboard tray on Friday", sub="Notepad · Just now"):
    return _clip_card(name, x, y, "TEXT", _preview_text(), label, sub)

def card_link(name="Part/ClipCard/Link", x=0, y=0, label="https://github.com/pendiego/V-Notch-Next", sub="Edge · Just now"):
    return _clip_card(name, x, y, "LINK", _preview_link(), label, sub)

def card_code(name="Part/ClipCard/Code", x=0, y=0, label="fn main() {", sub="VS Code · Just now"):
    return _clip_card(name, x, y, "CODE", _preview_code(), label, sub)

def card_color(name="Part/ClipCard/Color", x=0, y=0, label="#8EA2FF", sub="Figma · Just now"):
    return _clip_card(name, x, y, "COLOR", _preview_color(SAMPLE_ACCENT), label, sub)

def card_sensitive(name="Part/ClipCard/Sensitive", x=0, y=0, sub="1Password · Just now"):
    # Concealed: the content is dots and a lock; the card keeps the same frame as the others.
    return _clip_card(name, x, y, "PRIVATE", _preview_locked(), "•" * 8, sub)

def drop_slot(name="Part/ClipCard/DropSlot", x=0, y=0):
    """The dashed 'Drop files on the notch' card: a dashed HAIR_STRONG outline, a plus and the hint."""
    lines = wrap("Drop files on the notch", 112, 10.5, bold=False)
    lh, glyph_h = 15, 22
    top = (CARD_H - (glyph_h + 10 + len(lines) * lh)) / 2
    kids = [
        _n("vector", "Outline", dict(fill="none", stroke=HAIR_STRONG, strokeWeight=1, dashes=[6, 4]), None,
           path=_rr(CARD_W - 1, CARD_H - 1, R_MD), x=0.5, y=0.5, width=CARD_W - 1, height=CARD_H - 1),
        glyph("Plus", tray("ADD"), (CARD_W - glyph_h) / 2, top, glyph_h, glyph_h, INK2),
    ] + [tmid(s, 12, top + glyph_h + 10 + i * lh, lh, "caption", INK3, w=112, align="CENTER", name="Hint")
         for i, s in enumerate(lines)]
    return frame(name, x, y, CARD_W, CARD_H, fill=None, clip=False, children=kids)

# ---------------------------------------------------------------- Clipboard page

CHIPS = ("All", "Pinned", "Links", "Text", "Code", "Images", "Colors")

def _header(count, empty):
    title_w = role_w("CLIPBOARD", "label") + 4
    kids = [
        tmid("CLIPBOARD", 20, 44, 28, "label", INK2, w=title_w, name="Title"),
        tmid(f"{count} ITEMS", 20 + title_w + 8, 44, 28, "caption", INK3, w=role_w(f"{count} ITEMS", "caption") + 4, name="Count"),
    ]
    right = 600
    if not empty:
        kids.append(button("CLEAR", 536, 44, 64, 28, "danger", name="Clear"))
        right = 536 - 8
    kids.append(field("Search", right - 200, 44, 200, 28, "SEARCH", "Search history"))
    return kids

def _chips(counts):
    kids, x = [], 20
    for i, (label, count) in enumerate(zip(CHIPS, counts)):
        text_, sel = f"{label} {count}", i == 0
        w = chip_w(text_, sel)
        kids.append(chip(text_, x, 84, w, sel))
        x += w + 6
    return kids

def _strip(cards, drop_index, empty=False):
    if empty:
        return [drop_slot("Strip/DropSlot", 20, STRIP_Y),
                tmid("Copied items appear here.", 170, STRIP_Y, CARD_H, "body", INK2, w=420, name="Strip/Empty")]
    # A scroller: cards past the page edge are clipped by this viewport instead of spilling onto the neighbouring page.
    kids = [c(f"Card/{i}", 20 + (CARD_W + CARD_GAP) * i, 4) for i, c in enumerate(cards)]
    kids.append(drop_slot("Strip/DropSlot", 20 + (CARD_W + CARD_GAP) * drop_index, 4))
    return [frame("Strip", 0, STRIP_Y - 4, 620, CARD_H + 8, clip=True, children=kids)]

def build_secondary(empty=False):
    if empty:
        counts, strip, count = (0, 0, 0, 0, 0, 0, 0), _strip([], 0, empty=True), 0
    else:
        counts = (6, 0, 1, 3, 0, 1, 1)
        strip = _strip([card_sensitive, lambda n, x, y: card_text(n, x, y),
                        lambda n, x, y: card_link(n, x, y, sub="Edge · Just now"),
                        lambda n, x, y: card_code(n, x, y, sub="Code · Just now"),
                        lambda n, x, y: card_color(n, x, y)], drop_index=5)
        count = 6
    return frame("Page/secondary" if not empty else "Page/secondary-empty", 0, 0, 620, 302, fill=None,
                 children=_header(count, empty) + _chips(counts) + strip)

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
