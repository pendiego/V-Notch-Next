"""AI usage and Audio mixer pages ("Midnight"). Sources: ui/notch/pages/{ai_usage,audio}.slint, src/widgets/{ai_page,audio_layout}.rs,
src/icon_data.rs (read at import). Page coordinates: DIPs from the body's top-left; the shell nav row covers the top 34 and
content starts at TOP (44). Strings are the English locale strings (Locales/en.json)."""
import os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *
from fcbuild import _n
from theme import *

ICON_FONT = "Segoe Fluent Icons"
SRC = os.path.join(os.path.dirname(os.path.abspath(__file__)), *[".."] * 4, "rust", "crates", "vnotch-app", "src", "icon_data.rs")
_icons = open(SRC, encoding="utf-8").read()
LINE = {"display": 48, "title": 20, "body": 17, "label": 15, "caption": 14}  # line boxes of the type scale, for centring


def const(name):
    s = re.search(r'pub const %s: &str = "([^"]*)";' % name, _icons).group(1)
    return s[3:] if s[:2] in ("F0", "F1") else s


def tc(t, x, cy, role, color=INK, w=None, align="LEFT"):
    """Text centred vertically on cy. x is the left edge (LEFT), the right edge (RIGHT) or the centre (CENTER)."""
    left = {"LEFT": x, "RIGHT": x - (w or 0), "CENTER": x - (w or 0) / 2}[align]
    return tx(t, left, cy - LINE[role] / 2, role, color, w=w, textAlignHorizontal=align)


def glyph(name, ch, cx, cy, size, color):
    """A Fluent icon glyph centred on (cx, cy)."""
    w = round(size * 1.4)
    return _n("text", name, dict(fontSize=size, fontFamily=ICON_FONT, fill=color, textAlignHorizontal="center", textAlignVertical="middle"),
              None, text=ch, x=cx - w / 2, y=cy - w / 2, width=w, height=w)


def fit(name, d, b, x, y, box, color=WHITE):
    """Path with own bounds b=(bx,by,bw,bh) fitted uniformly and centred in a box x box square at (x, y)."""
    k = min(box / b[2], box / b[3]); w, h = b[2] * k, b[3] * k
    # zero-length subpaths pin the vector's bounds to b, so the node box maps exactly onto it
    pin = "M%g %gL%g %gM%g %gL%g %g " % (b[0], b[1], b[0], b[1], b[0] + b[2], b[1] + b[3], b[0] + b[2], b[1] + b[3])
    return _n("vector", name, dict(fill=color), None, path=pin + d, x=x + (box - w) / 2 - b[0], y=y + (box - h) / 2 - b[1], width=w, height=h)


def stroke_path(name, d, x, y, w, h, color, weight):
    return _n("vector", name, dict(fill="none", stroke=color, strokeWeight=weight), None, path=d, x=x, y=y, width=w, height=h)


# ---------------------------------------------------------------- AI usage
REFRESH = ("M19.35,5.83 A9.6,9.6 0 1 0 20.63,16.21 L17.75,14.81 A6.4,6.4 0 1 1 16.90,7.89 Z "
           "M20.4,2.7 Q21.5,1.6 21.5,3.2 L21.5,9 Q21.5,10 20.5,10 L14.7,10 Q13.1,10 14.2,8.9 Z")
REFRESH_B = (2.4, 2.252, 21.5 - 2.4, 21.605 - 2.252)
PROVIDERS = [  # name, logo const, logo bounds (the logo keeps its own shape; it is drawn in INK like the rest of the page)
    ("Codex", "BRAND_CODEX", (0, 0, 24, 24)),
    ("Claude", "BRAND_CLAUDE", (0, 0, 125, 125)),
    ("Antigravity", "BRAND_ANTIGRAVITY", (13.945, 18.445, 97.531 - 13.945, 95.445 - 18.445)),
]
SAMPLE = [(58, 87), (98, 67), (100, 88)]  # % left in the 5 hour and 7 day windows (the page's sample data)
CARD_X, CARD_Y, CARD_W, INSET = (20, 170, 320), 44, 140, 14


def state_fill(pct):
    """Quota bar colour: OK above 30% left, WARN down to 10%, DANGER below."""
    return OK if pct > 30 else WARN if pct > 10 else DANGER


def provider_head(i):
    name, logo, lb = PROVIDERS[i]
    return [fit("Logo/" + name, const(logo), lb, INSET, 13.5, 16, INK),
            tc(name, INSET + 22, 21.5, "label", INK),
            fit("Glyph/Refresh", REFRESH, REFRESH_B, CARD_W - INSET - 12, 15.5, 12, INK2)]


def quota(label, pct, top):
    """A window label and its % left on one line, with a progress bar under it."""
    w = CARD_W - 2 * INSET
    return [tc(label, INSET, top + 7, "caption", INK2),
            tc(f"{pct}% left", INSET + w, top + 7, "caption", INK, w=w, align="RIGHT"),
            progress(INSET, top + 19, w, pct / 100, state_fill(pct), 4, name="Quota/" + label)]


def usage_card(i):
    five, week = SAMPLE[i]
    kids = provider_head(i) + [tx(f"{five}%", INSET, 30, "display", INK, name="Focal")]
    kids += quota("5 hours", five, 84) + quota("7 days", week, 115)
    return card("Card/" + PROVIDERS[i][0], CARD_X[i], CARD_Y, CARD_W, 150, radius=R_LG, children=kids)


def pending_card(i):
    kids = provider_head(i) + [tc("Checking limits\u2026", INSET, 44, "body", INK2),
                               button("Refresh limits", INSET, 60, CARD_W - 2 * INSET, 28, kind="secondary")]
    return card("Card/" + PROVIDERS[i][0], CARD_X[i], CARD_Y, CARD_W, 104, radius=R_LG, children=kids)


def aiusage():
    return frame("Page/aiusage", 0, 0, 480, 206, clip=False, children=[usage_card(i) for i in range(3)])


def aiusage_empty():
    return frame("Page/aiusage-empty", 0, 0, 480, 155, clip=False, children=[pending_card(i) for i in range(3)])


# ---------------------------------------------------------------- Audio mixer
VP_TOP, VP_H = 44, 334
OUT_B, IN_B = (32, 32, 448, 448), (1.335, 1.757, 10.33, 15.679)
ICON_X, NAME_X, SPK_X, SL_X, SL_W, PCT_R, DEV_X, DEV_W = 20, 46, 193, 212, 160, 412, 428, 172
SCROLL_X = 612
APPS = [("Spotify", 0.17), ("Firefox", 0.24), ("Discord", 0.0), ("A very long appl\u2026", 0.38)]


def _slider(x, cy, w, value, fill, knob, d=14):
    """Thin track, fill up to value (0..1), round knob; cy = vertical centre."""
    fw = w * value
    kids = [rect("Track", 0, d / 2 - 2, w, 4, TRACK, 2)]
    if fw > 0:
        kids.append(rect("Fill", 0, d / 2 - 2, fw, 4, fill, 2))
    kids.append(ellipse("Thumb", fw - d / 2, 0, d, d, knob))
    return frame("Slider", x, cy - d / 2, w, d, clip=False, children=kids)


def section(title, cy, captions=()):
    """A group label with its disclosure triangle, and column captions on the same line."""
    kids = [_n("vector", "Chevron", dict(fill=INK2), None, path="M0,0 L8,0 L4,5 Z", x=ICON_X, y=cy - 2.5, width=8, height=5),
            tc(title, 36, cy, "title", INK, w=200)]
    return kids + [tc(t, cx, cy, "caption", INK3, w=120, align="CENTER") for t, cx in captions]


def mixer_row(kind, label, cy, level, device, interactive):
    """kind 0 output, 1 input, 2 application. A row at 0% is muted: dimmed, with the mute glyph."""
    muted = level == 0
    ink, icon_ink = (INK3, INK3) if muted else (INK, INK2)
    if kind == 0:
        ic = fit("Icon/Output", const("AUDIO_OUTPUT"), OUT_B, ICON_X, cy - 9, 18, icon_ink)
        pic = fit("Icon/Device", const("AUDIO_OUTPUT"), OUT_B, 10, 7, 14, INK2)
    elif kind == 1:
        ic = fit("Icon/Input", const("AUDIO_INPUT"), IN_B, ICON_X, cy - 9, 18, icon_ink)
        pic = fit("Icon/Device", const("AUDIO_INPUT"), IN_B, 10, 7, 14, INK2)
    else:
        ic = glyph("Icon/App", "\ue71d", ICON_X + 9, cy, 16, icon_ink)
        pic = glyph("Icon/Redirect", "\ue898", 17, 14, 13, INK2)
    field = frame("Field/Device", DEV_X, cy - 14, DEV_W, 28, fill=S2, radius=R_SM, clip=False, children=[
        pic, tc(device, 30, 14, "body", INK if interactive else INK2, w=118),
        stroke_path("Chevron", "M0,0 L4,4 L8,0", DEV_W - 22, 12, 8, 4, INK2, 1.3)])
    return [ic, tc(label, NAME_X, cy, "body", ink, w=122),
            glyph("Glyph/Speaker", "\ue74f" if muted else "\ue767", SPK_X, cy, 14, icon_ink),
            _slider(SL_X, cy, SL_W, level, INK3 if muted else ACCENT, INK3 if muted else WHITE),
            tc(f"{round(level * 100)}%", PCT_R, cy, "body", ink, w=40, align="RIGHT"),
            field]


def audiomixer():
    Y = lambda y: y - VP_TOP  # rows are placed in page coordinates and moved into the clipped viewport
    kids = section("System", Y(66), [("Volume", SL_X + SL_W / 2), ("Device", DEV_X + DEV_W / 2)])
    kids += mixer_row(0, "Output", Y(98), 0.64, "Speakers (Real\u2026", True)
    kids += mixer_row(1, "Input", Y(134), 0.90, "Microphone (\u2026", True)
    kids += section("Applications", Y(186), [("Redirect audio to", DEV_X + DEV_W / 2)])
    for i, (label, level) in enumerate(APPS):
        kids += mixer_row(2, label, Y(218 + 36 * i), level, "No redirect", False)
    view = frame("Viewport", 0, VP_TOP, 620, VP_H, clip=True, children=kids)
    track = rect("Scrollbar/track", SCROLL_X, VP_TOP, 3, VP_H, "#ffffff0f", 1.5)
    thumb = rect("Scrollbar/thumb", SCROLL_X, VP_TOP + 8, 3, 120, "#ffffff40", 1.5)
    return frame("Page/audiomixer", 0, 0, 620, 378, clip=False, children=[view, track, thumb])


PARTS = {"Page/aiusage": aiusage, "Page/aiusage-empty": aiusage_empty, "Page/audiomixer": audiomixer}

if __name__ == "__main__":
    for k, f in PARTS.items():
        check(f(), out="out_%s.png" % k.split("/")[1])
