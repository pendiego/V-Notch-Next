"""Media and Timer pages as native FigCraft layers: Page/media, Page/timer, Page/timer-running, Part/MediaWidgetAnalog,
Part/MediaWidgetWord. Geometry follows ui/notch/pages/{media,timer}.slint (DIPs, page box origin = notch body top-left);
icon paths are read from the Rust sources. Page boxes: media 480x147, timer 600x376; the nav row (top 34) stays empty.
Sample state: nothing playing, 15:40, Dec 2026 with today = 7 (the references' state)."""
import datetime, math, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import frame, rect, ellipse, text, icon, check, WHITE, BLACK
from svgpathtools import parse_path

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.normpath(os.path.join(HERE, "..", "..", "..", "..", "rust", "crates", "vnotch-app", "src"))
BOLD, BLACK_FONT = "Segoe UI", "Segoe UI Black"
DIM, FAINT = "#ffffff99", "#ffffff66"
CARD, FIELD, ACCENT, RED = "#121214", "#1c1c1e", "#8ea2ff", "#ff5a52"


def rs_const(file, name):
    src = open(os.path.join(SRC, file), encoding="utf-8").read()
    m = re.search(r'const ' + name + r'\s*:\s*&str\s*=\s*((?:"(?:[^"\\]|\\.)*"\s*)+);', src, re.S)
    body = "".join(re.findall(r'"((?:[^"\\]|\\.)*)"', m.group(1), re.S))
    return re.sub(r"\\\n\s*", "", body)


NOTE = rs_const("icon_data.rs", "THUMBNAIL_FALLBACK")
PREV, NEXT = rs_const("icon_data.rs", "PREV"), rs_const("icon_data.rs", "NEXT")
PAUSE, HEADSET = rs_const("icon_data.rs", "PAUSE"), rs_const("icon_data.rs", "AUDIO_OUTPUT")
PIN = rs_const("widgets/media_page.rs", "PIN_PATH")
# Timer-page glyphs (timer.slint), with their viewboxes.
TPLAY = ("M133,440a35.37,35.37,0,0,1-17.5-4.67c-12-6.8-17.46-20-17.46-41.73V118.4c0-21.74,5.48-34.93,17.46-41.73a35.13,35.13,0,0,1,35.77.45L399.68,225.11a38.19,38.19,0,0,1,0,61.78L151.23,435a35.77,35.77,0,0,1-18.27,5Z", (98.04, 72, 317.37, 368))
TPAUSE = ("M224,320a16,16,0,0,1-32,0V192a16,16,0,0,1,32,0Zm96,0a16,16,0,0,1-32,0V192a16,16,0,0,1,32,0Z", (192, 176, 128, 160))
SPEAKER = ("M3,9 H7 L12,5 V19 L7,15 H3 Z M14.2,8.2 A5,5 0 0 1 14.2,15.8 L13,14.4 A3.2,3.2 0 0 0 13,9.6 Z", (3, 5, 12.95, 14))


def a(color, alpha):
    return color[:7] + "%02x" % round(alpha * 255)


def vec(name, d, color, x, y, w=None, h=None, vb=None):
    """A path as a vector layer. vb=(ox, oy, vw, vh): the path lives in that viewbox, drawn into (x, y, w, h).
    Without vb the path's own bounds are drawn at (x, y) at w x h (default: unscaled)."""
    p = parse_path(d)
    if vb:
        ox, oy, vw, vh = vb
        d2 = p.translated(complex(-ox, -oy)).d() + f" M0 0L0 0M{vw} {vh}L{vw} {vh}"
        nat = (vw, vh)
    else:
        x0, x1, y0, y1 = p.bbox()
        d2, nat = p.translated(complex(-x0, -y0)).d(), (x1 - x0, y1 - y0)
    w, h = w or nat[0], h or nat[1]
    return icon(name, d2, x, y, w, color) | {"width": w, "height": h}


def fit(name, d, cx, cy, side, color, by=None):
    """A glyph fitted uniformly by its path bounds into a side x side box centred on (cx, cy); by="h" fits the height."""
    x0, x1, y0, y1 = parse_path(d).bbox()
    k = side / ((y1 - y0) if by == "h" else max(x1 - x0, y1 - y0))
    w, h = (x1 - x0) * k, (y1 - y0) * k
    return vec(name, d, color, cx - w / 2, cy - h / 2, w, h)


def txt(t, x, y, w, h, size, color=WHITE, weight=700, align="left", name=None, family=None, **kw):
    """Text in the box (x, y, w, h), vertically centred."""
    n = text(t, x, y, size=size, color=color, weight=weight, w=w, name=name or t[:24], textAlign=align,
             textAlignVertical="middle", **kw)
    n["props"]["fontFamily"] = family or BOLD
    n["height"] = h
    return n


def ctext(t, cx, cy, size, color=WHITE, weight=700, w=90, **kw):
    h = max(20, size * 1.4)
    return txt(t, cx - w / 2, cy - h / 2, w, h, size, color, weight, "center", **kw)


def stroke(w=1, color="#ffffff"):
    return dict(stroke=color, strokeWeight=w, strokeAlign="inside")


# ------------------------------------------------------------------ Page/media (480 x 147)
def media():
    ch = []
    ch.append(frame("Cover", 12, 32, 102, 102, fill=None, radius=14, children=[
        fit("Glyph/Music", NOTE, 51, 51, 24, FAINT)]))
    px0, px1, py0, py1 = parse_path(PIN).bbox()  # the badge: viewbox (-10,-10) at (2, 22) => +12, +32; shown while pinned
    pin = vec("Badge/Pin", PIN, WHITE, px0 + 12, py0 + 32)
    pin["props"]["visible"] = False
    ch.append(pin)
    ch.append(frame("Progress", 0, 0, 480, 147, fill=None, clip=False, children=[
        rect("Track", 122, 83.5, 179, 4, "#262626", 2),
        txt("0:00", 122, 90.5, 90, 20, 10.5, DIM, name="Time/Elapsed"),
        txt("0:00", 211, 90.5, 90, 20, 10.5, DIM, align="right", name="Time/Total")]))
    ch.append(frame("Transport", 0, 0, 480, 147, fill=None, clip=False, children=[
        vec("Button/Rewind", PREV, WHITE, 130, 114.25, 16, 16, vb=(0, 0, 512, 512)),
        frame("Button/PlayPause", 197, 108.25, 28, 28, fill=None, clip=False, children=[
            ellipse("Disc", 0, 0, 28, 28, WHITE), fit("Glyph/Pause", PAUSE, 14.5, 14, 12.5, BLACK, by="h")]),
        vec("Button/Forward", NEXT, WHITE, 277, 114.25, 16, 16, vb=(0, 0, 512, 512))]))
    ch.append(frame("Volume", 0, 0, 480, 147, fill=None, clip=False, children=[
        fit("Icon/Output", HEADSET, 348, 139, 14, DIM),
        rect("Track", 359, 137, 100, 4, "#333333", 2)]))
    ch.append(widget_card("Widget/Clock", 366, 38.3, [ctext("15:40", 46, 46, 33, WHITE, 400, 140, family=BLACK_FONT)]))
    ch.append(ctext("Dec", 338.4, 84.2, 17, name="Label/Month", w=60))
    return frame("Page/media", 0, 0, 480, 147, fill=None, children=ch)


def widget_card(name, x, y, children):
    return frame(name, x, y, 92, 92, fill=CARD, radius=22, children=children)


# ------------------------------------------------------------------ clock faces (92 x 92 widget square)
def capsule(p1, p2, t):
    """A round-capped bar of thickness t from p1 to p2 as a closed path."""
    dx, dy = p2[0] - p1[0], p2[1] - p1[1]
    n = math.hypot(dx, dy)
    ux, uy, r = -dy / n * t / 2, dx / n * t / 2, t / 2
    f = lambda p, s: f"{p[0] + s * ux:.3f} {p[1] + s * uy:.3f}"
    return f"M{f(p1, 1)} L{f(p2, 1)} A{r:.3f} {r:.3f} 0 0 0 {f(p2, -1)} L{f(p1, -1)} A{r:.3f} {r:.3f} 0 0 0 {f(p1, 1)} Z"


def bar(p1, p2, t):
    """A flat-capped bar (a tick)."""
    dx, dy = p2[0] - p1[0], p2[1] - p1[1]
    n = math.hypot(dx, dy)
    ux, uy = -dy / n * t / 2, dx / n * t / 2
    pts = [(p1[0] + ux, p1[1] + uy), (p2[0] + ux, p2[1] + uy), (p2[0] - ux, p2[1] - uy), (p1[0] - ux, p1[1] - uy)]
    return "M" + " L".join(f"{x:.3f} {y:.3f}" for x, y in pts) + " Z"


def polar(deg, dist, c=46):
    s, co = math.sin(math.radians(deg)), math.cos(math.radians(deg))
    return (c + s * dist, c - co * dist)


def combined(name, paths, color, ox=0, oy=0):
    d = " ".join(paths)
    x0, x1, y0, y1 = parse_path(d).bbox()
    return vec(name, d, color, x0 + ox, y0 + oy)


def analog():
    r, (hh, mm, ss) = 42.0, (15, 40, 0)
    minor, major, marks = [], [], []
    for i in range(60):
        deg = i * 6
        (major if i % 5 == 0 else minor).append(bar(polar(deg, r * (0.86 if i % 5 == 0 else 0.91)), polar(deg, r * 0.97), 1.4 if i % 5 == 0 else 1))
    th = max(2, r * 0.075)
    for h in range(12):
        if h != 3:
            marks.append(capsule(polar(h * 30, r * 0.7 - r * 0.09 + th / 2), polar(h * 30, r * 0.7 + r * 0.09 - th / 2), th))
    hour = (hh % 12 + (mm + ss / 60) / 60) * 30
    minute, sec = (mm + ss / 60) * 6, ss * 6

    def hand(deg, length, tail, tmin, tk):
        t = max(tmin, r * tk)
        return capsule(polar(deg, r * length - t / 2), polar(deg, -(r * tail - t / 2)), t)

    hub = max(2.5, r * 0.06)
    ch = [combined("Ticks/Minor", minor, "#6e6e73"), combined("Ticks/Major", major, WHITE), combined("Markers", marks, WHITE),
          ctext("7", 46 + r * 0.56, 46, r * 0.30, ACCENT, 400, 40, name="Date"),
          combined("Hand/Hour", [hand(hour, 0.52, 0.11, 2.5, 0.085)], WHITE),
          combined("Hand/Minute", [hand(minute, 0.74, 0.13, 2.0, 0.065)], WHITE),
          combined("Hand/Second", [hand(sec, 0.82, 0.22, 1.2, 0.022)], ACCENT),
          ellipse("Hub", 46 - hub, 46 - hub, 2 * hub, 2 * hub, ACCENT),
          ellipse("Hub/Hole", 46 - hub * .42, 46 - hub * .42, hub * .84, hub * .84, "#0a0a0a")]
    return frame("Part/MediaWidgetAnalog", 0, 0, 92, 92, fill=CARD, radius=22, children=ch)


def word():
    return frame("Part/MediaWidgetWord", 0, 0, 92, 92, fill=CARD, radius=22, children=[
        txt("It's\nThree\nForty", 22, 20.5, 62, 51, 17, WHITE, 700, "left", name="Words", lineHeight="100%")])


# ------------------------------------------------------------------ Page/timer (600 x 376)
def glow(cx, cy, r, spread, color, peak):
    return [ellipse(f"Glow/{k}", cx - r - spread * (5 - k) / 5, cy - r - spread * (5 - k) / 5, 2 * (r + spread * (5 - k) / 5),
                    2 * (r + spread * (5 - k) / 5), a(color, peak / 5 * (1 - (5 - k) / 5 * 0.8))) for k in range(5)]


def timer(running=False):
    ch = [ctext("15:40", 94.6, 128.3, 48, WHITE, 400, 150, name="Clock/Digital", family=BLACK_FONT)]
    today = datetime.date(2026, 12, 7)
    first = today.replace(day=1)
    lead, days = (first.weekday() + 1) % 7, 31
    ch.append(txt("DECEMBER", 212.5, 33.65, 200, 19.5, 15, RED, name="Month"))
    for c, n in enumerate(["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]):
        ch.append(ctext(n, 223.5 + 54.8 * c, 64.8, 12.5, w=60, name=f"Weekday/{n}"))
    cal = []
    for i in range(days):
        slot = lead + i
        cx, cy = 223.5 + 54.8 * (slot % 7), 92 + 24.3 * (slot // 7)
        if i + 1 == today.day:
            cal.append(ellipse("Today", cx - 11.5, cy - 11.5, 23, 23, RED))
        cal.append(ctext(str(i + 1), cx, cy, 13, w=60, name=f"Day/{i + 1}"))
    ch.append(frame("Calendar", 0, 0, 600, 376, fill=None, clip=False, children=cal))

    bar_ = [rect("Bar", 20, 236.5, 560, 57, CARD, 22, **stroke(1, "#ffffff0f")),
            frame("Button/Reset", 33, 245, 40, 40, fill=a("#ffffff", .0627), radius=20, clip=False, stroke="#ffffff26", children=[
                rect("Square", 14.5, 14.5, 11, 11, "#ffffffe8", 2.5)])]
    bar_[1]["props"]["strokeWeight"] = 1
    start = glow(23, 23, 23, 8, "#ff8c00", .4)
    start_bg = ellipse("Disc", 0, 0, 46, 46, "#e35649" if running else "none", **stroke(1, "#ffffff2e"))
    if not running:
        start_bg["props"]["fills"] = [{"type": "linearGradient", "stops": ["#ffa033", "#ff7a00"], "from": [0.5, 0], "to": [0.5, 1]}]
    start.append(start_bg)
    start.append(vec("Glyph/Pause", *TPAUSE[:1], "#ffffff73", 16.2, 14.5, 13.6, 17, vb=TPAUSE[1]) if running
                 else vec("Glyph/Play", TPLAY[0], "#ffffff73", 23 + 1.4 - 7.33, 14.5, 14.66, 17, vb=TPLAY[1]))
    bar_.append(frame("Button/Start" if not running else "Button/Pause", 80.6, 242, 46, 46, fill=None, clip=False, children=start))
    bar_[-1]["x"], bar_[-1]["y"] = 80.6, 242
    step = frame("Stepper", 532.6, 242, 34.3, 46, fill="#ffffff0e", radius=13, clip=False, stroke="#ffffff20", children=[
        rect("Divider", 8, 22.5, 18.3, 1, "#ffffff1a"),
        rect("Plus/H", 17.15 - 5.5, 11.5 - .85, 11, 1.7, "#ffffffe6"), rect("Plus/V", 17.15 - .85, 11.5 - 5.5, 1.7, 11, "#ffffffe6"),
        rect("Minus", 17.15 - 5.5, 34.5 - .85, 11, 1.7, "#ffffffe6")])
    step["props"]["strokeWeight"] = 1
    well = frame("Well", 139.3, 242, 383.5, 46, fill=FIELD, radius=23, clip=False, children=[
        rect("Border", 0, 0, 383.5, 46, "#00000000", 13, **stroke(1, "#ffffff1a")),
        ctext("25:00", 191.75, 19.5, 32, w=300, name="Digits"),
        rect("Progress/Track", 14, 36, 355.5, 3, "#ffffff14", 1.5)])
    bar_ += [well, step]
    ch.append(frame("Controls", 0, 0, 600, 376, fill=None, clip=False, children=bar_))
    chips = []
    for i, n in enumerate(["White", "Pink", "Brown", "Fan", "Rain", "Ocean", "Wind", "Stream"]):
        chips.append(frame(f"Chip/{n}", 54.4 + 70 * i - 33, 302, 66, 26, fill=FIELD, radius=13, clip=False, children=[
            ctext(n, 33, 13, 12, "#e4e6eb", 700, 66)]))
    ch.append(frame("Noise", 0, 0, 600, 376, fill=None, clip=False, children=chips))
    ch.append(frame("Volume", 0, 0, 600, 376, fill=None, clip=False, children=[
        vec("Icon/Speaker", SPEAKER[0], WHITE, 37.6 - 6.94, 341.5, 13.875, 15, vb=SPEAKER[1]),
        rect("Track", 62, 347, 389, 4, "#ffffff22", 2), rect("Fill", 62, 347, 389 * 0.3, 4, ACCENT, 2),
        frame("Switch/Sync", 465.9, 341, 28, 16, fill="#ffffff2a", radius=8, clip=False, children=[ellipse("Knob", 2, 2, 12, 12, WHITE)]),
        txt("Sync with timer", 378, 339, 200, 20, 11.5, WHITE, align="right", name="Label/Sync")]))
    return frame("Page/timer-running" if running else "Page/timer", 0, 0, 600, 376, fill=None, children=ch)


PARTS = {"Page/media": media, "Page/timer": timer, "Page/timer-running": lambda: timer(True),
         "Part/MediaWidgetAnalog": analog, "Part/MediaWidgetWord": word}

if __name__ == "__main__":
    for k, fn in PARTS.items():
        check(fn(), out="out_" + k.split("/")[1] + ".png")
