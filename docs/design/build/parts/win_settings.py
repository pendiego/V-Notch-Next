"""Settings window (settings.slint, rows.slint, controls.slint) in the Midnight language: one Window/settings-<state> per
view state, sharing one shell. Shell: 880 x 720 window; sidebar 216 with the eleven pages of pages.rs PAGES (outline icons
from pages::icon, selected = ACCENT_SOFT pill, customized dot, dividers before Behavior and Updates, Quit); header (display
title + subtitle); content viewport 618 x 556 at (240, 88), clipped like the Slint ScrollView; footer 72 (Reset | Apply |
Save). Rows follow SettingRow: section 28 + 8 gap, card min 56 with 18 x 14 padding, label over sub-lines, control on the
right, child indent 22, pair blocks as two 303-wide columns with a 12 gutter. Copy comes from Locales/en.json; a state is one
scroll position of one page, so long pages clip at the viewport edge as they do in the app.
"""
import json, os, re, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
from fcbuild import *
from theme import *
from PIL import ImageFont

REPO = os.path.normpath(os.path.join(HERE, "..", "..", "..", ".."))
LOC = json.load(open(os.path.join(REPO, "Locales", "en.json"), encoding="utf-8"))
VERSION = re.search(r'^version = "([^"]+)"', open(os.path.join(REPO, "rust", "Cargo.toml"), encoding="utf-8").read(), re.M).group(1)
MISSING = set()

# ---- window geometry (settings.slint, theme.slint) ----------------------------------------------------------------------
WIN_W, WIN_H = 880, 720
SIDE = 216                              # sidebar-w
CX = SIDE + 24                          # content-pad-l: 240
CW = WIN_W - CX - 22                    # content-pad-r: 618
VP_Y, VP_H = 88, 556                    # view-top; scroll height = 720 - 88 - 72 - 4
FOOT_Y = WIN_H - 72
PAIR_W = (CW - 12) // 2                 # 303, gutter 12
GAP, PX, PY, CHILD = 8, 18, 14, 22      # row-gap, pad-x, pad-y, child indent
LIST_PITCH, ITEM_H = 46, 40             # list-pitch, item-h
SZ = {role: size for role, (size, _) in TYPE.items()}
TONE = {"muted": INK2, "success": OK, "warning": WARN, "error": DANGER}
ACCENTS = [ACCENT, "#34d399", "#ffb224", "#ff5f57", "#c084fc", "#f472b6"]
PIN = "M0,0 L0.01,0 M24,24 L24.01,24 "  # two sub-pixel dots pin a 24-unit glyph to its full box, as in controls_battery.py

# Outline glyphs: icons.slint (Icons) and pages.rs icon() for the sidebar, all on a 24 grid.
ICON_SEARCH = "M10.5,4 A6.5,6.5 0 1,0 10.5,17 A6.5,6.5 0 1,0 10.5,4 Z M15.5,15.5 L20,20"
ICON_CHEVRON = "M6,9 L12,15 L18,9"
ICON_CHECK = "M5,12.5 L10,17 L19,7"
ICON_EYE = "M2,12 C5,6 19,6 22,12 C19,18 5,18 2,12 Z M12,9.5 A2.5,2.5 0 1,0 12,14.5 A2.5,2.5 0 1,0 12,9.5 Z"
ICON_GRIP = "M9,6 H9.01 M15,6 H15.01 M9,12 H9.01 M15,12 H15.01 M9,18 H9.01 M15,18 H15.01"
ICON_UP = "M12,19 V5 M6,11 L12,5 L18,11"
ICON_DOWN = "M12,5 V19 M6,13 L12,19 L18,13"
ICON_POWER = "M12,3 V11 M7.5,6.3 A7.5,7.5 0 1,0 16.5,6.3"
NAV_ICON = {
    "appearance": "M12,8 A4,4 0 1,0 12,16 A4,4 0 1,0 12,8 Z M12,2 V5 M12,19 V22 M2,12 H5 M19,12 H22 M4.9,4.9 L7,7 M17,17 L19.1,19.1 M4.9,19.1 L7,17 M17,7 L19.1,4.9",
    "behavior": "M3,6 H21 M3,12 H21 M3,18 H21 M8,3.5 V8.5 M16,9.5 V14.5 M10,15.5 V20.5",
    "devices": "M3,4 H21 V16 H3 Z M8,20 H16 M12,16 V20",
    "system": "M7,7 H17 V17 H7 Z M10,3 V7 M14,3 V7 M10,17 V21 M14,17 V21 M3,10 H7 M3,14 H7 M17,10 H21 M17,14 H21",
    "privacy": "M12,3 L19,6 V11 C19,16 16,19.5 12,21 C8,19.5 5,16 5,11 V6 Z",
    "aiusage": "M12,3 L13.8,9.2 L20,11 L13.8,12.8 L12,19 L10.2,12.8 L4,11 L10.2,9.2 Z",
    "translation": "M3,5 H13 M8,3 V5 M5,5 C6,9 9,12 13,13 M11,5 C10,9 7,12 3,13 M14,21 L18,11 L22,21 M15.5,17 H20.5",
    "filetray": "M3,13 L6,5 H18 L21,13 V19 H3 Z M3,13 H8 L9.5,15.5 H14.5 L16,13 H21",
    "advanced": "M4,7 L9,12 L4,17 M12,17 H20",
    "performance": "M3.5,16 A8.5,8.5 0 1,1 20.5,16 M12,16 L15.5,10.5",
    "updates": "M4,12 A8,8 0 0,1 18.3,6.3 M20,12 A8,8 0 0,1 5.7,17.7 M18.3,2.5 V6.3 H14.5 M5.7,21.5 V17.7 H9.5",
}
# (page id, label key, customized, divider before) in sidebar order, as pages.rs PAGES and model.rs NAV_GROUP_STARTS
NAV = [
    ("appearance", "settings.nav.appearance", True, False),
    ("behavior", "settings.nav.behavior", False, True),
    ("devices", "settings.nav.devices", False, False),
    ("system", "settings.nav.system", False, False),
    ("privacy", "settings.nav.privacy", False, False),
    ("aiusage", "nav.aiUsage", False, False),
    ("translation", "translation.title", False, False),
    ("filetray", "settings.trayAdvanced", False, False),
    ("advanced", "settings.nav.advanced", False, False),
    ("performance", "settings.nav.performance", True, False),
    ("updates", "settings.nav.updates", False, True),
]


# ---- text ----------------------------------------------------------------------------------------------------------------
_FONT = {True: "C:/Windows/Fonts/segoeuib.ttf", False: "C:/Windows/Fonts/segoeui.ttf"}


def tw(s, size, bold=False):
    """Width in DIPs of one line of Segoe UI at `size` (as controls_battery.py measures)."""
    return ImageFont.truetype(_FONT[bold], round(size * 10)).getlength(s) / 10


def wrap_lines(s, size, bold, width):
    """Line count of `s` wrapped greedily to `width`."""
    lines, cur = 1, ""
    for word in s.split():
        trial = word if not cur else cur + " " + word
        if cur and tw(trial, size, bold) > width:
            lines, cur = lines + 1, word
        else:
            cur = trial
    return lines


def LH(role):
    return SZ[role] * 1.33


def t(s):
    """Locale value of a key; anything else is shown as written. Dotted keys that are missing are reported."""
    if s in LOC:
        return LOC[s]
    if re.fullmatch(r"[a-z][A-Za-z]*(\.[A-Za-z0-9_]+)+", s):
        MISSING.add(s)
    return s


# ---- glyphs and fields ------------------------------------------------------------------------------------------------------
def glyph(name, path, x, y, size, color, pins=True, cap="NONE"):
    """A 24-unit stroked outline (Slint's Icon) scaled to size x size; the stroke scales with it."""
    return {"type": "vector", "name": name,
            "props": {"fill": "none", "stroke": color, "strokeWeight": round(1.6 * size / 24, 2), "strokeCap": cap, "strokeJoin": "ROUND"},
            "path": (PIN if pins else "") + path, "x": x, "y": y, "width": size, "height": size}


def field(name, x, y, w, h, text, placeholder=False, focus=False, dot=None, chevron=False, eye=None):
    """A text-field surface (Theme.field, 1 DIP edge) with its text left and an optional dot, chevron or eye on the right."""
    kids, tx_x = [], 10
    if dot:
        kids.append(ellipse("Dot", 10, (h - 12) / 2, 12, 12, dot))
        tx_x = 28
    kids.append(tx(text, tx_x, (h - LH("body")) / 2, "body", INK3 if placeholder else INK))
    if chevron:
        kids.append(glyph("Chevron", ICON_CHEVRON, w - 24, (h - 14) / 2, 14, INK2))
    if eye:
        kids.append(glyph("Eye", ICON_EYE, w - 26, (h - 16) / 2, 16, eye))
    return frame(name, x, y, w, h, fill=S2, radius=R_SM, stroke=ACCENT if focus else HAIR, clip=True, children=kids)


# ---- rows (rows.slint) ----------------------------------------------------------------------------------------------------
def ctrl_size(r):
    """(width, height) of the editor on the right of a row; (0, 0) when the row has none."""
    k = r["kind"]
    if k == "toggle":
        return 34, 20
    if k == "slider":
        return 72, 16                                          # value text
    if k == "dropdown":
        return 230, 32
    if k == "radio":
        return 232, 32
    if k in ("text", "color", "hotkey", "secret"):
        return 240, 32
    if k == "swatches":
        n = len(r["colours"])
        return n * 22 + (n - 1) * 9, 22
    if k == "button":
        return max(96, tw(t(r["caption"]), 12) + 36), 32
    if k == "order":
        return 58, 26
    return 0, 0


def control(r, x, y, w, h):
    k = r["kind"]
    if k == "toggle":
        return [toggle(x, y, r["on"])]
    if k == "slider":
        return [tx(r["text"], x, y + (h - LH("body")) / 2, "body", INK2, w=w, align="RIGHT")]
    if k == "dropdown":
        return [field("Dropdown", x, y, w, h, t(r["options"][r["selected"]]), chevron=True)]
    if k == "radio":
        return [segmented([t(o) for o in r["options"]], x, y, w, active=r["active"], h=h, name="Radio")]
    if k in ("text", "color", "hotkey"):
        value = r.get("value", "")
        return [field(k.capitalize() + "Field", x, y, w, h, value or t(r.get("placeholder", "")) or "",
                      placeholder=not value, focus=r.get("focused", False), dot=value if k == "color" and value else None)]
    if k == "secret":
        return [field("SecretField", x, y, w, h, r["value"], eye=INK)]
    if k == "swatches":
        out = []
        for i, c in enumerate(r["colours"]):
            sx = x + i * 31
            out.append(ellipse(f"Swatch/{i}", sx, y, 22, 22, c))
            if i == r["selected"]:
                out.append(glyph("Swatch/check", ICON_CHECK, sx + 5, y + 5, 12, ON_ACCENT))
        return out
    if k == "button":
        return [button(t(r["caption"]), x, y, w, h, kind=r.get("style", "secondary"), name="Button")]
    if k == "order":
        out = []
        for i, icon_path in enumerate((ICON_UP, ICON_DOWN)):
            bx = x + i * 32
            out.append(frame(f"Order/{'up' if i == 0 else 'down'}", bx, y, 26, 26, fill=S2, radius=6, clip=False,
                             children=[glyph("Glyph", icon_path, 6, 6, 14, INK)]))
        return out
    return []


def nav_tabs(items, x, y, w):
    """Visibility toggles of the expanded-notch tabs: a check box, the label, an accent bar on the selected one."""
    out = []
    for i, it in enumerate(items):
        iy = y + i * LIST_PITCH
        if it.get("selected"):
            out.append(rect("Selected", x, iy + 8, 3, ITEM_H - 16, ACCENT, 1.5))
        if it.get("checked"):
            out.append(rect("Check/box", x + 12, iy + 12, 16, 16, ACCENT, 4))
            out.append(glyph("Check/mark", ICON_CHECK, x + 14, iy + 14, 12, ON_ACCENT))
        else:
            out.append(rect("Check/box", x + 12, iy + 12, 16, 16, "none", 4, stroke=INK3))
        out.append(tx(t(it["title"]), x + 38, iy + (ITEM_H - LH("body")) / 2, "body", INK3 if it.get("locked") else INK, w=w - 38))
    return out, LIST_PITCH * len(items) - (LIST_PITCH - ITEM_H)


def order_items(items, x, y, w):
    """Reorderable tokens: a grip, the name, and its one-line detail."""
    out = []
    for i, it in enumerate(items):
        iy = y + i * LIST_PITCH
        out.append(glyph("Grip", ICON_GRIP, x + 2, iy + 13, 14, INK3, pins=False, cap="ROUND"))
        if it.get("detail"):
            out.append(tx(t(it["title"]), x + 26, iy + 5, "body", INK, w=w - 26))
            out.append(tx(t(it["detail"]), x + 26, iy + 22, "caption", INK2, w=w - 26))
        else:
            out.append(tx(t(it["title"]), x + 26, iy + (ITEM_H - LH("body")) / 2, "body", INK, w=w - 26))
    return out, LIST_PITCH * len(items) - (LIST_PITCH - ITEM_H)


def presets(items, x, y, w):
    """Hardware presets: a title with its status on the right, the description under it, a hairline between items."""
    out, cy = [], y
    for it in items:
        dl = wrap_lines(t(it["detail"]), SZ["caption"], False, w - 32) if it.get("detail") else 0
        h = max(ITEM_H, 8 + LH("body") + (2 + dl * LH("caption") if dl else 0) + 8)
        if it.get("selected"):
            out.append(rect("Selected", x, cy + 8, 3, h - 16, ACCENT, 1.5))
        out.append(tx(t(it["title"]), x + 16, cy + 8, "body", INK, w=w - 150))
        if it.get("status"):
            out.append(tx(t(it["status"]), x + w - 136, cy + 8, "caption", ACCENT if it.get("accent") else INK2, w=120, align="RIGHT"))
        if dl:
            out.append(tx(t(it["detail"]), x + 16, cy + 8 + LH("body") + 2, "caption", INK2, w=w - 32))
        if it.get("sep"):
            out.append(rect("Separator", x + 16, cy + h + 2, w - 32, 1, HAIR))
        cy += h + 4
    return out, cy - y - 4


LISTS = {"nav-tabs": nav_tabs, "order": order_items, "presets": presets}


def card(name, x, y, w, h, fill=S1, radius=R_MD, stroke=None, children=None):
    return frame(name, x, y, w, h, fill=fill, radius=radius, stroke=stroke, clip=False, children=children or [])


def row(r, avail, ox, oy):
    """One SettingRow at (ox, oy) in a column `avail` wide. Returns (nodes, height including the 8 DIP gap)."""
    k = r["kind"]
    if k == "section":
        return [tx(t(r["label"]), ox + 4, oy + 6, "label", INK3)], 28 + GAP
    if k in ("note", "warning"):
        s = t(r["label"])
        n = wrap_lines(s, SZ["body"], False, avail)
        return [tx(s, ox, oy, "body", WARN if k == "warning" else INK2, w=avail)], n * LH("body") + GAP
    indent = CHILD if r.get("child") else 0
    cw = avail - indent
    cwid, chei = ctrl_size(r)
    text_w = cw - 2 * PX - (cwid + 12 if cwid else 0)
    label = t(r["label"]) if r.get("label") else ""
    badge = t(r["badge"]) if r.get("badge") else ""
    pill_w = tw(badge, 10) + 14 if badge else 0
    label_w = text_w - (pill_w + 8 if badge else 0)
    lines = [(t(s), tone) for s, tone in r.get("lines", ())]
    label_h = wrap_lines(label, SZ["body"], False, label_w) * LH("body") if label else 0
    line_hs = [wrap_lines(s, SZ["caption"], False, text_w) * LH("caption") for s, _ in lines]
    stack = ([label_h] if label else []) + line_hs
    band = max(sum(stack) + 4 * max(0, len(stack) - 1), chei)

    kids, y = [], PY
    if label:
        kids.append(tx(label, PX, y, "body", INK, w=label_w))
        if badge:
            kids.append(frame("Badge", PX + text_w - pill_w, y, pill_w, 18, fill=S2, radius=9, clip=False,
                              children=[tx(badge, 7, 2, "caption", INK2)]))
        y += label_h + 4
    for (s, tone), h in zip(lines, line_hs):
        kids.append(tx(s, PX, y, "caption", TONE[tone], w=text_w))
        y += h + 4
    if cwid:
        kids += control(r, cw - PX - cwid, PY + (band - chei) / 2, cwid, chei)
    extra = 0
    if k == "slider":
        kids.append(slider(PX, PY + band + 16, cw - 2 * PX, r["value"], name="Slider"))
        extra = 26
    elif k in LISTS:
        nodes, lh = LISTS[k](r["items"], PX, PY + band + 6, cw - 2 * PX)
        kids += nodes
        extra = 6 + lh
    h = max(56, PY + band + extra + PY)
    return [card(f"Card/{k}", ox + indent, oy, cw, h, children=kids)], h + GAP


def block(cols, oy):
    """One layout item: a full-width row, or two rows side by side. Returns (nodes, height)."""
    if len(cols) == 1:
        return row(cols[0], CW, 0, oy)
    (ln, lh), (rn, rh) = row(cols[0], PAIR_W, 0, oy), row(cols[1], PAIR_W, PAIR_W + 12, oy)
    return ln + rn, max(lh, rh)


# ---- row constructors ------------------------------------------------------------------------------------------------------
def S(label): return dict(kind="section", label=label)
def N(label): return dict(kind="note", label=label)
def Wn(label): return dict(kind="warning", label=label)
def T(label, on=False, lines=(), child=False, badge=None): return dict(kind="toggle", label=label, on=on, lines=lines, child=child, badge=badge)
def SL(label, value, text, child=False): return dict(kind="slider", label=label, value=value, text=text, child=child)
def DD(label, options, selected=0, lines=(), child=False, badge=None): return dict(kind="dropdown", label=label, options=options, selected=selected, lines=lines, child=child, badge=badge)
def RD(label, options, active=0, child=False): return dict(kind="radio", label=label, options=options, active=active, child=child)
def TX(label, value="", placeholder="", child=False): return dict(kind="text", label=label, value=value, placeholder=placeholder, child=child)
def TC(label, value, child=False): return dict(kind="color", label=label, value=value, child=child)
def HK(label, value="", focused=False, child=False): return dict(kind="hotkey", label=label, value=value, focused=focused, child=child)
def SC(label, value, child=False): return dict(kind="secret", label=label, value=value, child=child)
def SW(label, colours, selected): return dict(kind="swatches", label=label, colours=colours, selected=selected)
def NT(label, items): return dict(kind="nav-tabs", label=label, items=items)
def OR(label, items): return dict(kind="order", label=label, items=items)
def PR(label, items, lines=()): return dict(kind="presets", label=label, items=items, lines=lines)
def BT(label, caption, style="secondary", lines=(), child=False): return dict(kind="button", label=label, caption=caption, style=style, lines=lines, child=child)
def ST(label, lines, child=False): return dict(kind="status", label=label, lines=lines, child=child)


# ---- the states -------------------------------------------------------------------------------------------------------------
PRESET_ITEMS = [
    dict(title="settings.performance.preset.everyday", status="settings.performance.preset.recommended", accent=True,
         detail="settings.performance.preset.everyday.desc", sep=True),
    dict(title="settings.performance.preset.balanced", status="settings.performance.preset.active", accent=True,
         detail="settings.performance.preset.balanced.desc", selected=True, sep=True),
    dict(title="settings.performance.preset.eco", detail="settings.performance.preset.eco.desc", sep=True),
    dict(title="settings.performance.preset.high", detail="settings.performance.preset.high.desc", sep=True),
    dict(title="settings.performance.preset.backup", status="settings.performance.preset.rollback",
         detail="Saved at 12/10/2026 09:41. Click to restore all previous settings immediately."),
]
NAV_TAB_ITEMS = [
    dict(title="nav.media", checked=True, locked=True), dict(title="nav.clipboard", checked=True),
    dict(title="nav.timer", checked=True, selected=True), dict(title="nav.audio", checked=True),
    dict(title="nav.camera", checked=True), dict(title="nav.aiUsage", checked=False),
    dict(title="nav.controls", checked=True), dict(title="nav.notes", checked=False), dict(title="nav.battery", checked=True),
]
LYRICS = [
    dict(title="LRCLIB", detail="settings.lyrics.provider.lrclib.desc"),
    dict(title="NetEase", detail="settings.lyrics.provider.netease.desc"),
    dict(title="Kugou", detail="settings.lyrics.provider.kugou.desc"),
    dict(title="AMLL TTML DB", detail="settings.lyrics.provider.amll.desc"),
]
SUBTITLE = [dict(title="settings.subtitleMode.native"), dict(title="settings.subtitleMode.english"), dict(title="settings.subtitleMode.auto")]

STATES = {
    "settings-appearance": (0, "settings.nav.appearance", "tooltip.nav.appearance", True, [
        [S("settings.appearance")],
        [SW("settings.accentColor", ACCENTS, 0)],
        [T("settings.dynamicIslandMode", False)],
        [SL("settings.width", 0.46, "280 px"), SL("settings.height", 0.5, "32 px")],
        [SL("settings.pillRadius", 0.35, "35%")],
        [S("settings.skins")],
        [DD("settings.skin", [t("settings.skin.default"), t("settings.skin.liquidglass")], 0, badge="settings.badge.experimental")],
        [Wn("settings.skin.warning")],
    ]),
    "settings-pill": (0, "settings.nav.appearance", "tooltip.nav.appearance", False, [
        [S("settings.secPill")],
        [T("settings.pillShowWeather", True), T("settings.pillPet", False)],
        [T("settings.pillAnimate", True)],
        [SL("settings.pillWaveSpeed", 0.42, "100%", child=True), SL("settings.pillWaveDepth", 0.4, "80%", child=True)],
        [T("settings.pillCursorReach", True, child=True)],
        [S("settings.secPillStatus")],
        [T("settings.pillStatusSteam", True), T("settings.pillStatusDownloads", False)],
        [T("settings.pillStatusObs", True)],
        [SL("settings.obsPort", 0.07, "4455", child=True)],
        [SC("settings.obsPassword", "••••••••", child=True)],
        [T("settings.pillStatusVpn", False)],
    ]),
    "settings-expanded": (0, "settings.nav.appearance", "tooltip.nav.appearance", False, [
        [S("settings.secExpanded")],
        [DD("settings.expandedWidget", [t("settings.widget.calendar"), t("settings.widget.clock"), t("settings.widget.aiusage")], 1)],
        [NT("settings.navTabs", NAV_TAB_ITEMS)],
        [BT("", "settings.tab.reset")],
    ]),
    "settings-behavior": (1, "settings.nav.behavior", "tooltip.nav.behavior", False, [
        [S("settings.behavior")],
        [T("settings.remindersEnabled", True), T("settings.autoStart", True)],
        [T("settings.allowNotchDragging", True), T("settings.helloGreeting", False)],
        [S("settings.secAutoHide")],
        [T("settings.hoverExpand", True)],
        [SL("settings.expandDelay", 0.3, "300 ms", child=True)],
        [T("settings.disableAutoClose", False)],
        [T("settings.idleAutoHide", True)],
        [SL("settings.idleAutoHideDelay", 0.4, "2 min", child=True)],
        [S("settings.secNotify")],
        [T("settings.systemNotify", True)],
        [T("settings.autoDismissNotify", True, child=True)],
    ]),
    "settings-capture": (1, "settings.nav.behavior", "tooltip.nav.behavior", False, [
        [S("settings.capture")],
        [N("settings.capture.hint")],
        [HK("settings.capture.areaHotkey", "Ctrl+Shift+A")],
        [HK("settings.capture.fullHotkey", "Ctrl+Shift+F")],
        [HK("settings.capture.ocrHotkey", "Ctrl+Shift+T", focused=True)],
        [T("settings.capture.saveToDisk", True), T("settings.capture.copyToClipboard", True)],
        [TX("settings.capture.folder", "Pictures\\Screenshots")],
        [BT("settings.capture.openFolder", "settings.capture.openFolder.btn")],
        [BT("settings.capture.ocrFile", "settings.capture.ocrFile.btn")],
    ]),
    "settings-ai-usage": (5, "nav.aiUsage", "aiUsage.hint", False, [
        [T("aiUsage.enable", True)],
        [BT("aiUsage.preview", "aiUsage.refresh")],
        [S("aiUsage.connections")],
        [T("Codex", True, lines=[("Connected · Plus plan", "muted")], child=True)],
        [T("Claude Code", True, lines=[("Connected · statusline bridge", "muted")], child=True)],
        [T("Antigravity", False, lines=[("aiUsage.antigravityHint", "muted")], child=True)],
        [ST("Claude bridge", [("Limits updated 2 min ago", "success")], child=True)],
        [S("aiUsage.customize")],
        [RD("aiUsage.order", ["Codex → Claude", "Claude → Codex"], 0)],
        [RD("aiUsage.density", ["aiUsage.comfortable", "aiUsage.compact"], 1)],
        [RD("aiUsage.metric", ["aiUsage.remaining", "aiUsage.usedMetric"], 0)],
        [S("aiUsage.colorsAndBars")],
        [RD("aiUsage.palette", ["aiUsage.customColors", "aiUsage.statusColors"], 0)],
        [TC("Codex", "#00D491", child=True)],
        [TC("Claude", "#D97757", child=True)],
        [N("aiUsage.colorHint")],
    ]),
    "settings-performance": (9, "settings.nav.performance", "tooltip.nav.performance", False, [
        [PR("settings.performance.presets", PRESET_ITEMS, lines=[("settings.performance.presets.hint", "muted")])],
        [T("settings.enableDebugMode", False)],
        [S("settings.secAnim")],
        [T("settings.animationFps.auto", False, lines=[("settings.animationFps.hint", "muted")])],
        [SL("settings.animationFps", 0.22, "144 FPS", child=True)],
        [S("settings.secEffects")],
        [T("settings.enableBlurEffects", True), T("settings.enableShadow", True)],
        [S("settings.secHardware")],
        [DD("settings.gpuPreference", [t("settings.gpuPreference.auto"), t("settings.gpuPreference.igpu"), t("settings.gpuPreference.dgpu")], 0,
            lines=[("settings.gpuPreference.hint", "muted")], badge="settings.badge.restartRequired")],
        [DD("settings.processPriority", [t("settings.processPriority.normal"), t("settings.processPriority.high")], 0)],
    ]),
    "settings-advanced": (8, "settings.nav.advanced", "tooltip.nav.advanced", False, [
        [S("settings.advanced")],
        [T("settings.enableSpotifyLyrics", True)],
        [OR("settings.lyrics.providers", LYRICS)],
        [S("settings.secSubtitles")],
        [T("settings.enableYouTubeSubtitles", True)],
        [T("settings.ignoreYouTubeAutoSubtitles", False, child=True)],
        [OR("settings.subtitlePriority", SUBTITLE)],
    ]),
    "settings-updates": (10, "settings.nav.updates", "tooltip.nav.updates", False, [
        [S("settings.updates")],
        [ST("settings.about.version", [(VERSION, "muted")])],
        [BT("settings.credit.fork", "GitHub ↗")],
        [BT("", "settings.clearCache", style="danger", lines=[("settings.clearCache.hint", "muted")])],
    ]),
}


# ---- the window ---------------------------------------------------------------------------------------------------------------
def sidebar():
    kids = [rect("Sidebar", 0, 0, SIDE, WIN_H, WIN_SIDEBAR), rect("Sidebar/Edge", SIDE - 1, 0, 1, WIN_H, HAIR)]
    kids.append(frame("Brand/Logo", 18, 18, 34, 34, fill=S1, radius=8, clip=True,
                      children=[tx("V", 0, 7.5, "title", ACCENT, w=34, align="CENTER")]))
    kids.append(tx("V-Notch Next", 64, 16, "title", INK))
    kids.append(tx(f"v{VERSION}", 64, 38, "caption", INK3))
    kids.append(frame("Search", 18, 64, SIDE - 36, 32, fill=S2, radius=16, stroke=HAIR, clip=False, children=[
        glyph("Search/icon", ICON_SEARCH, 10, 9, 14, INK3),
        tx(t("settings.searchPlaceholder"), 30, (32 - LH("body")) / 2, "body", INK3, w=SIDE - 36 - 38)]))
    y = 112
    for i, (pid, label, customized, divider) in enumerate(NAV):
        if divider:
            y += 14
        sel = pid == STATE_NAV
        ink = ACCENT_INK if sel else INK
        item = [glyph("Icon", NAV_ICON[pid], 12, 9, 16, ACCENT_INK if sel else INK2),
                tx(t(label), 38, (34 - LH("body")) / 2, "body", ink, w=SIDE - 12 - 38 - 16)]
        if customized:
            item.append(ellipse("Customized", SIDE - 24 - 16, 15, 4, 4, ACCENT_INK if sel else ACCENT))
        kids.append(frame(f"Nav/{pid}", 12, y, SIDE - 24, 34, fill=ACCENT_SOFT if sel else "none", radius=8, clip=False, children=item))
        y += 36
    y += 6
    kids.append(frame("Quit", 12, y, SIDE - 24, 32, fill="none", radius=16, clip=False, children=[
        glyph("Quit/icon", ICON_POWER, 12, 8, 16, DANGER),
        tx(t("settings.quit"), 38, (32 - LH("body")) / 2, "body", DANGER, w=SIDE - 24 - 46)]))
    return kids


def header(heading, subtitle, dirty):
    kids = [tx(t(heading), CX + 4, 16, "heading", INK), tx(t(subtitle), CX + 4, 52, "body", INK2)]
    if dirty:
        label = t("settings.unsaved")
        right = WIN_W - 22
        kids.append(tx(label, right - 160, 27, "caption", WARN, w=160, align="RIGHT"))
        kids.append(ellipse("Unsaved/dot", right - tw(label, SZ["caption"]) - 12, 31, 6, 6, WARN))
    return kids


def footer(dirty):
    kids = [rect("Footer/Rule", SIDE, FOOT_Y, WIN_W - SIDE, 1, HAIR)]
    bw = (CW - 20) / 3
    for i, (label, style) in enumerate([("settings.btn.reset", "secondary"), ("settings.btn.apply", "secondary"),
                                         ("settings.btn.save", "primary")]):
        b = button(t(label), CX + i * (bw + 10), FOOT_Y + 16, bw, 40, kind=style, name=f"Footer/{label.rsplit('.', 1)[1]}")
        if i == 1 and not dirty:
            b["props"]["opacity"] = 0.4
        kids.append(b)
    return kids


def build_state(name):
    nav_idx, heading, subtitle, dirty, blocks = STATES[name]
    global STATE_NAV
    STATE_NAV = NAV[nav_idx][0]
    stack, y = [], 0
    for cols in blocks:
        nodes, h = block(cols, y)
        stack += nodes
        y += h
    viewport = frame("Viewport", CX, VP_Y, CW, VP_H, fill="none", clip=True, children=stack)
    body = frame("Body", 0, 0, WIN_W, WIN_H, fill=WIN_BG, radius=R_LG, stroke=HAIR, clip=True,
                 children=sidebar() + header(heading, subtitle, dirty) + [viewport] + footer(dirty))
    return frame(f"Window/{name}", 0, 0, WIN_W, WIN_H, fill="none", clip=False, children=[body])


STATE_NAV = None
PARTS = {f"Window/{name}": (lambda n=name: build_state(n)) for name in STATES}


def kinds_used():
    return sorted({c["kind"] for _, _, _, _, blocks in STATES.values() for cols in blocks for c in cols})


if __name__ == "__main__":
    ROW_KINDS = ["section", "note", "warning", "toggle", "slider", "dropdown", "radio", "text", "color", "hotkey", "secret",
                 "swatches", "nav-tabs", "order", "presets", "button", "status"]
    missing_kinds = [k for k in ROW_KINDS if k not in kinds_used()]
    print("row kinds not covered:", missing_kinds or "none")
    for key, build in PARTS.items():
        check(build(), out=f"out_{key.split('/')[1]}.png")
    print("keys without a locale value:", sorted(MISSING) or "none")
