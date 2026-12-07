"""Notch overlays: AI quota / app / agent / reminder banner cards, greeting handwriting, volume HUD, debug panel.
Every part is the notch body (black silhouette, top shoulders hang outside the frame) with the overlay layout, in DIPs."""
import math, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *

BOLD = "Segoe UI"  # the variable window font has no bold instance in FigCraft
RUST = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "..", "rust", "crates", "vnotch-app", "src")
INK_DIM, INK_FAINT, ACCENT, ACCENT_INK = "#ffffff99", "#ffffff66", "#8ea2ff", "#0b0b0f"
CRITICAL = "#f07c7c"
K = 0.5523


def _const(name):
    src = open(os.path.join(RUST, "icon_data.rs"), encoding="utf8").read()
    return re.search(r'pub const %s: &str = "([^"]*)"' % name, src).group(1)


def fit_icon(name, path, cx, cy, side, color, canvas=None):
    """Glyph fitted uniformly by its path bounds into side x side, centred on (cx, cy). Paths whose bounds do not start
    at the origin (`canvas` = their square canvas size) get two zero-length subpaths pinning the canvas corners."""
    from svgpathtools import parse_path
    path = re.sub(r"^F[01]\s*", "", path)
    x0, x1, y0, y1 = parse_path(path).bbox()
    k = side / max(x1 - x0, y1 - y0)
    if canvas:
        path += f" M0 0L0 0M{canvas} {canvas}L{canvas} {canvas}"
        return icon(name, path, cx - (x0 + x1) / 2 * k, cy - (y0 + y1) / 2 * k, canvas * k, color)
    w, h = (x1 - x0) * k, (y1 - y0) * k
    return icon(name, path, cx - w / 2, cy - h / 2, w, color) | {"height": h, "width": w}


def label(t, x, cy, size, color, w=None, align="left", name=None):
    """One line of bold text vertically centred on cy; x is the left edge (right edge for align=right, centre for centre)."""
    w = w or 300
    left = {"left": x, "right": x - w, "center": x - w / 2}[align]
    n = text(t, left, cy - 10, size=size, color=color, weight=700, w=w, name=name or t[:24], textAlign=align, textAlignVertical="middle")
    n["props"]["fontFamily"] = BOLD
    n["height"] = 20
    return n


def vec(name, path, **props):
    """Vector node whose box is the path's own bounds (FigCraft stretches a path to its node box)."""
    from svgpathtools import parse_path
    x0, x1, y0, y1 = parse_path(path).bbox()
    def sh(m):
        return f"{float(m.group(1)) - x0:.2f} {float(m.group(2)) - y0:.2f}"
    p = re.sub(r"(-?\d+\.?\d*) (-?\d+\.?\d*)", sh, path)
    return dict(type="vector", name=name, x=x0, y=y0, width=x1 - x0, height=y1 - y0, props=props, path=p)


def silhouette(w, h, r, wave=None, f=7.0, hf=12.0):
    """The notch body: square top with the menu-bar shoulders, rounded bottom (optionally the liquid wavy edge)."""
    p = [f"M{-f:.2f} 0", f"L{w + f:.2f} 0", f"C{w + f - 2.5:.2f} 0 {w:.2f} {hf / 3:.2f} {w:.2f} {hf:.2f}"]
    if wave:
        amp, length = wave
        y = lambda x: h - amp + amp * math.sin(2 * math.pi * x / length)
        p += [f"L{w:.2f} {y(w - r) - r:.2f}", f"C{w:.2f} {y(w - r) - r + r * K:.2f} {w - r + r * K:.2f} {y(w - r):.2f} {w - r:.2f} {y(w - r):.2f}"]
        x = w - r
        while x > r:
            x -= 1.0
            p.append(f"L{max(x, r):.2f} {y(max(x, r)):.2f}")
        p += [f"C{r - r * K:.2f} {y(r):.2f} 0 {y(r) - r + r * K:.2f} 0 {y(r) - r:.2f}"]
    else:
        p += [f"L{w:.2f} {h - r:.2f}", f"C{w:.2f} {h - r + r * K:.2f} {w - r + r * K:.2f} {h:.2f} {w - r:.2f} {h:.2f}",
              f"L{r:.2f} {h:.2f}", f"C{r - r * K:.2f} {h:.2f} 0 {h - r + r * K:.2f} 0 {h - r:.2f}"]
    p += [f"L0 {hf:.2f}", f"C0 {hf / 3:.2f} {-f + 2.5:.2f} 0 {-f:.2f} 0 Z"]
    return vec("Notch", " ".join(p), fill=BLACK)


def notch(name, w, h, r, children, wave=None):
    return frame(name, 0, 0, w, h, clip=False, children=[silhouette(w, h, r, wave)] + children)


def track(x, y, w, fill, rail, ink):
    return frame("Track", x, y, w, 2.5, radius=1.25, children=[rect("Rail", 0, 0, w, 2.5, rail, 1.25), rect("Fill", 0, 0, w * fill, 2.5, ink, 1.25)])


def badge(cx, cy, d, tint, glyph=None, initials=None, size=16):
    kids = [ellipse("Disc", 0, 0, d, d, tint + "2e")]
    if glyph:
        kids.append(fit_icon("Logo", glyph, d / 2, d / 2, size, tint))
    else:
        kids.append(label(initials, d / 2, d / 2, 14, tint, w=d, align="center", name="Initials"))
    return frame("Badge", cx - d / 2, cy - d / 2, d, d, clip=False, children=kids)


def quota():
    return notch("Part/Banner/Quota", 380, 134.5, 18, [
        frame("Header", 18, 32, 120, 28, clip=False, children=[badge(14, 14, 28, "#bf5af2", _const("BRAND_CODEX")), label("Codex", 38, 14, 14, WHITE, name="Provider")]),
        frame("Row/5 hours", 18, 70, 344, 50, clip=False, children=[
            label("5 hours", 0, 12, 13, WHITE, 250), label("Remaining allowance", 0, 31, 11.5, INK_DIM, 250),
            label("12%", 344, 21, 22, CRITICAL, 64, "right", "Value"), track(0, 46, 344, 0.12, "#ffffff1f", CRITICAL)])])


def _notice(name, h, tint, initials, title, body, progress):
    kids = [badge(38, 60.5 if progress is not None else 60.5, 40, tint, initials=initials),
            label(title, 73, 42.5, 13.5, WHITE, 250, name="Title"), label("now", 386.5, 42.5, 11.5, INK_FAINT, 34, "right", "Time"),
            text(body, 73, 54, 12.5, INK_DIM, 700, w=313.5, name="Body", lineHeight=16.5)]
    kids[-1]["props"]["fontFamily"] = BOLD
    if progress is not None:
        kids.append(track(20, 99, 365, progress, tint + "4d", tint))
    return notch(name, 405, h, 36, kids)


def app():
    return _notice("Part/Banner/App", 115.5, "#30d158", "AS", "Ana Souza", "Are we still on for lunch tomorrow? I booked the table at noon.", 0.82)


def reminder():
    # no VNOTCH_OVERLAY fixture exists for reminders: app-card layout without the progress line, height estimated
    return _notice("Part/Banner/Reminder", 101, "#ff9f0a", "R", "Reminder", "Call the dentist at 3 pm", None)


def agent():
    def button(x, name, fill, ink):
        return frame("Button/" + name, x, 74, 89.5, 25.5, fill=fill, radius=8, children=[label(name, 44.75, 12.75, 12.5, ink, 80, "center")])
    return notch("Part/Banner/Agent", 420, 112, 24, [
        label("Claude Code - vnotch", 14, 23, 11.5, INK_DIM, 392, name="Header"),
        label("Run command", 14, 43, 12.5, WHITE, 392), label("cargo test -p vnotch-app", 14, 59, 12.5, WHITE, 392),
        button(14, "Allow", ACCENT, ACCENT_INK), button(110, "Deny", "#ff5a5233", "#ff5a52"), button(206, "Terminal", "#ffffff1f", WHITE)])


def _hello_path(scale=0.3, left=144.3, top=43.5):
    src = open(os.path.join(RUST, "greeting.rs"), encoding="utf8").read()
    d = re.findall(r'data: "(M[^"]*)"', src)[:2]
    def tr(m):
        return f"{left + float(m.group(1)) * scale:.2f} {top + float(m.group(2)) * scale:.2f}"
    return [re.sub(r"(-?\d+\.?\d*) (-?\d+\.?\d*)", tr, s) for s in d]


def greeting():
    strokes = [vec(f"Stroke {i + 1}", p, fill="none", stroke=WHITE, strokeWeight=4.47, strokeCap="round", strokeJoin="round")
               for i, p in enumerate(_hello_path())]
    return notch("Part/Greeting", 480, 147, 34, [frame("Handwriting/hello", 0, 0, 480, 147, clip=False, children=strokes)])


def volume_hud():
    h = 60.5
    grid = 6 + ((h - 12) - 37) / 2
    ly, ty = grid + 10, grid + 20 + 3 + 7
    ticks = [rect(f"Tick {i + 1}", 14 + i * 2.9, ty - 4.6, 2.4, 9.2, "#ffffff" if i < 25 else "#ffffff38", 1.2) for i in range(40)]
    return notch("Part/VolumeHud", 144, h, 20, [
        fit_icon("Audio output", _const("AUDIO_OUTPUT"), 22.5, ly, 17, WHITE, canvas=512), label("62%", 62, ly, 12, INK_DIM, 50, name="Percent"),
        frame("Level bar", 0, 0, 144, h, clip=False, children=ticks)], wave=(2.2, 30))


def debug_panel(w=480, h=147):
    """Translucent backdrop with two columns of metrics over the open page (sample values of the live panel)."""
    col = w / 2 - 20
    left = ("Notch Performance Inspector\nUI 2 FPS (180 Hz) \u2022 0.0 ms\nNOTCH USAGE (PROCESS)\n0.4%  CPU (53 th / 582 hd)\n"
            "76.7 MB  RAM (26.4 MB Priv)\nGPU 0.0%")
    right = ("GLOBAL SYSTEM USAGE\nGlobal CPU 4%\n12.7 GB used (39%) \u2022 RAM (19.2 GB free)\nGPU 0% \u2022 NVIDIA GeForce RTX 5060 (7.7 GB)\n"
             "Network I/O \u2193 0 B/s \u2191 0 B/s\nBOTTLENECK & HEALTH ALERTS\n[INIT] Diagnostic engine active. Performance baseline established.")
    def block(t, x, y, ww, hh, color, name):
        n = text(t, x, y, 10, color, 700, w=ww, name=name, lineHeight=13)
        n["props"]["fontFamily"] = BOLD
        return n
    return notch("Part/DebugPanel", w, h, 34, [
        rect("Backdrop", 0, 0, w, h, "#060606e8"), block(left, 10, 10, col, h - 10, "#eeeeee", "Left column"),
        block("NOMINAL", w / 2 + 10, 10, col, 13, "#81c784", "Health badge"), block(right, w / 2 + 10, 23, col, h - 23, "#eeeeee", "Right column")])


PARTS = {"Part/Banner/Quota": quota, "Part/Banner/App": app, "Part/Banner/Agent": agent, "Part/Banner/Reminder": reminder,
         "Part/Greeting": greeting, "Part/VolumeHud": volume_hud, "Part/DebugPanel": debug_panel}

if __name__ == "__main__":
    for k, fn in PARTS.items():
        check(fn(), out="out_%s.png" % k.split("/", 1)[1].replace("/", "_"))
