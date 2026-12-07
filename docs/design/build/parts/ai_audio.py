"""AI usage and Audio mixer pages. Sources: ui/notch/pages/{ai_usage,audio}.slint, src/widgets/{ai_page,audio_layout,audio_paint}.rs.
Page coordinates (DIPs, origin = notch body top-left, the nav row covers the top 34)."""
import os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *
from fcbuild import _n

BOLD_FONT = "Segoe UI"  # the variable window font has no bold instance in FigCraft; Segoe UI does
ICON_FONT = "Segoe Fluent Icons"
SRC = os.path.join(os.path.dirname(os.path.abspath(__file__)), *[".."] * 4, "rust", "crates", "vnotch-app", "src", "icon_data.rs")
_icons = open(SRC, encoding="utf-8").read()

def const(name):
    s = re.search(r'pub const %s: &str = "([^"]*)";' % name, _icons).group(1)
    return s[3:] if s[:2] in ("F0", "F1") else s

DIM9, DIM6, DIMB = "#ffffff99", "#ffffff66", "#ffffffb3"

def ctext(t, x, cy, size, color=WHITE, weight=700, align="left", w=None, family=None, name=None):
    """Text vertically centred on cy. align left: x = left edge; right: x = right edge; center: x = centre."""
    w = w or 260
    h = round(size * 1.6)
    left = x if align == "left" else (x - w if align == "right" else x - w / 2)
    return _n("text", name or t[:24], dict(fontSize=size, fontWeight=weight, fontFamily=family or (BOLD_FONT if weight >= 600 else FONT), fill=color,
              textAlignHorizontal=align, textAlignVertical="middle"), None, text=t, x=left, y=cy - h / 2, width=w, height=h)

def fit(name, d, b, x, y, box, color=WHITE):
    """Path with own bounds b=(bx,by,bw,bh) fitted uniformly and centred in a box x box square at (x, y)."""
    k = min(box / b[2], box / b[3]); w, h = b[2] * k, b[3] * k
    # zero-length subpaths pin the vector's bounds to b, so the node box maps exactly onto it
    pin = "M%g %gL%g %gM%g %gL%g %g " % (b[0], b[1], b[0], b[1], b[0] + b[2], b[1] + b[3], b[0] + b[2], b[1] + b[3])
    return _n("vector", name, dict(fill=color), None, path=pin + d, x=x + (box - w) / 2 - b[0], y=y + (box - h) / 2 - b[1], width=w, height=h)

def stroke_path(name, d, x, y, w, h, color, weight):
    return _n("vector", name, dict(fill="none", stroke=color, strokeWeight=weight), None, path=d, x=x, y=y, width=w, height=h)

# ---------------------------------------------------------------- AI usage
PANE_LEFTS, PANE_W, DIVIDERS = (23.6, 177.2, 330.8), 125.6, (163.2, 316.8)
REFRESH = ("M19.35,5.83 A9.6,9.6 0 1 0 20.63,16.21 L17.75,14.81 A6.4,6.4 0 1 1 16.90,7.89 Z "
           "M20.4,2.7 Q21.5,1.6 21.5,3.2 L21.5,9 Q21.5,10 20.5,10 L14.7,10 Q13.1,10 14.2,8.9 Z")
REFRESH_B = (2.4, 2.252, 21.5 - 2.4, 21.605 - 2.252)
PROVIDERS = [  # name, logo const, logo bounds, bar colour
    ("Codex", "BRAND_CODEX", (0, 0, 24, 24), "#00d491"),
    ("Claude", "BRAND_CLAUDE", (0, 0, 125, 125), "#d97757"),
    ("Antigravity", "BRAND_ANTIGRAVITY", (13.945, 18.445, 97.531 - 13.945, 95.445 - 18.445), "#4d8bff"),
]
SAMPLE = [  # (label, percent, reset, fill) x2 per provider
    [("5 hours", "58% left", "2 hr 14 min", 58), ("7 days", "87% left", "Thu 4:21 PM", 87)],
    [("5 hours", "98% left", "4 hr 8 min", 98), ("7 days", "67% left", "Wed 4:21 PM", 67)],
    [("5 hours", "100% left", "3 hr 0 min", 100), ("7 days", "88% left", "Sat 4:21 PM", 88)],
]

def ai_header(i, left):
    name, logo, lb, _ = PROVIDERS[i]
    return [fit("Logo/" + name, const(logo), lb, left + 7.4 - 10.5, 50 - 10.5, 21),
            ctext(name, left + 24, 50, 14, name="Title"),
            fit("Glyph/Refresh", REFRESH, REFRESH_B, left + PANE_W - 20, 44, 12, DIM9)]

def ai_row(label, percent, reset, fillp, top, line, psize, color, left):
    mid, reset_top = top + line / 2, top + line + 1
    if len(percent) > 8: psize -= 2  # the real page shrinks a long percentage to fit beside its label
    bar = reset_top + 13 + 6
    kids = [ctext(label, left, mid, 13, DIMB, name="Label"),
            ctext(percent, left + PANE_W, mid, psize, WHITE, align="right", w=PANE_W, name="Percent"),
            ctext(reset, left, reset_top + 6.5, 12, DIM6, name="Reset"),
            rect("Bar/track", left, bar, PANE_W, 5, "#ffffff1c", 2.5)]
    if fillp > 0:
        kids.append(rect("Bar/fill", left, bar, PANE_W * fillp / 100, 5, color, 2.5))
    return frame("Row/" + label, 0, 0, 480, bar + 5, clip=False, children=kids), bar + 5

def card(i, left, bottom, kids):
    return frame("Pane/" + PROVIDERS[i][0], 0, 0, 480, bottom + 10, clip=False, children=[
        rect("Card", left - 10, 66, PANE_W + 20, bottom + 10 - 66, "#121214", 22)] + kids)

def aiusage():
    panes = []
    for i, left in enumerate(PANE_LEFTS):
        rows, top = [], 76
        for lab, pct, rst, f in SAMPLE[i]:
            row, end = ai_row(lab, pct, rst, f, top, 30 if top == 76 else 20, 18 if top == 76 else 14, PROVIDERS[i][3], left)
            rows.append(row); top = end + 12
        panes.append(card(i, left, 188, ai_header(i, left) + rows))
    divs = [rect("Divider", x, 38, 1, 150, "#ffffff1f", 0.5) for x in DIVIDERS]
    return frame("Page/aiusage", 0, 0, 480, 206, clip=False, children=[c for p in panes for c in p["children"][:1]] + divs + [c for p in panes for c in p["children"][1:]])

def aiusage_empty():
    kids, cards = [], []
    for i, left in enumerate(PANE_LEFTS):
        cards.append(rect("Card/" + PROVIDERS[i][0], left - 10, 66, PANE_W + 20, 147 - 66, "#121214", 22))
        kids += ai_header(i, left)
        kids.append(ctext("Checking limits...", left, 76 + 8.5, 13, DIMB, name="Status"))
        kids.append(frame("Button/Refresh limits", left, 107, 90, 30, "#ffffff26", 15, children=[
            ctext("Refresh limits", 45, 15, 13, WHITE, align="center", w=90)]))
    divs = [rect("Divider", x, 38, 1, 137 - 38, "#ffffff1f", 0.5) for x in DIVIDERS]
    return frame("Page/aiusage-empty", 0, 0, 480, 155, clip=False, children=cards + divs + kids)

# ---------------------------------------------------------------- Audio mixer
VP_TOP, VP_H = 48.5, 304
OUT_B, IN_B = (32, 32, 448, 448), (1.335, 1.757, 10.33, 15.679)
ACCENT = "#8ea2ff"

def glyph(name, ch, cx, cy, size, color):
    w = round(size * 1.4)
    return _n("text", name, dict(fontSize=size, fontFamily=ICON_FONT, fill=color, textAlignHorizontal="center", textAlignVertical="middle"),
              None, text=ch, x=cx - w / 2, y=cy - w / 2, width=w, height=w)

def header(title, y, volume=None, device="Device", name=None):
    kids = [_n("vector", "Chevron", dict(fill=DIM9), None, path="M0,0 L8,0 L4,5 Z", x=19, y=y - 2.5, width=8, height=5),
            ctext(title, 34.7, y, 17, name="Title")]
    if volume:
        kids.append(ctext(volume, 296, y, 13, DIM9, align="center", w=120, name="Volume"))
    kids.append(ctext(device, 508, y, 13, DIM9, align="center", w=160, name="Device"))
    return frame("Header/" + (name or title), 0, 0, 620, 304, clip=False, children=kids)

def row(kind, label, y, level, pill, interactive):
    thumb = 238.8 + level * 125 + 7.5
    muted = level == 0
    if kind == 0:
        ic, pic = fit("Icon/Output", const("AUDIO_OUTPUT"), OUT_B, 18, y - 9, 18), fit("Icon", const("AUDIO_OUTPUT"), OUT_B, 9, 7.5, 13, DIM9)
    elif kind == 1:
        ic, pic = fit("Icon/Input", const("AUDIO_INPUT"), IN_B, 18, y - 9, 18), fit("Icon", const("AUDIO_INPUT"), IN_B, 9, 7.5, 13, DIM9)
    else:
        ic, pic = glyph("Icon/App", "\ue71d", 28, y, 15, WHITE), glyph("Icon/Redirect", "\ue898", 15.5, 14, 13, DIM9)
    pill_kids = [pic, ctext(pill, 28, 14, 12.5, WHITE if interactive else DIM9, w=120, name="Label")]
    if interactive:
        pill_kids.append(stroke_path("Caret", "M0,0 L4,4 L8,0 M0,6 L4,2 L8,6", 145, 11, 8, 6, DIM9, 1.3))
    return frame("Row/" + label, 0, 0, 620, 378, clip=False, children=[
        ic, ctext(label, 45, y, 15, name="Label"),
        glyph("Glyph/Speaker", "\ue74f" if muted else "\ue767", 222, y, 14, DIM9),
        rect("Slider/track", 238.8, y - 2, 140, 4, "#ffffff26", 2),
        rect("Slider/fill", 238.8, y - 2, thumb - 238.8, 4, ACCENT, 2),
        ellipse("Slider/thumb", thumb - 7.5, y - 7.5, 15, 15, WHITE),
        ctext(f"{round(level * 100)}%", 423.7, y, 14, DIM9, align="right", w=60, name="Percent"),
        frame("Pill/Device", 428, y - 14, 160, 28, "#1c1c1e", 6, stroke="#ffffff0f", children=pill_kids)])

def audiomixer():
    o = -VP_TOP  # viewport-relative y
    sys_rows = [(0, "Output", 92.9, 0.64, "Speakers (Real\u2026", True), (1, "Input", 134.9, 0.90, "Microphone (\u2026", True)]
    apps = [("Spotify", 0.17), ("Firefox", 0.24), ("Discord", 0.0), ("A very long appl\u2026", 0.38)]
    rows = [row(k, l, y + o, lv, p, it) for k, l, y, lv, p, it in sys_rows]
    rows += [row(2, l, 214.3 + 42 * i + o, lv, "No redirect", False) for i, (l, lv) in enumerate(apps)]
    hs = [header("System", 57.2 + o, "Volume", "Device"), header("Applications", 178.6 + o, None, "Redirect audio to")]
    view = frame("Viewport", 0, VP_TOP, 620, VP_H, clip=True, children=hs + rows)
    return frame("Page/audiomixer", 0, 0, 620, 378, clip=False, children=[view, rect("Scrollbar/thumb", 596, 50.5, 5, 140, "#ffffff59", 2.5)])

PARTS = {"Page/aiusage": aiusage, "Page/aiusage-empty": aiusage_empty, "Page/audiomixer": audiomixer}

if __name__ == "__main__":
    for k, f in PARTS.items():
        check(f(), out="out_%s.png" % k.split("/")[1])
