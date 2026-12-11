"""Clipboard overlays, card menus and screen capture overlays in the Midnight language.

Sources: ui/notch/pages/clipboard/overlays.slint (+ bridge.slint for the mounted sizes), src/widgets/clipboard_page/menu.rs
(card menu rows), ui/capture/overlay.slint with src/capture/overlay/model.rs and session.rs (capture geometry). Glyphs come from
src/tray_icon_data.rs, strings from Locales/en.json (read at import).
Clipboard overlays are 620 x 302 notch pages (the expanded page, with the notch silhouette); the card menus are 220-wide popups;
capture is a 1280 x 720 fixture screen. Coordinates are DIPs (1x) from the frame's top-left.
Skipped: ui/notch/pages/agents.slint (the ask card is the banner in overlays.py), ai_stat.slint (a Media-page widget, not an
overlay), and the tray menu (a native Win32 menu in tray.rs, not drawn by the app).
"""
import json, os, re, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
sys.path.insert(0, HERE)
from fcbuild import *
from theme import *
from overlays import notch, silhouette, fit_icon
from PIL import ImageFont

ROOT = os.path.normpath(os.path.join(HERE, "..", "..", "..", ".."))
SRC = os.path.join(ROOT, "rust", "crates", "vnotch-app", "src")
LOC = json.load(open(os.path.join(ROOT, "Locales", "en.json"), encoding="utf-8"))


def loc(key):
    return LOC[key]


def const(name):
    src = open(os.path.join(SRC, "tray_icon_data.rs"), encoding="utf-8").read()
    return re.search(r'pub const %s\s*:\s*&str\s*=\s*"([^"]*)"' % name, src).group(1)


G = {k: const(k) for k in ("COPY", "TEXT", "PIN", "INFO", "IMAGES", "SHOPPING", "PERSONAL", "ARCHIVE", "DELETE", "LOCK", "ARROW")}

DANGER_LINE = "#ff5f5766"            # DANGER at 40 %: the delete dialog's edge (the app's border is #ff453a55)
SCRIM_DELETE, SCRIM_LABEL = "#0000008a", "#000000b0"
SCRIM_CAPTURE = "#00000080"           # the frozen screen under the capture selection, as in overlay.slint
PW, PH, PR = 620, 302, 34            # the Clipboard page; PR is the expanded notch's bottom radius
ZONE_Y, ZONE_H = 90, 168             # the strip zone under the header (layout.rs ZONE)
MENU_W, ROW, SEP, MPAD = 220, 34, 11, 5
FX, FY = 1280, 720                   # capture fixture screen (FIXTURE_DIP)

_FONT = {True: "C:/Windows/Fonts/segoeuib.ttf", False: "C:/Windows/Fonts/segoeui.ttf"}
_FONTS = {}


def text_w(t, size, bold=False):
    """Advance width of a line in Segoe UI, measured like the other parts."""
    key = (size, bold)
    if key not in _FONTS:
        _FONTS[key] = ImageFont.truetype(_FONT[bold], int(size * 10))
    return _FONTS[key].getlength(t) / 10


def line_h(role):
    return round(TYPE[role][0] * 1.33, 2)


def wrap(t, w, role):
    size, bold = TYPE[role][0], TYPE[role][1]
    lines = []
    for hard in t.split("\n"):
        cur = ""
        for word in hard.split(" "):
            cand = word if not cur else cur + " " + word
            if cur and text_w(cand, size, bold) > w:
                lines.append(cur)
                cur = word
            else:
                cur = cand
        lines.append(cur)
    return lines


def lines_h(t, w, role):
    return len(wrap(t, w, role)) * line_h(role)


def para(t, x, y, w, role, color, align=None, name=None):
    """Wrapped text in a role; its box is the measured height, so the panel around it can be sized from it."""
    node = tx(t, x, y, role, color, w=w, align=align, name=name, lineHeight=line_h(role))
    node["height"] = lines_h(t, w, role)
    return node


def vmid(t, x, y, h, role, color, name=None):
    """One line of text vertically centred in a box of height h at top y."""
    return tx(t, x, round(y + (h - TYPE[role][0] * 1.33) / 2, 1), role, color, name=name)


def btn_w(label, pad=28):
    return round(text_w(label, 12, True) + pad)


def group(name, x, y, w, h, kids=(), fill=None, radius=None, stroke=None, clip=False, **props):
    """A frame at (x, y). Its children are given in page coordinates and shifted into the frame."""
    kids = list(kids)
    for k in kids:
        k["x"] = round(k["x"] - x, 2)
        k["y"] = round(k["y"] - y, 2)
    return frame(name, x, y, w, h, fill=fill, radius=radius, stroke=stroke, clip=clip, children=kids, **props)


def check_mark(name, x, y, color):
    """A 10 x 8 tick: the state is also in the glyph, not only the colour."""
    return dict(type="vector", name=name, x=x, y=y, width=10, height=8,
                props=dict(fill="none", stroke=color, strokeWeight=2, strokeCap="round", strokeJoin="round"),
                path="M0.5 4 L3.5 7 L9.5 0.5")


def page(name, kids):
    return notch(name, PW, PH, PR, kids)


def sheet(x, y, w, h, kids):
    """The panel that fills the strip zone (Details, Groups, Approval): S1, R_MD, one hairline."""
    return group("Sheet", x, y, w, h, kids, fill=S1, radius=R_MD, stroke=HAIR_STRONG)


def strip():
    """The strip's cards behind a dialog, flat, so the scrim has something to dim (real cards carry images and text)."""
    out = []
    for i in range(4):
        x = 11 + i * 144
        out.append(group(f"Strip/Card {i + 1}", x, 100, 136, 144,
                         [rect("Line", x + 12, 112, 88, 8, S3, 4), rect("Sub", x + 12, 126, 64, 6, S3, 3)],
                         fill=S2, radius=R_MD))
    return out


def scrim(color):
    s = silhouette(PW, PH, PR)
    s["name"] = "Scrim"
    s["props"]["fill"] = color
    return s


# ---- Clipboard, in the notch -------------------------------------------------------------------------------------------

def pin_panel(title_key, hint_key, pins, forgot, back):
    """The Private lock screen (LockPanel): a title, the PIN pill with its dots, the hint and the optional buttons."""
    stack = 151 + (34 if back else 0) + (29 if forgot else 0)
    ptop = ZONE_Y + (ZONE_H - stack) / 2
    pin_y = ptop + 91
    hint_y = pin_y + 36 + 8
    kids = [fit_icon("Lock", G["LOCK"], PW / 2, ptop + 24, 20, INK2),
            tx(loc(title_key), 0, ptop + 48, "title", INK, w=PW, align="CENTER", name="Title")]
    dots = [ellipse("Dot", 200 + 57.5 + 19 * n, pin_y + 13, 10, 10, INK) for n in range(pins)]
    caret = rect("Caret", 200 + 53 + 19 * pins, pin_y + 7, 1.5, 22, ACCENT, 1)
    kids.append(group("PIN", 200, pin_y, 220, 36, dots + [caret], fill=S2, radius=18, stroke=HAIR))
    kids.append(ellipse("Unlock", 428, pin_y, 36, 36, ACCENT))
    kids.append(fit_icon("Arrow", G["ARROW"], 446, pin_y + 18, 16, ON_ACCENT))
    kids.append(para(loc(hint_key), 90, hint_y, 440, "body", INK2, align="CENTER", name="Hint"))
    if back:
        bw = btn_w(loc("clipboard.pinBack"))
        kids.append(button(loc("clipboard.pinBack"), 310 - bw / 2, hint_y + 16 + 6, bw, 28, "secondary", name="Button/Back"))
    if forgot:
        fy = hint_y + 16 + (6 + 28 if back else 0) + 6
        kids.append(tx(loc("clipboard.forgotPin"), 0, fy + 3, "caption", ACCENT_INK, w=PW, align="CENTER", name="Forgot"))
    return kids


def clip_pin_enter():
    return page("Window/clip-pin-enter", pin_panel("clipboard.locked", "clipboard.enterPin", 3, True, False))


def clip_pin_setup():
    return page("Window/clip-pin-setup", pin_panel("clipboard.setPin", "clipboard.confirmPin", 4, False, True))


def clip_details():
    body = ("Meeting notes\nShip the clipboard tray on Friday, then review the lock screen copy with Ana "
            "before the release goes to the team.")
    kids = [group("Details/Body", 28, 106, 564, 96, [para(body, 28, 106, 564, "body", INK, name="Text")], clip=True)]
    wc, wy = btn_w(loc("clipboard.close")), btn_w(loc("clipboard.copy"))
    close_x = 592 - wc
    copy_x = close_x - 8 - wy
    kids.append(button(loc("clipboard.copy"), copy_x, 212, wy, 30, "primary", name="Button/Copy"))
    kids.append(button(loc("clipboard.close"), close_x, 212, wc, 30, "secondary", name="Button/Close"))
    return page("Window/clip-details", [sheet(12, ZONE_Y, 596, ZONE_H, kids)])


CATEGORIES = [("clipboard.category.work", True), ("clipboard.category.ideas", True), ("clipboard.category.email", False),
              ("clipboard.category.shopping", False), ("clipboard.category.receipts", False),
              ("clipboard.category.files", False)]


def clip_groups():
    kids, x, y = [], 28, 106
    for key, on in CATEGORIES:
        t = loc(key)
        w = round(18 + 8 + text_w(t, 12.5) + 20)
        if x + w > 592:
            x, y = 28, y + 38
        kids.append(rect("Box", x, y + 10, 18, 18, ACCENT if on else S3, R_XS, stroke=None if on else HAIR_STRONG))
        if on:
            kids.append(check_mark("Check", x + 4, y + 15, ON_ACCENT))
        kids.append(vmid(t, x + 26, y, 38, "body", INK if on else INK2, name="Label"))
        x += w + 4
    kids.append(button(loc("clipboard.close"), 592 - btn_w(loc("clipboard.close")), 212, btn_w(loc("clipboard.close")), 30,
                       "secondary", name="Button/Close"))
    return page("Window/clip-groups", [sheet(12, ZONE_Y, 596, ZONE_H, kids)])


def clip_reset():
    left = 78
    hint = loc("clipboard.typeDelete")
    hh = lines_h(hint, 464, "body")
    total = 21 + 2 + hh + 6 + 36 + 32
    ptop = ZONE_Y + (ZONE_H - total) / 2
    field_y = ptop + 23 + hh + 6
    btn_y = field_y + 36
    typed = "DELETE"
    kids = [tx(loc("clipboard.resetTitle"), left, ptop, "title", INK, name="Title"),
            para(hint, left, ptop + 23, 464, "body", INK2, name="Hint"),
            rect("Field", left, field_y, 464, 30, S2, R_SM, stroke=HAIR_STRONG),
            vmid(typed, left + 12, field_y, 30, "body", INK, name="Typed"),
            rect("Caret", left + 12 + text_w(typed, 12.5) + 1, field_y + 7, 1.5, 16, ACCENT, 1),
            button(loc("clipboard.cancel"), left, btn_y, 111, 32, "secondary", name="Button/Cancel"),
            button(loc("clipboard.reset"), left + 121, btn_y, 343, 32, "danger", name="Button/Reset")]
    return page("Window/clip-reset", [group("Panel", 60, ptop - 6, 500, total + 12, kids, fill=S1, radius=R_MD,
                                            stroke=HAIR_STRONG)])


def clip_approval():
    t = loc("clipboard.largeFile").replace("{1}", "“Q3-report.pdf”").replace("{0:N1}", "64.2")
    th = lines_h(t, 460, "body")
    save, skip = loc("clipboard.saveCopy"), loc("clipboard.skip")
    ws, wk = btn_w(save), btn_w(skip)
    y0 = ZONE_Y + (ZONE_H - (th + 16 + 30)) / 2
    bx = 310 - (ws + 8 + wk) / 2
    kids = [para(t, 80, y0, 460, "body", INK, align="CENTER", name="Text"),
            button(save, bx, y0 + th + 16, ws, 30, "primary", name="Button/Save"),
            button(skip, bx + ws + 8, y0 + th + 16, wk, 30, "secondary", name="Button/Skip")]
    return page("Window/clip-approval", [sheet(12, ZONE_Y, 596, ZONE_H, kids)])


def clip_toast():
    msg = loc("clipboard.copied").replace("✓ ", "")
    h = 28
    w = round(14 + 10 + 8 + text_w(msg, 12.5) + 14)
    x, y = round((PW - w) / 2, 1), ZONE_Y + ZONE_H - 8 - h
    toast = group("Toast", x, y, w, h, [check_mark("Check", x + 14, y + 10, OK),
                                        vmid(msg, x + 32, y, h, "body", INK, name="Text")],
                  fill=S2, radius=14, stroke=HAIR_STRONG)
    return page("Window/clip-toast", strip() + [toast])


def dialog(name, x, y, w, h, kids, stroke=HAIR_STRONG, **props):
    return group(name, x, y, w, h, kids, fill=S2, radius=R_MD, stroke=stroke, **props)


def clip_delete():
    msg = loc("clipboard.deleteConfirm").replace("{0}", "3")
    tw, x, w = 360, 90, 440
    mh = lines_h(msg, tw, "body")
    body_h = max(32, mh)
    h = 16 + body_h + 14 + 30 + 16
    y = (PH - h) / 2
    cancel, delete = loc("clipboard.cancel"), loc("clipboard.delete")
    wd, wc = btn_w(delete), btn_w(cancel)
    dx = x + w - 18 - wd
    cx = dx - 8 - wc
    by = y + 16 + body_h + 14
    kids = [ellipse("Disc", x + 18, y + 16, 32, 32, DANGER_SOFT),
            fit_icon("Icon", G["DELETE"], x + 34, y + 32, 16, DANGER),
            para(msg, x + 62, y + 16 + max(0, (32 - mh) / 2), tw, "body", INK, name="Message"),
            button(cancel, cx, by, wc, 30, "secondary", name="Button/Cancel"),
            button(delete, dx, by, wd, 30, "danger", name="Button/Delete")]
    return page("Window/clip-delete", strip() + [scrim(SCRIM_DELETE),
                                                 dialog("Dialog", x, y, w, h, kids, stroke=DANGER_LINE, strokeWeight=1.5)])


def clip_label():
    x, w = 100, 420
    hint = loc("clipboard.labelHint")
    err = loc("clipboard.invalidLabel")
    hh, eh = lines_h(hint, 384, "body"), lines_h(err, 384, "body")
    h = 16 + 20 + 6 + hh + 14 + 34 + (8 + eh) + 14 + 32 + 16
    y = (PH - h) / 2
    fy = y + 42 + hh + 14
    typed = "Work"
    cancel, create = loc("clipboard.cancel"), loc("clipboard.createLabel")
    wc, wk = btn_w(cancel), btn_w(create)
    by = fy + 34 + 8 + eh + 14
    kids = [tx(loc("clipboard.addLabel"), x + 18, y + 16, "title", INK, name="Title"),
            para(hint, x + 18, y + 42, 384, "body", INK2, name="Hint"),
            rect("Field", x + 18, fy, 384, 34, S1, R_SM, stroke=DANGER_LINE),
            vmid(typed, x + 30, fy, 34, "body", INK, name="Typed"),
            rect("Caret", x + 30 + text_w(typed, 12.5) + 1, fy + 9, 1.5, 16, ACCENT, 1),
            para(err, x + 18, fy + 34 + 8, 384, "body", DANGER, name="Error"),
            button(cancel, x + w - 18 - wk - 8 - wc, by, wc, 32, "secondary", name="Button/Cancel"),
            button(create, x + w - 18 - wk, by, wk, 32, "primary", name="Button/Create")]
    return page("Window/clip-label", strip() + [scrim(SCRIM_LABEL), dialog("Dialog", x, y, w, h, kids)])


def card_menu(name, rows, hover):
    """The card context menu: a 220-wide popup of 34-DIP rows and 11-DIP separators; `rows` are (glyph, key, danger) or None."""
    h = 2 * MPAD + sum(SEP if r is None else ROW for r in rows)
    kids, y = [], MPAD
    for i, r in enumerate(rows):
        if r is None:
            kids.append(rect("Separator", 14, y + 5, 192, 1, HAIR))
            y += SEP
            continue
        glyph, key, danger = r
        ink = DANGER if danger else (INK if i == hover else INK2)
        if i == hover:
            kids.append(rect("Hover", MPAD, y + 1, 210, ROW - 2, S3, R_XS))
        kids.append(fit_icon("Icon", G[glyph], MPAD + 18, y + ROW / 2, 14, ink))
        kids.append(vmid(loc(key), MPAD + 36, y, ROW, "body", ink, name="Label"))
        y += ROW
    return group(name, 0, 0, MENU_W, h, kids, fill=NOTCH, radius=R_LG, stroke=HAIR)


def clip_card_menu():
    rows = [("COPY", "clipboard.copy", False), ("TEXT", "clipboard.pastePlain", False), ("PIN", "clipboard.pin", False),
            ("INFO", "clipboard.details", False), ("IMAGES", "clipboard.showQr", False), None,
            ("SHOPPING", "clipboard.groups", False), ("PERSONAL", "clipboard.movePersonal", False),
            ("ARCHIVE", "clipboard.archive", False), None, ("DELETE", "clipboard.delete", True)]
    return card_menu("Window/clip-card-menu", rows, hover=3)


def clip_selection_menu():
    rows = [("COPY", "clipboard.copy", False), ("PIN", "clipboard.pin", False), None,
            ("ARCHIVE", "clipboard.archive", False), None, ("DELETE", "clipboard.delete", True)]
    return card_menu("Window/clip-selection-menu", rows, hover=0)


# ---- Screen capture ----------------------------------------------------------------------------------------------------

# The mock desktop: flat blocks (name, x, y, w, h, fill, radius). The last block under a pixel wins.
DESK = [("Base", 0, 0, FX, FY, "#4d525e", 0),
        ("Window A", 150, 120, 620, 420, "#2e323b", R_MD),
        ("Lines A", 180, 160, 300, 12, "#5a606d", 4),
        ("Lines A2", 180, 184, 220, 10, "#5a606d", 4),
        ("Window B", 800, 170, 380, 260, "#9097a3", R_MD),
        ("Lines B", 830, 210, 200, 10, "#b4bac5", 4),
        ("Lines B2", 830, 232, 280, 10, "#b4bac5", 4),
        ("Dock", 0, 680, FX, 40, "#262930", 0)]


def desk(prefix, dx=0, dy=0):
    return [rect(prefix + n, x - dx, y - dy, w, h, f, r or None) for n, x, y, w, h, f, r in DESK]


def pixel(x, y):
    colour = DESK[0][5]
    for _, bx, by, bw, bh, f, _r in DESK:
        if bx <= x < bx + bw and by <= y < by + bh:
            colour = f
    return colour


def caption(name, x, y, t, color=INK):
    """A black box with a label, as the capture overlay's captions (size, hint, hex)."""
    h, w = 24, round(text_w(t, 11.5, True) + 24)
    return frame(name, x, y, w, h, fill=BLACK, radius=R_XS, clip=False,
                 children=[vmid(t, 12, 0, h, "label", color)])


SELECTION = (300, 180, 560, 300)


def capture_selecting():
    sx, sy, sw, sh = SELECTION
    kids = desk("Desk/") + [rect("Dim", 0, 0, FX, FY, SCRIM_CAPTURE),
                            frame("Selection/Lit", sx, sy, sw, sh, clip=True, children=desk("Lit/", sx, sy)),
                            frame("Selection/Outline", sx, sy, sw, sh, fill=None, stroke=ACCENT, strokeWeight=1.5, clip=False),
                            caption("Selection/Size", sx, sy + sh + 8, f"{sw} × {sh}")]
    hint = loc("capture.overlay.hint")
    kids.append(caption("Hint", round((FX - text_w(hint, 11.5, True) - 24) / 2), 28, hint))
    return frame("Window/capture-selecting", 0, 0, FX, FY, clip=True, children=kids)


SWATCHES = ["#6b9bff", "#34d399", "#ffb224", "#ff5f57", "#f4f5f8", "#272a35"]


def capture_color():
    cx, cy = 768, 300                 # cursor, on the edge of the window block so the grid shows a boundary
    grid, cell, side = 132, 12, 11    # magnifier: 11 x 11 cells of 12 DIP around the cursor (MAGNIFIER_RADIUS 5)
    mx, my = cx + 20, cy + 20         # magnifier_box: the gap from the cursor
    cells = [rect(f"Cell {i},{j}", i * cell, j * cell, cell, cell, pixel(cx - 5 + i, cy - 5 + j))
             for j in range(side) for i in range(side)]
    kids = desk("Desk/")
    kids.append(frame("Magnifier/Grid", mx, my, grid, grid, clip=True, children=cells))
    kids.append(frame("Magnifier/Border", mx, my, grid, grid, fill=None, stroke=INK, strokeWeight=1, clip=False))
    kids.append(frame("Magnifier/Centre", mx + 5 * cell, my + 5 * cell, cell, cell, fill=None, stroke=INK,
                      strokeWeight=1.5, clip=False))
    kids.append(caption("Magnifier/Hex", mx, my + grid + 6, pixel(cx, cy).upper()))
    size, gap, margin = 22, 6, 36
    strip_w = len(SWATCHES) * size + (len(SWATCHES) - 1) * gap
    sx0, sy0 = (FX - strip_w) / 2, FY - margin - size
    for i, c in enumerate(SWATCHES):
        kids.append(rect(f"Swatch {i + 1}", sx0 + i * (size + gap), sy0, size, size, c, R_XS, stroke=INK))
    hint = loc("capture.overlay.colorHint")
    kids.append(caption("Hint", round((FX - text_w(hint, 11.5, True) - 24) / 2), 28, hint))
    return frame("Window/capture-color", 0, 0, FX, FY, clip=True, children=kids)


PARTS = {"Window/clip-pin-enter": clip_pin_enter, "Window/clip-pin-setup": clip_pin_setup,
         "Window/clip-details": clip_details, "Window/clip-groups": clip_groups, "Window/clip-reset": clip_reset,
         "Window/clip-approval": clip_approval, "Window/clip-toast": clip_toast, "Window/clip-delete": clip_delete,
         "Window/clip-label": clip_label, "Window/clip-card-menu": clip_card_menu,
         "Window/clip-selection-menu": clip_selection_menu, "Window/capture-selecting": capture_selecting,
         "Window/capture-color": capture_color}

if __name__ == "__main__":
    for k, fn in PARTS.items():
        check(fn(), out="out_%s.png" % k.split("/", 1)[1])
