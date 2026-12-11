"""Media and Timer pages as native FigCraft layers in the "Midnight" language (theme.py): Page/media (489 x 147),
Page/timer and Page/timer-running (600 x 376), Part/MediaWidgetAnalog and Part/MediaWidgetWord (92 x 92 widgets).
Page frames are transparent and wrapped by shell.wrap (nav row, pin, gear, silhouette); the widgets are S1 cards.
Icon paths are read from the Rust sources; the timer glyphs come from timer.slint.
Sample state: nothing playing, 15:40, Mon 7 Dec 2026 (the references' state)."""
import datetime, math, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import frame, rect, ellipse, icon, check
from theme import *
from svgpathtools import parse_path

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.normpath(os.path.join(HERE, "..", "..", "..", "..", "rust", "crates", "vnotch-app", "src"))
EXPANDED_W, EXPANDED_H = 489.0, 147.0


def rs_const(file, name):
    src = open(os.path.join(SRC, file), encoding="utf-8").read()
    m = re.search(r'const ' + name + r'\s*:\s*&str\s*=\s*((?:"(?:[^"\\]|\\.)*"\s*)+);', src, re.S)
    body = "".join(re.findall(r'"((?:[^"\\]|\\.)*)"', m.group(1), re.S))
    return re.sub(r"\\\n\s*", "", body)


NOTE = rs_const("icon_data.rs", "THUMBNAIL_FALLBACK")
PREV, NEXT = rs_const("icon_data.rs", "PREV"), rs_const("icon_data.rs", "NEXT")
PAUSE, HEADSET = rs_const("icon_data.rs", "PAUSE"), rs_const("icon_data.rs", "AUDIO_OUTPUT")
PIN = rs_const("widgets/media_page.rs", "PIN_PATH")
SPEAKER = ("M3,9 H7 L12,5 V19 L7,15 H3 Z M14.2,8.2 A5,5 0 0 1 14.2,15.8 L13,14.4 A3.2,3.2 0 0 0 13,9.6 Z", (3, 5, 12.95, 14))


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


# ------------------------------------------------------------------ Page/media (489 x 147)
def cover():
    pin = fit("Badge/Pin", PIN, 79, 13, 14, ACCENT)        # shown while pinned
    pin["props"]["visible"] = False
    return card("Cover", PAD, TOP, 92, 92, fill=S2, radius=R_LG, children=[fit("Glyph/Music", NOTE, 46, 46, 30, INK3), pin])


def clock_card(x):
    return card("Widget/Clock", x, TOP, 130, 92, radius=R_LG, children=[
        tx("15:40", 0, 10, "display", INK, w=130, align="CENTER", name="Clock/Digital"),
        tx("Mon 7 Dec", 0, 64, "label", ACCENT_INK, w=130, align="CENTER", name="Date")])


def media():
    clock_x = EXPANDED_W - PAD - 130
    mx = PAD + 92 + 16                       # middle column: between the cover and the clock widget
    mw = clock_x - 16 - mx
    cx = mx + mw / 2
    ch = [cover(), clock_card(clock_x),
          tx("Nothing playing", mx, TOP, "title", INK, w=mw, name="Title"),
          progress(mx, 70, mw, 0.0, ACCENT),
          tx("0:00", mx, 82, "caption", INK3, w=60, name="Time/Elapsed"),
          tx("0:00", mx + mw - 60, 82, "caption", INK3, w=60, align="RIGHT", name="Time/Total"),
          vec("Button/Rewind", PREV, INK2, cx - 46 - 7, 115 - 7, 14, 14, vb=(0, 0, 512, 512)),
          frame("Button/PlayPause", cx - 13, 102, 26, 26, fill=None, clip=False, children=[
              ellipse("Disc", 0, 0, 26, 26, ACCENT), fit("Glyph/Pause", PAUSE, 13, 13, 10, ON_ACCENT, by="h")]),
          vec("Button/Forward", NEXT, INK2, cx + 46 - 7, 115 - 7, 14, 14, vb=(0, 0, 512, 512)),
          fit("Icon/Output", HEADSET, mx + 6, 138, 12, INK2),
          slider(mx + 20, 138, mw - 20, 0.4, name="Volume")]
    return frame("Page/media", 0, 0, EXPANDED_W, EXPANDED_H, fill=None, clip=False, children=ch)


# ------------------------------------------------------------------ clock widgets (92 x 92)
def polar(deg, dist, c=46):
    s, co = math.sin(math.radians(deg)), math.cos(math.radians(deg))
    return (c + s * dist, c - co * dist)


def capsule(p1, p2, t):
    """A round-capped bar of thickness t from p1 to p2 as a closed path."""
    (x1, y1), (x2, y2) = p1, p2
    dx, dy = x2 - x1, y2 - y1
    L = math.hypot(dx, dy)
    nx, ny = -dy / L * t / 2, dx / L * t / 2
    r = t / 2
    f = lambda p, s: f"{p[0] + nx * s:.3f} {p[1] + ny * s:.3f}"
    return (f"M{f(p1, 1)} L{f(p2, 1)} A{r:.3f} {r:.3f} 0 0 0 {f(p2, -1)} L{f(p1, -1)} A{r:.3f} {r:.3f} 0 0 0 {f(p1, 1)} Z")


def bar(p1, p2, t):
    """A flat-capped bar (a tick)."""
    (x1, y1), (x2, y2) = p1, p2
    dx, dy = x2 - x1, y2 - y1
    L = math.hypot(dx, dy)
    nx, ny = -dy / L * t / 2, dx / L * t / 2
    pts = [(x1 + nx, y1 + ny), (x2 + nx, y2 + ny), (x2 - nx, y2 - ny), (x1 - nx, y1 - ny)]
    return "M" + " L".join(f"{x:.3f} {y:.3f}" for x, y in pts) + " Z"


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
    date_cx = 46 + r * 0.56
    ch = [combined("Ticks/Minor", minor, INK3), combined("Ticks/Major", major, INK2), combined("Markers", marks, INK),
          tx("7", date_cx - 10, 38.4, "label", ACCENT_INK, w=20, align="CENTER", name="Date"),
          combined("Hand/Hour", [hand(hour, 0.52, 0.11, 2.5, 0.085)], INK),
          combined("Hand/Minute", [hand(minute, 0.74, 0.13, 2.0, 0.065)], INK),
          combined("Hand/Second", [hand(sec, 0.82, 0.22, 1.2, 0.022)], ACCENT),
          ellipse("Hub", 46 - hub, 46 - hub, 2 * hub, 2 * hub, ACCENT),
          ellipse("Hub/Hole", 46 - hub * .42, 46 - hub * .42, hub * .84, hub * .84, S1)]
    return card("Part/MediaWidgetAnalog", 0, 0, 92, 92, radius=R_LG, children=ch)


def word():
    return card("Part/MediaWidgetWord", 0, 0, 92, 92, radius=R_LG, children=[
        tx("It's\nThree\nForty", 14, 21, "title", INK, w=64, name="Words", lineHeight="110%")])


# ------------------------------------------------------------------ Page/timer (600 x 376)
def timer(running=False):
    today = datetime.date(2026, 12, 7)
    lead = (today.replace(day=1).weekday() + 1) % 7      # Sunday-first column of the 1st

    # Countdown card (left): the focal display, status, progress and the controls. Local coordinates, 16 px padding.
    cd = [tx("Timer", 16, 24, "label", INK2, w=120, name="Label/Timer"),
          tx("15:40", 16, 26, "caption", INK3, w=238, align="RIGHT", name="Clock/Now"),
          tx("18:45" if running else "25:00", 16, 50, "display", INK, w=238, name="Countdown"),
          status_dot(16, 113, ACCENT if running else INK3, name="Status/Dot"),
          tx("Running" if running else "Ready", 28, 109, "caption", ACCENT_INK if running else INK2, w=120, name="Status/Label"),
          progress(16, 136, 238, 0.25 if running else 0.0, ACCENT)]
    if running:
        cd.append(frame("Button/Pause", 16, 160, 104, 36, fill=ACCENT_SOFT, radius=R_MD, clip=False, children=[
            tx("Pause", 0, 10, "label", ACCENT_INK, w=104, align="CENTER")]))
    else:
        cd.append(button("Start", 16, 160, 104, 36, "primary", name="Button/Start"))
    cd.append(frame("Stepper", 176, 160, 78, 36, fill=S2, radius=R_MD, clip=False, children=[
        tx("−", 0, 8, "title", INK, w=39, align="CENTER", name="Step/Minus"),
        rect("Divider", 39, 9, 1, 18, HAIR),
        tx("+", 40, 8, "title", INK, w=38, align="CENTER", name="Step/Plus")]))
    countdown = card("Countdown/Card", PAD, TOP, 270, 218, children=cd)

    # Calendar card (right): month header, weekdays, days; today is the one accent day. Local coordinates.
    cal = [tx("December 2026", 16, 24, "label", INK2, w=238, name="Label/Month")]
    for c, n in enumerate(["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]):
        cal.append(tx(n, 16 + 34 * c, 58, "caption", INK3, w=34, align="CENTER", name=f"Weekday/{n}"))
    for i in range(31):
        slot = lead + i
        x, y = 16 + 34 * (slot % 7), 84 + 24 * (slot // 7)
        if i + 1 == today.day:
            cal.append(ellipse("Today", x + 6, y, 22, 22, ACCENT))
            cal.append(tx(str(i + 1), x, y + 3, "body", ON_ACCENT, w=34, align="CENTER", name=f"Day/{i + 1}", fontWeight=700))
        else:
            cal.append(tx(str(i + 1), x, y + 3, "body", INK, w=34, align="CENTER", name=f"Day/{i + 1}"))
    calendar = card("Calendar/Card", 310, TOP, 270, 218, children=cal)

    # Preset noise chips (the selected one accent) and the volume row with the sync switch.
    names = ["White", "Pink", "Brown", "Fan", "Rain", "Ocean", "Wind", "Stream"]
    chips = [chip(n, PAD + i * (64 + 48 / 7), 280, 64, selected=i == 0, h=24, name=f"Chip/{n}") for i, n in enumerate(names)]
    volume = [vec("Icon/Speaker", SPEAKER[0], INK2, PAD, 328.5, 14, 15, vb=SPEAKER[1]),
              slider(46, 336, 310, 0.3, name="Volume"),
              tx("Sync with timer", 364, 328, "body", INK2, w=170, align="RIGHT", name="Label/Sync"),
              toggle(546, 326, on=False, name="Switch/Sync")]
    return frame("Page/timer-running" if running else "Page/timer", 0, 0, 600, 376, fill=None, clip=False,
                 children=[countdown, calendar] + chips + volume)


PARTS = {"Page/media": media, "Page/timer": timer, "Page/timer-running": lambda: timer(True),
         "Part/MediaWidgetAnalog": analog, "Part/MediaWidgetWord": word}

if __name__ == "__main__":
    for k, fn in PARTS.items():
        check(fn(), out="out_" + k.split("/")[1] + ".png")
