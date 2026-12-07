"""Folded pill kinds (Pill/<kind>) of the notch board: black liquid silhouette + content, from gfx/pill.rs, notch_ui/geometry.rs
and the widgets/* painters. All coordinates are DIPs (1x) inside the frame; the body starts at x = bl (17 = flare width)."""
import math, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *
from fcbuild import _n
from svgpathtools import parse_path

H = 34.0                    # collapsed notch height (settings default)
R = 0.45 * H                # bottom corner radius (pill_radius_percent 45)
EAR_W, EAR_H = 17.0, 16.0   # EAR_WIDTH_DIP / EAR_HEIGHT_DIP
ROOM = 6.4                  # EDGE_ROOM_DIP
INSET, GLYPH = 16.0, 24.8
READ, ICON, ORANGE, ORANGE_L = "#ffffff9e", "#ffffffda", "#ff9f0a", "#ff9f0abf"
MICC, CAMC, REDC, CLOUD = "#01d492", "#ff8904", "#ff453a", "#f4f7ff"
BOLD = "Segoe UI"
WIDTH = dict(idle=171.5, charging=231.0, music=306.0, sensors=413.0, timer=282.0, privacy=223.0, voice=269.0,
             recording=299.0, download=364.0, pet=217.0, garland=171.4, ai=340.0)

_ICON = os.path.join(os.path.dirname(os.path.abspath(__file__)), *[".."] * 4, "rust", "crates", "vnotch-app", "src", "icon_data.rs")
_src = open(_ICON, encoding="utf8").read()
def _brand(n): return re.sub(r"^F[01] ", "", re.search(r"pub const %s: &str = \"([^\"]*)\";" % n, _src).group(1))
BRANDS = {n: _brand(n) for n in ("BRAND_CODEX", "BRAND_CLAUDE", "BRAND_ANTIGRAVITY")}

CLOUD_D = "M7,15 A4,4 0 0 1 7.3,7.05 A5.5,5.5 0 0 1 17.6,8.4 A3.8,3.8 0 0 1 17.5,15 Z"
RING_D = "M0,12 A12,12 0 1 0 24,12 A12,12 0 1 0 0,12 Z M4.6,12 A7.4,7.4 0 1 1 19.4,12 A7.4,7.4 0 1 1 4.6,12 Z"
CPU_D = ("M4.5,2.5 H15.5 Q17.5,2.5 17.5,4.5 V15.5 Q17.5,17.5 15.5,17.5 H4.5 Q2.5,17.5 2.5,15.5 V4.5 Q2.5,2.5 4.5,2.5 Z "
         "M5.5,6.5 H14.5 V13.5 H5.5 Z M5,0 V2.5 M9.5,0 V2.5 M14,0 V2.5 M5,17.5 V20 M9.5,17.5 V20 M14,17.5 V20 "
         "M0,5.5 H2.5 M0,9.5 H2.5 M0,13.5 H2.5 M17.5,5.5 H20 M17.5,9.5 H20 M17.5,13.5 H20")
RAM_D = ("M1,1.5 H19 V9.5 H1 Z M4.5,4 V8 M8.5,4 V8 M11.5,4 V8 M15.5,4 V8 M3,9.5 V13 M6.5,9.5 V13 M10,9.5 V13 "
         "M13.5,9.5 V13 M17,9.5 V13")
ARROW_D = "M12 17V3 M6 11l6 6 6-6 M19 21H5"

# ---- text ----------------------------------------------------------------------------------------------------------
_CH = {c: 0.58 for c in "0123456789"} | {":": .27, ".": .27, " ": .26, "%": .84, "°": .42, "·": .27, "/": .4, "-": .33, "M": .86,
                                          "B": .66, "G": .72, "P": .62, "S": .6, "R": .66, "p": .6, "s": .45, "t": .4, "r": .4, "e": .56}
def tw(t, size): return size * sum(_CH.get(c, .56) for c in t) * 1.04

def label(t, x, cy, size=14.0, color="#ffffff", align="left", w=None, bold=True, drop=0.5, name=None):
    """One line, vertically centred on cy + drop. x is the left edge, centre or right edge by `align`."""
    w = w or tw(t, size) * 1.3 + 12
    left = {"left": x, "center": x - w / 2, "right": x - w}[align]
    h = size * 1.4
    kw = dict(fontFamily=BOLD) if bold else {}
    n = text(t, left, cy + drop - h / 2, size=size, color=color, weight=700 if bold else 400, w=w, name=name or t[:24],
             textAlign=align, textAlignVertical="middle", **kw)
    n["height"] = h
    return n

# ---- vectors ---------------------------------------------------------------------------------------------------------
def vec(name, d, fill=None, stroke=None, sw=None, cap=None):
    """Path in frame DIP coordinates; the node is sized to the path bounds (the CLI stretches a path to its box)."""
    p = parse_path(d); x0, x1, y0, y1 = p.bbox(); d = p.translated(complex(-x0, -y0)).d()
    props = dict(fill=fill or "none", stroke=stroke, strokeWeight=sw, strokeCap=cap)
    return _n("vector", name, props, None, path=d, x=x0, y=y0, width=max(x1 - x0, 0.01), height=max(y1 - y0, 0.01))

def glyph(name, d, x, y, f, fill=None, stroke=None, sw=None, cx=False):
    """Path on its own canvas, f DIPs per unit, canvas origin at (x, y) (or its bounds centred on (x, y) when cx)."""
    p = parse_path(d); x0, x1, y0, y1 = p.bbox(); d = p.translated(complex(-x0, -y0)).d()
    if cx: x, y = x - (x1 - x0) * f / 2 - x0 * f, y - (y1 - y0) * f / 2 - y0 * f
    props = dict(fill=fill or "none", stroke=stroke, strokeWeight=sw)
    return _n("vector", name, props, None, path=d, x=x + x0 * f, y=y + y0 * f, width=max((x1 - x0) * f, .01), height=max((y1 - y0) * f, .01))

def dot(name, cx, cy, r, fill): return ellipse(name, cx - r, cy - r, 2 * r, 2 * r, fill)

def arc_d(cx, cy, r, frac):
    if frac >= .999: return f"M{cx:.2f},{cy - r:.2f} A{r:.2f},{r:.2f} 0 1 1 {cx:.2f},{cy + r:.2f} A{r:.2f},{r:.2f} 0 1 1 {cx:.2f},{cy - r:.2f}"
    a = frac * 2 * math.pi
    return f"M{cx:.2f},{cy - r:.2f} A{r:.2f},{r:.2f} 0 {int(frac > .5)} 1 {cx + r * math.sin(a):.2f},{cy - r * math.cos(a):.2f}"

# ---- silhouette (gfx/pill.rs PillEdge) -------------------------------------------------------------------------------
def _lift(x, bl, W, ripple, r, flat):
    if flat: return 0.0
    t = min(max(min(x - bl - r, bl + W - r - x) / max(r, 1.0), 0.0), 1.0)
    env = t * t * (3 - 2 * t)
    if ripple is None: return -2.6 * math.sin(2 * math.pi / 76 * (x - bl) - 0.37) * env
    return 2.2 * (math.sin(2 * math.pi / 21.25 * (x - bl) + ripple) - 1) * env

def silhouette(bl, W, bottom=H, ripple=None, r=R, flat=False):
    if ripple is not None: bottom += 2.0
    right, r = bl + W, min(r, W / 2, bottom)
    pts = [(bl, 0.0), (right, 0.0)]
    pts += [(right - r + r * math.cos(math.pi / 2 * i / 10), bottom - r + r * math.sin(math.pi / 2 * i / 10)) for i in range(11)]
    x = right - r
    while x > bl + r + 1e-9:
        x = max(x - 2.0, bl + r)
        pts.append((x, bottom - _lift(x, bl, W, ripple, r, flat)))
    pts += [(bl + r + r * math.cos(math.pi / 2 + math.pi / 2 * i / 10), bottom - r + r * math.sin(math.pi / 2 + math.pi / 2 * i / 10)) for i in range(11)]
    return "M" + " L".join(f"{x:.2f},{y:.2f}" for x, y in pts) + " Z"

def ear(side, edge):
    """Flare joining the body to the screen edge: the corner of a 17x16 box minus a quarter ellipse."""
    if side == "l":
        cx = edge - EAR_W
        pts = [(edge - EAR_W, 0), (edge, 0)] + [(cx + EAR_W * math.cos(-math.pi / 2 * i / 20), EAR_H + EAR_H * math.sin(-math.pi / 2 * i / 20)) for i in range(21)]
    else:
        cx = edge + EAR_W
        pts = [(edge + EAR_W, 0), (edge, 0)] + [(cx + EAR_W * math.cos(math.pi + math.pi / 2 * i / 20), EAR_H + EAR_H * math.sin(math.pi + math.pi / 2 * i / 20)) for i in range(21)]
    return "M" + " L".join(f"{x:.2f},{y:.2f}" for x, y in pts) + " Z"

def pill(name, W, kids, ears=True, fh=H + ROOM, bottom=H, ripple=None, r=R, flat=False, sil=True):
    bl = EAR_W if ears else 0.0
    out = []
    if sil:
        out.append(vec("Silhouette", silhouette(bl, W, bottom, ripple, r, flat), fill=BLACK))
    if ears:
        out += [vec("Ear/left", ear("l", bl), fill=BLACK), vec("Ear/right", ear("r", bl + W), fill=BLACK)]
    return frame(name, 0, 0, W + 2 * bl, fh, children=out + kids)

# ---- shared content ----------------------------------------------------------------------------------------------------
MID = H / 2
def weather(x, mid=MID):
    top = mid - GLYPH / 2 + (12 - 11.0) / 24 * GLYPH - 1.4
    f = GLYPH / 24
    return [glyph("Weather/cloud", CLOUD_D, x, top, f, fill=CLOUD)] + [
        dot("Weather/drop", x + dx * f, top + 19.3 * f, 1.1 * f, CLOUD) for dx in (8.5, 12.0, 15.5)]

def dots(temp_left, mid=MID):
    out = []
    for nm, col, c in (("Camera", CAMC, temp_left - 11), ("Mic", MICC, temp_left - 11 - 12.6)):
        for o, a in ((3.4, "12"), (2.0, "14"), (0.9, "1a")):
            out.append(dot(f"{nm} glow", c, mid + .7, 4 + o, col + a))
        out.append(dot(f"Dot/{nm}", c, mid + .7, 4, col))
    return out

def lay(items, x0=None, cx=None):
    """items: (width, gap after, fn(x) -> [nodes]); returns nodes and the x where the last item starts."""
    total = sum(w for w, _, _ in items) + sum(g for _, g, _ in items[:-1])
    x = cx - total / 2 if cx is not None else x0
    out, last = [], x
    for w, g, fn in items:
        out += fn(x); last = x; x += w + g
    return out, last

def txt(t, size=14.0, color="#ffffff", bold=True, drop=0.5):
    return (tw(t, size), lambda x: [label(t, x, MID, size, color, bold=bold, drop=drop)])

def item(t, gap, **k):
    w, fn = txt(t, **k); return (w, gap, fn)

def ends(bl, W, glyph_on=True, temp="0°"):
    k = [label(temp, bl + W - INSET + 1.0, MID, align="right", name="Temperature")]
    return (weather(bl + INSET - 1.1) if glyph_on else []) + k

# ---- kinds -----------------------------------------------------------------------------------------------------------------
def idle(extra=()):
    W, bl = WIDTH["idle"], EAR_W
    return pill("Pill/idle", W, ends(bl, W) + [label("15:48", bl + W / 2 - .7, MID, align="center", name="Clock")])

def privacy():
    W, bl = WIDTH["privacy"], EAR_W
    tl = bl + W - INSET + 1.0 - tw("0°", 14)
    return pill("Pill/privacy", W, ends(bl, W) + [label("15:48", bl + W / 2 - .7, MID, align="center", name="Clock")] + dots(tl))

def battery(x, mid, ratio=.82):
    rim, body = "#737373", (21.7, 12.6)
    top = mid - body[1] / 2
    return frame("Battery", x, top, body[0] + 2.3, body[1], children=[
        rect("Rim", 0, 0, body[0], body[1], rim, 3.5), rect("Inner", 1.14, 1.14, body[0] - 2.28, body[1] - 2.28, BLACK, 2.36),
        rect("Fill", 2.3, 2.3, (body[0] - 4.6) * ratio, body[1] - 4.6, "#ffffff", 1.2),
        rect("Nub", body[0], body[1] / 2 - 2.3, 2.3, 4.6, rim, 1.15)], clip=False)

def charging():
    W, bl = WIDTH["charging"], EAR_W
    items = [item("15:48", 8.6), (24.0, 5.9, lambda x: [battery(x, MID + .7)]), item("82%", 0, size=13.0, drop=-0.6)]
    row, _ = lay(items, cx=bl + W / 2 - .7)
    return pill("Pill/charging", W, ends(bl, W) + row)

def sunset():
    return frame("Artwork", 0, 0, 25, 25, radius=7, children=[
        rect("Sky top", 0, 0, 25, 9, "#f67a42"), rect("Sky mid", 0, 9, 25, 8, "#e9406a"), rect("Sky low", 0, 17, 25, 8, "#6c2a8c"),
        dot("Sun", 12.5, 13.2, 5.4, "#fccd92"), rect("Band", 0, 14.4, 25, .9, "#1b1062", opacity=.46), rect("Band", 0, 16.0, 25, .9, "#1b1062", opacity=.46),
        vec("Hills", "M0,20.2 L6.2,16.4 L12.5,19.7 L18.7,17.3 L25,19.8 L25,25 L0,25 Z", fill="#1d0e4c")])

def music():
    W, bl = WIDTH["music"], EAR_W
    cx = bl + W / 2
    art = sunset(); art["x"], art["y"] = bl + 9.2, (H - 25) / 2 + .6
    ox = bl + W - 40
    bars = [rect(f"Bar {i + 1}", ox + 6.86 * i, 9.2 + 8.5 - h * 17 / 2, 3.43, h * 17, "#cf5171", 1.715)
            for i, h in enumerate((.568, .836, .702, .836))]
    kids = [art, label("15:48", cx - 27.7, MID, align="center", name="Clock")] + weather(cx - .2) + [
        label("0°", cx + 38.4, MID, align="right", name="Temperature")] + bars
    return pill("Pill/music", W, kids, fh=44.0, ripple=2.90)

def sensors():
    W, bl = WIDTH["sensors"], EAR_W
    rd = dict(size=12.5, color=READ)
    items = [(GLYPH, 7.0, lambda x: weather(x)), item("15:48", 14.4),
             (11.4, 4.2, lambda x: [glyph("CPU", CPU_D, x, MID - 5.7 + .6, .57, stroke=ICON, sw=1.0)]), item("23%", 9.8, **rd),
             (11.4, 4.2, lambda x: [glyph("RAM", RAM_D, x, MID - 4 + .6, .57, stroke=ICON, sw=1.0)]), item("61%", 35.2, **rd), item("0°", 0)]
    row, tl = lay(items, cx=bl + W / 2)
    return pill("Pill/sensors", W, row + dots(tl))

def timer():
    W, bl = WIDTH["timer"], EAR_W
    ring = (14.9, 6.2, lambda x: [glyph("Ring", RING_D, x, MID - 7.45, 14.9 / 24, fill=ORANGE)])
    items = [item("Report", 6.2, size=13.0, color=ORANGE_L), ring, item("24:59", 11.8, size=13.3, color=ORANGE), item("15:48", 0, size=13.8)]
    row, _ = lay(items, cx=bl + W / 2 - 1.4)
    return pill("Pill/timer", W, ends(bl, W) + row)

def ai_ring(x, mid, frac, rgb, logo):
    cx = x + 9; r = (18 - 2.4) / 2
    d = BRANDS[logo]
    lg = glyph(f"Logo {logo[6:].title()}", d, cx, mid, 1.0, fill=ICON, cx=True)
    x0, x1, y0, y1 = parse_path(d).bbox(); k = 9.6 / max(x1 - x0, y1 - y0)
    lg = glyph(f"Logo {logo[6:].title()}", d, cx, mid, k, fill=ICON, cx=True)
    return [vec("Track", arc_d(cx, mid, r, 1.0), stroke="#ffffff30", sw=2.4),
            vec("Usage", arc_d(cx, mid, r, frac), stroke=rgb, sw=2.4), lg]

def ai():
    W, bl = WIDTH["ai"], EAR_W
    rd = dict(size=12.5, color=READ)
    items = [(GLYPH, 7.0, lambda x: weather(x)), item("15:48", 14.4)]
    for pc, rgb, logo, last in ((73, "#ff5a1f", "BRAND_CLAUDE", 0), (21, "#00d491", "BRAND_CODEX", 0), (52, "#4d8bff", "BRAND_ANTIGRAVITY", 1)):
        items.append((18.0, 3.6, lambda x, p=pc, c=rgb, l=logo: ai_ring(x, MID, p / 100, c, l)))
        items.append(item(f"{pc}%", 9.7 if last else 12.0, **rd))
    items.append(item("0°", 0))
    row, _ = lay(items, cx=bl + W / 2)
    return pill("Pill/ai", W, row)

def voice():
    W, bl = WIDTH["voice"], EAR_W
    row = MID + 2.4
    mic = [rect("Mic capsule", bl + 19.4, 12.6, 4.6, 8.5, None, 2.3, stroke=REDC, strokeWeight=1.14)]
    arc = [(bl + 21.7 + 4.93 * math.cos(math.pi * i / 8), 17.6 + 4.93 * math.sin(math.pi * i / 8)) for i in range(9)]
    mic.append(vec("Mic stand", "M" + " L".join(f"{x:.2f},{y:.2f}" for x, y in arc) + f" M{bl + 21.7:.2f},22.53 L{bl + 21.7:.2f},26.1", stroke=REDC, sw=1.14, cap="round"))
    bars = [rect("Level bar", bl + x - 1.715, row - h / 2, 3.43, h, REDC, 1.715)
            for x, h in ((40.5, 10.3), (47.4, 14.9), (54.4, 18.3), (61.3, 14.9), (68.3, 10.3))]
    cx, cy = bl + W - 55.9, row
    cross = vec("Cancel", f"M{cx - 4.5},{cy - 4.5} L{cx + 4.5},{cy + 4.5} M{cx + 4.5},{cy - 4.5} L{cx - 4.5},{cy + 4.5}", stroke="#969696", sw=1.14)
    dx = bl + W - 19.9
    stop = frame("Button/Stop", dx - 13.7, row - 13.7, 27.4, 27.4, radius=13.7, fill="#1f1f1f", children=[rect("Square", 9.15, 9.15, 9.1, 9.1, REDC, 2)])
    return pill("Pill/voice", W, mic + bars + [label("0:07", bl + 78.4, row, name="Time"), cross, stop])

def recording():
    W, bl = WIDTH["recording"], EAR_W
    row = MID + 1.0
    c = bl + INSET + 5.7
    rec = [dot("Glow", c, row, r, "#ae2f28" + a) for r, a in ((8.6, "14"), (7.6, "24"), (6.6, "38"))] + [dot("Rec dot", c, row, 5.7, "#ae2f28")]
    ox, oy = bl + W - 92.5 - 6.55, row - 6.55
    d, g, parts = 2.4, 1.6, []
    for (ax, ay), (bx, by) in zip([(0, 0), (12, 0), (12, 11.6), (0, 11.6)], [(12, 0), (12, 11.6), (0, 11.6), (0, 0)]):
        ln = math.hypot(bx - ax, by - ay); t = 0
        while t < ln:
            e = min(t + d, ln)
            parts.append(f"M{ox + ax + (bx - ax) * t / ln:.2f},{oy + ay + (by - ay) * t / ln:.2f} L{ox + ax + (bx - ax) * e / ln:.2f},{oy + ay + (by - ay) * e / ln:.2f}")
            t += d + g
    region = [vec("Region dashes", " ".join(parts), stroke="#9e9e9e", sw=1.14),
              vec("Region pointer", f"M{ox + 6.6},{oy + 5.3} L{ox + 12.8},{oy + 9.6} L{ox + 8.6},{oy + 11.7} Z", stroke="#9e9e9e", sw=1.14)]
    sl = bl + W - 3.9 - 64
    stop = frame("Button/Stop", sl, row - 13.7, 64, 27.4, radius=13.7, fill="#ff453a33", children=[
        rect("Square", 13.9 - 4.55, 13.7 - 4.55, 9.1, 9.1, REDC, 2), label("Stop", 25.2, 13.7, 12.0, "#ff6b61", name="Stop label")])
    return pill("Pill/recording", W, rec + [label("1:24", bl + 39.0, row, name="Time"),
                label("MP4", bl + W - 118.5, row, 12.0, "#616161", align="right", name="Format")] + region + [stop])

def download():
    W, bl = WIDTH["download"], EAR_W
    rx, ry = bl + 25.7, MID + 1.0
    f = .57
    kids = [vec("Ring track", arc_d(rx, ry, 11.1, 1.0), stroke="#262626", sw=1.7),
            vec("Ring progress", arc_d(rx, ry, 11.1, .18), stroke="#8ea2ff", sw=1.7, cap="round"),
            glyph("Arrow", ARROW_D, rx, ry + .85, f, stroke="#ffffff", sw=1.6 * f, cx=True),
            label("ubuntu-24.04-desktop-a...", rx + 24, MID + .9 - .5, 12.8, name="File name", w=210),
            label("2.4 GB · 14 MB/s", bl + W - 13.4, MID + .9 - .5, 13.0, "#616161", align="right", bold=False, name="Size")]
    return pill("Pill/download", W, kids)

def pet():
    W = WIDTH["pet"]; cx = W / 2; bx, by = cx - 64, 19.5
    ink = "#2a252e"
    kids = [dot("Body shade", bx, by + .9, 11.5, "#9a97ee"), dot("Body", bx, by, 11.5, "#c4c2ff")]
    for s in (-1, 1):
        kids += [ellipse("Cheek", bx + s * 7.4 - 1.9, by + 4.2 - 1.3, 3.8, 2.6, "#ff9fc0aa"),
                 ellipse("Eye", bx + s * 4.9 - 2.2, by - .8 - 3, 4.4, 6, ink), dot("Eye spark", bx + s * 4.9 + .7, by - .8 - 1.0, .85, "#ffffffeb")]
    kids.append(vec("Mouth", f"M{bx - 2.2:.2f},24.4 Q{bx:.2f},26.6 {bx + 2.2:.2f},24.4", stroke=ink, sw=.7, cap="round"))
    kids += [label("15:48", cx - 4.0, MID + 1.0, align="center", name="Clock")] + weather(cx + 36.4, MID + 1.0) + [
        label("0°", cx + 78.8, MID + 1.0, align="right", name="Temperature")]
    return pill("Pill/pet", W, kids, ears=False, fh=38.5, bottom=38.5, r=18.5, flat=True)

BULBS = [(-71.14, -19.86, "#5ab8ff"), (-52.86, -19.86, "#69da93"), (-36.86, -19.86, "#fed25a"), (-19.71, -19.86, "#ff5b5b"),
         (3.71, -19.86, "#f8d983"), (20.86, -19.86, "#fa5d5d"), (37.43, -19.86, "#f2a7e3"), (54.57, -19.86, "#7ec6fd"),
         (72.29, -19.86, "#5fd98a"), (-67.14, 20.14, "#ebc971"), (-51.71, 20.14, "#66c588"), (-32.86, 20.14, "#68afe3"),
         (-16.86, 20.14, "#e484c7"), (1.43, 20.14, "#d57575"), (16.86, 20.14, "#f7cb5b"), (34.0, 20.14, "#59b67a"),
         (52.86, 20.14, "#5fabe3"), (69.43, 20.14, "#f879d2"), (-87.14, -9.0, "#e39dcf"), (-85.43, 10.43, "#f75b5b"),
         (87.14, -7.86, "#e4ca86"), (85.43, 10.43, "#f06665")]
FLAKES = [(-77.71, 47.29, 1.31), (-67.14, 63.86, .91), (87.71, 53.57, 1.37), (59.71, 36.14, .91), (-.57, 24.43, .69), (80.29, -22.71, .69)]

def garland():
    W, pad = WIDTH["garland"], 16.0
    cx, cy = pad + W / 2, 9.14 + H / 2
    wire = (f"M{cx - 66.5:.2f},{cy - 19.86:.2f} L{cx + 66.5:.2f},{cy - 19.86:.2f} A19.86,19.86 0 0 1 {cx + 66.5:.2f},{cy + 19.86:.2f} "
            f"L{cx - 66.5:.2f},{cy + 19.86:.2f} A19.86,19.86 0 0 1 {cx - 66.5:.2f},{cy - 19.86:.2f} Z")
    kids = [rect("Capsule", pad, 9.14, W, H, BLACK, H / 2), vec("Wire", wire, stroke="#3c4842", sw=.8)]
    kids += [dot("Snow", cx + x, cy + y, r, "#f5f8ffeb") for x, y, r in FLAKES]
    for i, (x, y, col) in enumerate(BULBS):
        grp = [dot("Glow", cx + x, cy + y, 7.5, col + "22"), dot("Glow", cx + x, cy + y, 5.0, col + "44"),
               dot("Glow", cx + x, cy + y, 3.2, col + "88"), dot("Core", cx + x, cy + y, 1.9, col)]
        kids.append(frame(f"Bulb {i + 1}", 0, 0, W + 2 * pad, 92, children=grp, clip=False))
    mid = cy
    kids += weather(pad + INSET - 1.1, mid) + [label("15:48", cx - .7, mid, align="center", name="Clock"),
            label("0°", pad + W - INSET + 1.0, mid, align="right", name="Temperature")]
    return pill("Pill/garland", W + 2 * pad, kids, ears=False, fh=92.0, sil=False)

PARTS = {"Pill/idle": idle, "Pill/charging": charging, "Pill/music": music, "Pill/sensors": sensors, "Pill/timer": timer,
         "Pill/privacy": privacy, "Pill/voice": voice, "Pill/recording": recording, "Pill/download": download,
         "Pill/pet": pet, "Pill/garland": garland, "Pill/ai": ai}

if __name__ == "__main__":
    for nm, fn in PARTS.items():
        check(fn(), out=f"out_{nm.split('/')[1]}.png")
