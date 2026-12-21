"""Folded pill kinds (Pill/<kind>) of the notch board, "Midnight" language: black liquid silhouette + content.
Geometry from gfx/pill.rs, notch_ui/geometry.rs and the widgets/* painters. All coordinates are DIPs (1x) inside the frame;
the body starts at x = bl (17 = flare width).
Shared rhythm: the leading element sits INSET from the body's left edge, the trailing one INSET from its right edge, all
content centres on the silhouette's middle. Icons are G-DIP boxes. Text uses the theme type scale: clock = title, values =
label, secondary = caption. State colour only for state: charging OK, timer WARN, camera WARN, mic/recording DANGER."""
import math, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *
from fcbuild import _n
from svgpathtools import parse_path
from theme import S2, TRACK, INK, INK2, INK3, ACCENT, ON_ACCENT, ACCENT_INK, OK, WARN, WARN_SOFT, DANGER, DANGER_SOFT, TYPE, progress

H = 34.0                    # collapsed notch height (settings default)
R = 0.45 * H                # bottom corner radius (pill_radius_percent 45)
EAR_W, EAR_H = 17.0, 16.0   # EAR_WIDTH_DIP / EAR_HEIGHT_DIP
ROOM = 6.4                  # EDGE_ROOM_DIP
MID = H / 2
G = 12.0                    # icon box: every glyph in a pill fits a G x G box
INSET = 16.0                # leading / trailing content inset from the body edge
GAP_IN, GAP = 6.0, 12.0     # icon to text, between groups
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

# ---- text ----------------------------------------------------------------------------------------------------------------
_CH = {c: 0.58 for c in "0123456789"} | {":": .27, ".": .27, " ": .26, "%": .84, "°": .42, "·": .27, "/": .4, "-": .33, "M": .86,
                                          "B": .66, "G": .72, "P": .62, "S": .6, "R": .66, "p": .6, "s": .45, "t": .4, "r": .4, "e": .56}
def tw(t, size): return size * sum(_CH.get(c, .56) for c in t) * 1.04

def label(t, x, cy, size=14.0, color=INK, align="left", w=None, bold=True, drop=0.5, name=None):
    """One line, vertically centred on cy + drop. x is the left edge, centre or right edge by `align`."""
    w = w or tw(t, size) * 1.3 + 12
    left = {"left": x, "center": x - w / 2, "right": x - w}[align]
    h = size * 1.4
    kw = dict(fontFamily="Segoe UI") if bold else {}
    n = text(t, left, cy + drop - h / 2, size=size, color=color, weight=700 if bold else 400, w=w, name=name or t[:24],
             textAlign=align, textAlignVertical="middle", **kw)
    n["height"] = h
    return n

def rl(t, x, role="label", color=INK, align="left", cy=MID, name=None):
    """Text in a theme type role (clock = title, values = label, secondary = caption/body)."""
    size, bold = TYPE[role]
    return label(t, x, cy, size=size, color=color, align=align, bold=bold, name=name)

def T(t, role="label", color=INK, gap=0.0, name=None):
    """Text run for lay(): (width, gap after, fn(x) -> nodes) on the middle line."""
    size, bold = TYPE[role]
    return (tw(t, size), gap, lambda x: [label(t, x, MID, size=size, color=color, bold=bold, name=name or t)])

# ---- vectors ---------------------------------------------------------------------------------------------------------------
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

def fit(name, d, x, cy, size=G, centre=False, **kw):
    """Path scaled so its longer side is `size`; its box starts at x (its centre is x when centre) and is centred on cy."""
    x0, x1, y0, y1 = parse_path(d).bbox(); f = size / max(x1 - x0, y1 - y0); w = (x1 - x0) * f
    left = x - w / 2 if centre else x
    return glyph(name, d, left + w / 2, cy, f, cx=True, **kw)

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
_cx0, _cx1, _cy0, _cy1 = parse_path(CLOUD_D).bbox()
_DROP_Y, _DROP_R = 19.3, 1.1                         # rain drops, 24-grid units
_WF = G / (_DROP_Y + _DROP_R - _cy0)                 # cloud + rain fill one G-tall box
WEATHER_W = (_cx1 - _cx0) * _WF

def weather(x, mid=MID):
    """Cloud with rain in one G-tall box: left edge x, vertically centred on mid."""
    f = _WF
    ox, oy = x - _cx0 * f, mid - (_cy0 + _DROP_Y + _DROP_R) / 2 * f
    return [glyph("Weather/cloud", CLOUD_D, ox, oy, f, fill=INK)] + [
        dot("Weather/drop", ox + dx * f, oy + _DROP_Y * f, _DROP_R * f, INK) for dx in (8.5, 12.0, 15.5)]

def clock(cx, mid=MID): return rl("15:48", cx, "title", INK, align="center", cy=mid, name="Clock")

def ends(bl, W, mid=MID):
    """Weather at the leading inset, temperature at the trailing inset: shared by every kind."""
    return weather(bl + INSET, mid) + [rl("18°", bl + W - INSET, "label", INK, align="right", cy=mid, name="Temperature")]

def battery(x, mid, ratio=.82, fill=OK):
    body = (20.0, 12.0)
    return frame("Battery", x, mid - body[1] / 2, body[0] + 2.3, body[1], children=[
        rect("Rim", 0, 0, body[0], body[1], INK3, 3.5), rect("Inner", 1.14, 1.14, body[0] - 2.28, body[1] - 2.28, BLACK, 2.36),
        rect("Fill", 2.3, 2.3, (body[0] - 4.6) * ratio, body[1] - 4.6, fill, 1.2),
        rect("Nub", body[0], body[1] / 2 - 2.3, 2.3, 4.6, INK3, 1.15)], clip=False)

# ---- kinds -----------------------------------------------------------------------------------------------------------------
def idle():
    W, bl = WIDTH["idle"], EAR_W
    return pill("Pill/idle", W, ends(bl, W) + [clock(bl + W / 2)])

def privacy():
    W, bl = WIDTH["privacy"], EAR_W
    tl = bl + W - INSET - tw("18°", TYPE["label"][0])
    out = []
    for nm, halo, col, c in (("Camera", WARN_SOFT, WARN, tl - 12), ("Mic", DANGER_SOFT, DANGER, tl - 24)):
        out += [dot(f"{nm} halo", c, MID, 5.2, halo), dot(f"{nm} dot", c, MID, 3.0, col)]
    return pill("Pill/privacy", W, ends(bl, W) + [clock(bl + W / 2)] + out)

def charging():
    W, bl = WIDTH["charging"], EAR_W
    row, _ = lay([T("15:48", "title", INK, GAP, "Clock"), (22.3, GAP, lambda x: [battery(x, MID)]), T("82%")], cx=bl + W / 2)
    return pill("Pill/charging", W, ends(bl, W) + row)

def sunset():
    return frame("Artwork", 0, 0, 25, 25, radius=7, children=[
        rect("Sky top", 0, 0, 25, 9, "#f67a42"), rect("Sky mid", 0, 9, 25, 8, "#e9406a"), rect("Sky low", 0, 17, 25, 8, "#6c2a8c"),
        dot("Sun", 12.5, 13.2, 5.4, "#fccd92"), rect("Band", 0, 14.4, 25, .9, "#1b1062", opacity=.46), rect("Band", 0, 16.0, 25, .9, "#1b1062", opacity=.46),
        vec("Hills", "M0,20.2 L6.2,16.4 L12.5,19.7 L18.7,17.3 L25,19.8 L25,25 L0,25 Z", fill="#1d0e4c")])

def music():
    W, bl = WIDTH["music"], EAR_W
    art = sunset(); art["x"], art["y"] = bl + INSET, MID - 12.5
    bars_w = 3 * 6.86 + 3.43
    ox = bl + W - INSET - bars_w
    bars = [rect(f"Bar {i + 1}", ox + 6.86 * i, MID - h * 17 / 2, 3.43, h * 17, ACCENT, 1.715)
            for i, h in enumerate((.568, .836, .702, .836))]
    row, _ = lay([(WEATHER_W, GAP_IN, lambda x: weather(x)), T("15:48", "title", INK, GAP, "Clock"), T("18°", name="Temperature")],
                 cx=bl + W / 2)
    return pill("Pill/music", W, [art] + row + bars, fh=44.0, ripple=2.90)

def sensors():
    W, bl = WIDTH["sensors"], EAR_W
    row, _ = lay([T("15:48", "title", INK, GAP, "Clock"),
                  (G, GAP_IN, lambda x: [fit("CPU", CPU_D, x, MID, centre=False, stroke=INK2, sw=1.0)]), T("23%", gap=GAP),
                  (G, GAP_IN, lambda x: [fit("RAM", RAM_D, x, MID, stroke=INK2, sw=1.0)]), T("61%")], cx=bl + W / 2)
    return pill("Pill/sensors", W, ends(bl, W) + row)

def timer():
    W, bl = WIDTH["timer"], EAR_W
    row, _ = lay([T("Report", "caption", INK2, GAP_IN), (G, GAP_IN, lambda x: [fit("Ring", RING_D, x, MID, fill=WARN)]),
                  T("24:59", "title", WARN, GAP), T("15:48", "title", INK)], cx=bl + W / 2)
    return pill("Pill/timer", W, ends(bl, W) + row)

def ai_ring(x, mid, frac, logo):
    """16 DIP usage ring (track TRACK, arc ACCENT) around the brand mark, 8 DIP."""
    cx, r = x + 8, 7.0
    return [vec("Track", arc_d(cx, mid, r, 1.0), stroke=TRACK, sw=2.0),
            vec("Usage", arc_d(cx, mid, r, frac), stroke=ACCENT, sw=2.0, cap="round"),
            fit(f"Logo {logo[6:].title()}", BRANDS[logo], cx, mid, size=8.0, centre=True, fill=INK)]

def ai():
    W, bl = WIDTH["ai"], EAR_W
    items = [T("15:48", "title", INK, GAP, "Clock")]
    usage = ((73, "BRAND_CLAUDE"), (21, "BRAND_CODEX"), (52, "BRAND_ANTIGRAVITY"))
    for k, (pc, logo) in enumerate(usage):
        items += [(16.0, GAP_IN, lambda x, p=pc, l=logo: ai_ring(x, MID, p / 100, l)), T(f"{pc}%", gap=GAP if k < 2 else 0.0)]
    row, _ = lay(items, cx=bl + W / 2)
    return pill("Pill/ai", W, ends(bl, W) + row)

def voice():
    W, bl = WIDTH["voice"], EAR_W
    mx, my = bl + INSET, MID - 6.75                  # mic glyph box: 10 x 13.5
    mic = [rect("Mic capsule", mx + 2.6, my, 4.6, 8.5, None, 2.3, stroke=DANGER, strokeWeight=1.2)]
    arc = [(mx + 4.9 + 4.93 * math.cos(math.pi * i / 8), my + 5.0 + 4.93 * math.sin(math.pi * i / 8)) for i in range(9)]
    mic.append(vec("Mic stand", "M" + " L".join(f"{x:.2f},{y:.2f}" for x, y in arc)
                   + f" M{mx + 4.9:.2f},{my + 9.93:.2f} L{mx + 4.9:.2f},{my + 13.5:.2f}", stroke=DANGER, sw=1.2, cap="round"))
    lx = mx + 24.0
    bars = [rect("Level bar", lx + 6.9 * i, MID - h / 2, 3.43, h, DANGER, 1.715) for i, h in enumerate((10.3, 14.9, 18.3, 14.9, 10.3))]
    tx_ = lx + 6.9 * 4 + 3.43 + GAP
    sx = bl + W - INSET - 28.0                       # stop: 28 DIP round S2 chip
    cl = sx - 8.0 - 22.0                             # close: 22 DIP round S2 chip
    close = frame("Button/Close", cl, MID - 11, 22, 22, radius=11, fill=S2, children=[
        vec("Cross", "M7,7 L15,15 M15,7 L7,15", stroke=INK2, sw=1.2, cap="round")])
    stop = frame("Button/Stop", sx, MID - 14, 28, 28, radius=14, fill=S2, children=[rect("Square", 9.5, 9.5, 9, 9, DANGER, 2)])
    return pill("Pill/voice", W, mic + bars + [rl("0:07", tx_, "label", INK, name="Time"), close, stop])

def recording():
    W, bl = WIDTH["recording"], EAR_W
    c = bl + INSET + 5.7
    sx = bl + W - INSET - 64.0                       # stop chip 64 x 28
    rx = sx - GAP - G                                # region-select glyph
    ox, oy = rx, MID - 5.8
    d, g, parts = 2.4, 1.6, []
    for (ax, ay), (bx, by) in zip([(0, 0), (12, 0), (12, 11.6), (0, 11.6)], [(12, 0), (12, 11.6), (0, 11.6), (0, 0)]):
        ln = math.hypot(bx - ax, by - ay); t = 0
        while t < ln:
            e = min(t + d, ln)
            parts.append(f"M{ox + ax + (bx - ax) * t / ln:.2f},{oy + ay + (by - ay) * t / ln:.2f} L{ox + ax + (bx - ax) * e / ln:.2f},{oy + ay + (by - ay) * e / ln:.2f}")
            t += d + g
    region = [vec("Region dashes", " ".join(parts), stroke=INK2, sw=1.2),
              vec("Region pointer", f"M{ox + 6.6},{oy + 5.3} L{ox + 12.8},{oy + 9.6} L{ox + 8.6},{oy + 11.7} Z", stroke=INK2, sw=1.2)]
    stop = frame("Button/Stop", sx, MID - 14, 64, 28, radius=14, fill=S2, children=[
        rect("Square", 14, 9.5, 9, 9, DANGER, 2), label("Stop", 29, 14, size=11.5, color=INK, name="Stop label")])
    rec = [dot("Halo", c, MID, 8.6, DANGER_SOFT), dot("Rec dot", c, MID, 5.7, DANGER)]
    return pill("Pill/recording", W, rec + [rl("1:24", bl + INSET + 11.4 + GAP, "label", INK, name="Time"),
                rl("MP4", rx - GAP, "caption", INK2, align="right", name="Format")] + region + [stop])

def download():
    W, bl = WIDTH["download"], EAR_W
    chip_x, right = bl + INSET, bl + W - INSET
    name_x = chip_x + 24 + GAP
    kids = [frame("Button/Open", chip_x, MID - 12, 24, 24, radius=12, fill=S2, children=[
                fit("Arrow", ARROW_D, 12, 12, centre=True, stroke=INK, sw=1.3)]),
            label("ubuntu-24.04-desktop-a...", name_x, MID - 3.5, size=TYPE["body"][0], color=INK, bold=False, name="File name"),
            rl("2.4 GB · 14 MB/s", right, "caption", INK2, align="right", cy=MID - 3.5, name="Size"),
            progress(name_x, MID + 4.5, right - name_x, .18, color=ACCENT, h=3, name="Progress")]
    return pill("Pill/download", W, kids)

def pet():
    W, mid = WIDTH["pet"], 19.25                     # centred in its 38.5 DIP silhouette
    bx, by = INSET + 11.5, mid
    ink = ON_ACCENT
    kids = [dot("Body shade", bx, by + .9, 11.5, ACCENT), dot("Body", bx, by, 11.5, ACCENT_INK)]
    for s in (-1, 1):
        kids += [ellipse("Cheek", bx + s * 7.4 - 1.9, by + 4.2 - 1.3, 3.8, 2.6, "#ff9fc0aa"),
                 ellipse("Eye", bx + s * 4.9 - 2.2, by - .8 - 3, 4.4, 6, ink), dot("Eye spark", bx + s * 4.9 + .7, by - .8 - 1.0, .85, INK)]
    kids.append(vec("Mouth", f"M{bx - 2.2:.2f},{by + 5.2:.2f} Q{bx:.2f},{by + 7.4:.2f} {bx + 2.2:.2f},{by + 5.2:.2f}", stroke=ink, sw=.7, cap="round"))
    temp_w = tw("18°", TYPE["label"][0])
    wx = W - INSET - temp_w - GAP_IN - WEATHER_W
    kids += [clock(W / 2, mid), *weather(wx, mid), rl("18°", W - INSET, "label", INK, align="right", cy=mid, name="Temperature")]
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
    kids += ends(pad, W, cy) + [clock(cx, cy)]
    return pill("Pill/garland", W + 2 * pad, kids, ears=False, fh=92.0, sil=False)

def lay(items, cx):
    """items: (width, gap after, fn(x) -> [nodes]); centred on cx. Returns nodes and the x where the last item starts."""
    total = sum(w for w, _, _ in items) + sum(g for _, g, _ in items[:-1])
    x = cx - total / 2
    out, last = [], x
    for w, g, fn in items:
        out += fn(x); last = x; x += w + g
    return out, last

PARTS = {"Pill/idle": idle, "Pill/charging": charging, "Pill/music": music, "Pill/sensors": sensors, "Pill/timer": timer,
         "Pill/privacy": privacy, "Pill/voice": voice, "Pill/recording": recording, "Pill/download": download,
         "Pill/pet": pet, "Pill/garland": garland, "Pill/ai": ai}

if __name__ == "__main__":
    for nm, fn in PARTS.items():
        check(fn(), out=f"out_{nm.split('/')[1]}.png")
