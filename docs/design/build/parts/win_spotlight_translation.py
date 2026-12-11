"""Windows: Spotlight (empty, results) and the Translation window (idle, loading, error) in the Midnight language.

Frames are the real window sizes: Spotlight 720 wide with a height that follows its rows (spotlight.slint), Translation
560 x 372 (translation.slint). Strings come from Locales/en.json, section names and glyphs from spotlight_ui/rows.rs,
and stroke glyphs from ui/settings/icons.slint, so they cannot drift.
Spotlight is a floating panel: no title bar, R_LG body with a HAIR_STRONG outline. Translation keeps a header row (the
Slint draws its heading there) and no title bar.
"""
import json, os, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
from fcbuild import *
from fcbuild import _n
from theme import *
from theme import _mid
from PIL import ImageFont
from svgpathtools import parse_path

REPO = os.path.normpath(os.path.join(HERE, "..", "..", "..", ".."))
LOC = json.load(open(os.path.join(REPO, "Locales", "en.json"), encoding="utf-8"))
FONT_FILES = {True: "C:/Windows/Fonts/segoeuib.ttf", False: "C:/Windows/Fonts/segoeui.ttf"}
FLUENT = "Segoe Fluent Icons"
APP_TILE = "#3a7bd5"  # stand-in for a loaded shell icon of an application

# Segoe Fluent glyphs the rows use (spotlight_ui/rows.rs).
GLYPH_SEARCH, GLYPH_WEB, GLYPH_FOLDER, GLYPH_FILE = "\ue721", "\ue774", "\ue8b7", "\ue8a5"

# 24-unit stroke glyphs: chevron from ui/settings/icons.slint; swap, copy, close, warning drawn on the same grid.
ICON = {
    "chevron": "M6,9 L12,15 L18,9",
    "swap": "M7,4 L3,8 L7,12 M3,8 H17 M17,12 L21,16 L17,20 M21,16 H7",
    "copy": "M9,9 H19 V20 H9 Z M5,15 V5 H15",
    "check": "M5,12.5 L10,17 L19,7",
    "warn": "M12,4 L21,20 H3 Z M12,10 V14 M12,17.2 V17.4",
}


def loc(key):
    return LOC[key]


# ---- measuring and text -----------------------------------------------------------------------------------------------
def measure(s, size, bold=False):
    """Width in DIPs of one line of Segoe UI at `size` (the installed face, as the other parts do)."""
    return ImageFont.truetype(FONT_FILES[bold], round(size * 10)).getlength(s) / 10


def tw(s, role):
    size, bold = TYPE[role]
    return measure(s, size, bold)


def fit(s, role, maxw):
    """`s` cut with an ellipsis so one line fits `maxw`."""
    if tw(s, role) <= maxw:
        return s
    while s and tw(s + "…", role) > maxw:
        s = s[:-1]
    return s.rstrip() + "…"


def mid(t, x, y, w, h, role, color, align=None, name="Label"):
    """Text of a role centred vertically in the box x, y, w, h. align LEFT (default), CENTER or RIGHT."""
    size, bold = TYPE[role]
    n = _mid(t, w, h, size, color, 700 if bold else 400, name)
    n["x"], n["y"] = x, round(y + (h - size * 1.33) / 2, 1)
    n["props"]["textAlign"] = align or "LEFT"
    return n


def glyph(ch, x, y, h, color=INK2, size=16, name="Icon"):
    """A Segoe Fluent glyph (the font the Slint rows use) centred vertically in the box at y of height h."""
    return text(ch, x, round(y + (h - size * 1.33) / 2, 1), size, color, 400, w=size, name=name, fontFamily=FLUENT, textAlign="CENTER")


def stroke_icon(name, d, cx, cy, side, color, sw=1.6):
    """A 24-unit stroke glyph fitted by its bounds into `side`, centred on (cx, cy). The node is its path's bounds."""
    p = parse_path(d)
    x0, x1, y0, y1 = p.bbox()
    k = (side - sw) / max(x1 - x0, y1 - y0)
    w, h = (x1 - x0) * k, (y1 - y0) * k
    path = p.translated(complex(-x0, -y0)).d()
    props = dict(fill="none", stroke=color, strokeWeight=sw, strokeCap="round", strokeJoin="round")
    return _n("vector", name, props, None, path=path, x=cx - w / 2, y=cy - h / 2, width=max(w, .01), height=max(h, .01))


def chip_w(label, size=11):
    return measure(label, size) + 18


# ---- Spotlight ---------------------------------------------------------------------------------------------------------
SP_W = 720
SP_PAD = 20        # side pad of the search row
SP_FIELD_X = 48    # query text x: pad + 16 glyph + 12 gap
SP_LIST_X = 24     # row icon x: row inset 10 + row pad 14
SEARCH_H, HEAD_H, ROW_H, FOOT_H = 60, 28, 44, 44


def sp_frame(name, h, children):
    """The floating command bar: a transparent window frame with a WIN_BG body, R_LG corners and a HAIR_STRONG outline."""
    body = rect("Panel", 0, 0, SP_W, h, WIN_BG, R_LG, stroke=HAIR_STRONG, strokeWeight=1)
    return frame(name, 0, 0, SP_W, h, clip=False, children=[body] + children)


def sp_search(query, placeholder, shortcut):
    """The query row: glyph, query or placeholder with a caret, and the shortcut chip on the right."""
    kids = [glyph(GLYPH_SEARCH, SP_PAD, 0, SEARCH_H, name="Search glyph")]
    right = SP_W - SP_PAD
    if shortcut:
        cw = chip_w(shortcut)
        right -= cw
        kids.append(chip(shortcut, right, (SEARCH_H - 24) / 2, cw, name="Shortcut"))
    field_w = right - 12 - SP_FIELD_X
    if query:
        kids.append(mid(query, SP_FIELD_X, 0, field_w, SEARCH_H, "title", INK, name="Query"))
        caret_x = SP_FIELD_X + tw(query, "title") + 2
    else:
        kids.append(mid(placeholder, SP_FIELD_X, 0, field_w, SEARCH_H, "title", INK3, name="Placeholder"))
        caret_x = SP_FIELD_X
    kids.append(rect("Caret", caret_x, (SEARCH_H - 20) / 2, 1.5, 20, INK, 0.75))
    return kids


def sp_footer(y):
    """Keyboard hints: key chip plus its action, from the Spotlight strings. Returns (nodes, bottom y)."""
    kids = [divider(0, y, SP_W, name="Footer divider")]
    x = SP_PAD
    for key, action in (("↑↓", "spotlight.navigate"), ("Enter", "spotlight.open"), ("Esc", "spotlight.close")):
        cw = chip_w(key)
        kids.append(chip(key, x, y + 1 + (FOOT_H - 24) / 2, cw, name=f"Key/{key}"))
        x += cw + 6
        lw = tw(loc(action), "caption") + 2
        kids.append(mid(loc(action), x, y + 1, lw, FOOT_H, "caption", INK2, name=f"Hint/{action}"))
        x += lw + 18
    return kids, y + 1 + FOOT_H


def sp_row(y, title, source, selected=False, glyph_ch=None, tile=None):
    """One result row: icon, title elided to fit, source label on the right; the selected row takes S3 and an Enter chip."""
    kids = []
    if selected:
        kids.append(rect("Selection", 10, 0, SP_W - 20, ROW_H, S3, R_MD))
    if tile:
        kids.append(rect("Icon", SP_LIST_X, (ROW_H - 16) / 2, 16, 16, tile, 4))
    else:
        kids.append(glyph(glyph_ch, SP_LIST_X, 0, ROW_H))
    right = SP_W - SP_LIST_X
    if selected:
        cw = chip_w("Enter")
        right -= cw
        kids.append(chip("Enter", right, (ROW_H - 24) / 2, cw, name="Enter chip"))
        right -= 10
    src_w = tw(source, "body") + 4
    kids.append(mid(source, right - src_w, 0, src_w, ROW_H, "body", INK2, align="RIGHT", name="Source"))
    title_x = SP_LIST_X + 16 + 12
    title_w = right - src_w - 14 - title_x
    kids.append(mid(fit(title, "body", title_w), title_x, 0, title_w, ROW_H, "body", INK, name="Title"))
    return frame(f"Row/{title[:32]}", 0, y, SP_W, ROW_H, clip=False, children=kids)


def sp_group(label, y):
    return mid(label, SP_LIST_X, y, 400, HEAD_H, "label", INK3, name=f"Group/{label}")


def spotlight_empty():
    kids = sp_search("", loc("spotlight.placeholder"), "Alt+Space")
    foot, bottom = sp_footer(SEARCH_H)
    return sp_frame("Window/spotlight-empty", bottom, kids + foot)


def spotlight_results():
    query = "code"
    kids = sp_search(query, loc("spotlight.placeholder"), "Alt+Space")
    kids.append(divider(0, SEARCH_H, SP_W, name="List divider"))
    groups = [
        (loc("spotlight.section.apps"), [dict(title="Visual Studio Code", source=loc("spotlight.kind.application"), selected=True, tile=APP_TILE)]),
        (loc("spotlight.section.files"), [
            dict(title="Code projects with a deliberately very long folder name that must be trimmed", source="Projects", glyph_ch=GLYPH_FOLDER),
            dict(title="codec-notes.txt", source="Notes", glyph_ch=GLYPH_FILE)]),
        (loc("spotlight.searchMode"), [dict(title=loc("spotlight.webSearch").replace("{0}", query), source="google.com", glyph_ch=GLYPH_WEB)]),
    ]
    y = SEARCH_H + 8
    for label, rows in groups:
        kids.append(sp_group(label, y))
        y += HEAD_H
        for row in rows:
            kids.append(sp_row(y, **row))
            y += ROW_H
    foot, bottom = sp_footer(y + 8)
    return sp_frame("Window/spotlight-results", bottom, kids + foot)


# ---- Translation -------------------------------------------------------------------------------------------------------
TR_W, TR_H = 560, 372
TR_PAD = 20
FIELD_W = 236
SRC_Y, RES_Y, CARD_H = 108, 212, 92
STATUS_Y, ACTIONS_Y, BTN_H = 310, 332, 28


def tr_frame(name, children):
    body = rect("Window", 0, 0, TR_W, TR_H, WIN_BG, R_LG, stroke=HAIR, strokeWeight=1)
    return frame(name, 0, 0, TR_W, TR_H, clip=False, children=[body] + children)


def tr_header():
    return [mid(loc("translation.title"), TR_PAD, 14, 300, 24, "title", INK, name="Heading"),
            mid(loc("translation.offline"), TR_PAD + 200, 14, TR_W - 2 * TR_PAD - 200, 24, "caption", INK3, align="RIGHT", name="Offline")]


def tr_field(name, x, label, value):
    kids = [tx(label, 12, 7, "caption", INK3, w=FIELD_W - 24, name="Field label"),
            tx(fit(value, "body", FIELD_W - 24 - 22), 12, 23, "body", INK, name="Field value"),
            stroke_icon("Chevron", ICON["chevron"], FIELD_W - 12 - 7, 24, 14, INK2)]
    return frame(name, x, 48, FIELD_W, 48, fill=S2, radius=R_SM, clip=False, children=kids)


def tr_selectors(target_name):
    swap = frame("Swap", 264, 56, 32, 32, fill=S2, radius=R_PILL, clip=False,
                 children=[stroke_icon("Swap icon", ICON["swap"], 16, 16, 16, INK)])
    return [tr_field("Field/source", TR_PAD, loc("translation.source"), loc("translation.autoDetect")),
            swap,
            tr_field("Field/target", TR_W - TR_PAD - FIELD_W, loc("translation.target"), target_name)]


def tr_source_card():
    return card("Source text", TR_PAD, SRC_Y, TR_W - 2 * TR_PAD, CARD_H, fill=S1, children=[
        tx(loc("translation.original"), 14, 12, "caption", INK3, name="Card label"),
        tx("The notch remembers where you left the cursor, so the next translation starts where you stopped.",
           14, 32, "body", INK, w=TR_W - 2 * TR_PAD - 28, name="Source text")])


def tr_status(color, text_value, icon_path=None):
    kids = []
    x = TR_PAD
    if icon_path:
        kids.append(stroke_icon("Status icon", icon_path, x + 7, STATUS_Y + 8, 14, color, 1.6))
        x += 22
    kids.append(mid(text_value, x, STATUS_Y, TR_W - TR_PAD - x, 16, "body", color, name="Status"))
    return kids


def tr_actions(buttons):
    """Right-aligned bottom row; buttons = [(label, kind, enabled)], left to right."""
    kids, right = [], TR_W - TR_PAD
    for label, kind, enabled in reversed(buttons):
        w = measure(label, 12, True) + 32
        x = right - w
        if enabled:
            kids.append(button(label, x, ACTIONS_Y, w, BTN_H, kind=kind))
        else:
            kids.append(frame(f"Button/{label} disabled", x, ACTIONS_Y, w, BTN_H, fill=S1, radius=R_MD, stroke=HAIR,
                              clip=False, children=[_mid(label, w, BTN_H, 12, INK3, 700)]))
        right = x - 8
    return kids


def tr_target_name():
    return "Portuguese"


def tr_result_card(children, outline=False):
    return card("Translation", TR_PAD, RES_Y, TR_W - 2 * TR_PAD, CARD_H, fill=None if outline else S2,
                stroke=HAIR_STRONG if outline else None, children=[
                    tx(tr_target_name(), 14, 12, "caption", INK3, name="Card label")] + children)


def translation():
    kids = tr_header() + tr_selectors(tr_target_name()) + [tr_source_card()]
    kids.append(tr_result_card([tx("O notch lembra onde você deixou o cursor, então a próxima tradução começa onde você parou.",
                                   14, 32, "title", INK, w=TR_W - 2 * TR_PAD - 28, name="Result text")]))
    kids += tr_status(INK2, loc("translation.modelReady"), ICON["check"])
    kids += tr_actions([(loc("translation.copy"), "primary", True), (loc("translation.close"), "ghost", True)])
    return tr_frame("Window/translation-ready", kids)


def translation_loading():
    kids = tr_header() + tr_selectors(tr_target_name()) + [tr_source_card()]
    skeleton = [rect("Skeleton/1", 14, 36, 380, 10, S3, 5), rect("Skeleton/2", 14, 54, 300, 10, S3, 5),
                progress(14, 78, TR_W - 2 * TR_PAD - 28, 0.4, ACCENT, h=3, name="Progress")]
    kids.append(tr_result_card(skeleton))
    kids += tr_status(INK2, loc("translation.loadingElapsed").replace("{0}", "3"))
    kids += tr_actions([(loc("translation.copy"), "secondary", False), (loc("translation.close"), "ghost", True)])
    return tr_frame("Window/translation-loading", kids)


def translation_error():
    kids = tr_header() + tr_selectors(tr_target_name()) + [tr_source_card()]
    kids.append(tr_result_card([tx(loc("translation.pressEnter"), 14, 32, "body", INK3, w=TR_W - 2 * TR_PAD - 28, name="Empty text")],
                               outline=True))
    kids += tr_status(DANGER, loc("translation.timedOut"), ICON["warn"])
    kids += tr_actions([(loc("translation.translate"), "primary", True), (loc("translation.close"), "ghost", True)])
    return tr_frame("Window/translation-error", kids)


PARTS = {"Window/spotlight-empty": spotlight_empty, "Window/spotlight-results": spotlight_results,
         "Window/translation-ready": translation, "Window/translation-loading": translation_loading,
         "Window/translation-error": translation_error}

if __name__ == "__main__":
    for key, build in PARTS.items():
        check(build(), out=key.split("/")[1] + ".png")
