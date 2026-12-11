"""Notch overlays ("Midnight"): AI quota, app, agent and reminder banners, greeting handwriting, volume HUD, debug panel.
Every part is the notch body (black silhouette, top shoulders hang outside the frame) with its layout inside, in DIPs."""
import math, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *
from theme import *

RUST = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "..", "rust", "crates", "vnotch-app", "src")
K = 0.5523
MONO = "Consolas"
BRAND_CODEX, BRAND_CLAUDE = "#bf5af2", "#d97757"   # brand logos keep their own colours
BANNER_TOP = 28   # first banner row, under the hardware notch
BADGE = 32        # leading badge / avatar
TEXT_X = 64       # text column: side padding + badge + gap


def _const(name):
    src = open(os.path.join(RUST, "icon_data.rs"), encoding="utf8").read()
    return re.search(r'pub const %s: &str = "([^"]*)"' % name, src).group(1)


def _text_w(t, size, font="segoeuib.ttf"):
    from PIL import ImageFont
    return ImageFont.truetype("C:/Windows/Fonts/" + font, int(size * 10)).getlength(t) / 10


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
    n["props"]["fontFamily"] = SANS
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


def badge(x, y, glyph, color, fill, initials=None):
    """Leading 32 DIP disc: a brand glyph in its own colour, or initials for a person."""
    kids = [ellipse("Disc", 0, 0, BADGE, BADGE, fill)]
    if glyph:
        kids.append(fit_icon("Icon", glyph, BADGE / 2, BADGE / 2, 16, color))
    else:
        kids.append(label(initials, BADGE / 2, BADGE / 2, 11.5, color, w=BADGE, align="center", name="Initials"))
    return frame("Badge", x, y, BADGE, BADGE, clip=False, children=kids)


def _banner(name, w, h, r, glyph, color, fill, title, body, top=BANNER_TOP, meta=None, meta_w=90, initials=None,
            mono=False, extra=()):
    """One anatomy for every notice: leading badge, title (label) with trailing meta, body (INK2) under it."""
    kids = [badge(PAD, top, glyph, color, fill, initials),
            tx(title, TEXT_X, top, "label", INK, w=w - TEXT_X - PAD - (meta_w if meta else 0), name="Title")]
    if meta:
        kids.append(tx(meta, w - PAD - meta_w, top, "caption", INK3, w=meta_w, align="RIGHT", name="Meta"))
    b = tx(body, TEXT_X, top + 20, "body", INK if mono else INK2, w=w - TEXT_X - PAD, lineHeight=16.5, name="Body")
    if mono:
        b["props"]["fontFamily"] = MONO
    kids.append(b)
    return notch(name, w, h, r, kids + list(extra))


def quota():
    w = 380
    return notch("Part/Banner/Quota", w, 134.5, 18, [
        badge(PAD, BANNER_TOP, _const("BRAND_CODEX"), BRAND_CODEX, S2),
        tx("Codex", TEXT_X, BANNER_TOP + 8, "label", INK, w=200, name="Provider"),
        tx("5 hours", PAD, 72, "label", INK, w=200, name="Window"),
        tx("Remaining allowance", PAD, 89, "body", INK2, w=220, name="Caption"),
        tx("12%", w - PAD - 130, 56, "display", DANGER, w=130, align="RIGHT", name="Value"),
        progress(PAD, 118, w - 2 * PAD, 0.12, DANGER, name="Progress")])


def app():
    return _banner("Part/Banner/App", 405, 115.5, 36, None, INK, S3, "Ana Souza",
                   "Are we still on for lunch tomorrow? I booked the table at noon.", meta="now", initials="AS",
                   extra=[progress(PAD, 96, 405 - 2 * PAD, 0.82, ACCENT, name="Progress")])


def reminder():
    # no VNOTCH_OVERLAY fixture exists for reminders: app-card layout without the progress line, height estimated
    return _banner("Part/Banner/Reminder", 405, 101, 36, _const("NOTES"), INK2, S2, "Reminder",
                   "Call the dentist at 3 pm", top=34, meta="now")


def agent():
    w = 420
    bw = (w - 2 * PAD - 2 * 8) / 3
    actions = [button("Allow", PAD, 76, bw, h=26, kind="primary", name="Button/Allow"),
               button("Deny", PAD + bw + 8, 76, bw, h=26, kind="danger", name="Button/Deny"),
               button("Terminal", PAD + 2 * (bw + 8), 76, bw, h=26, kind="secondary", name="Button/Terminal")]
    return _banner("Part/Banner/Agent", w, 112, 24, _const("BRAND_CLAUDE"), BRAND_CLAUDE, S2, "Run command",
                   "cargo test -p vnotch-app", meta="Claude Code - vnotch", meta_w=130, mono=True, extra=actions)


def _hello_path(scale=0.3, left=144.3, top=43.5):
    src = open(os.path.join(RUST, "greeting.rs"), encoding="utf8").read()
    d = re.findall(r'data: "(M[^"]*)"', src)[:2]
    def tr(m):
        return f"{left + float(m.group(1)) * scale:.2f} {top + float(m.group(2)) * scale:.2f}"
    return [re.sub(r"(-?\d+\.?\d*) (-?\d+\.?\d*)", tr, s) for s in d]


def greeting():
    strokes = [vec(f"Stroke {i + 1}", p, fill="none", stroke=INK, strokeWeight=4.47, strokeCap="round", strokeJoin="round")
               for i, p in enumerate(_hello_path())]
    return notch("Part/Greeting", 480, 147, 34, [frame("Handwriting/hello", 0, 0, 480, 147, clip=False, children=strokes)])


def volume_hud():
    h = 60.5
    cy = h / 2
    return notch("Part/VolumeHud", 144, h, 20, [
        fit_icon("Audio output", _const("AUDIO_OUTPUT"), 24.5, cy, 17, INK, canvas=512),
        progress(42, cy - 2, 50, 0.62, ACCENT, name="Level"),
        tx("62%", 98, cy - 8, "label", INK, w=30, align="RIGHT", name="Percent")], wave=(2.2, 30))


def debug_panel(w=480, h=147):
    """Two-column readout of label (INK3) / value (INK, monospace) rows; the status is the only state colour."""
    left_x, right_x, lab_w, val_gap, col_w = 20, 250, 34, 36, 210
    def row(x, y, k, v, vw):
        n = text(v, x + val_gap, y, size=10.5, color=INK, weight=400, w=vw, name=f"Value/{k}", fontFamily=MONO)
        return [tx(k, x, y, "caption", INK3, w=lab_w, name=f"Key/{k}"), n]
    def heading(t, x):
        return tx(t, x, 36, "label", INK2, w=col_w, name=f"Heading/{t}")
    nominal_w = _text_w("NOMINAL", 11.5)
    kids = [
        tx("Notch Performance Inspector", PAD, 14, "label", INK, w=300, name="Title"),
        status_dot(w - PAD - nominal_w - 12, 19, OK, name="Health dot"),
        tx("NOMINAL", w - PAD - nominal_w, 14, "label", OK, w=nominal_w + 4, name="Health"),
        heading("NOTCH USAGE (PROCESS)", left_x), heading("GLOBAL SYSTEM USAGE", right_x),
        rect("Column rule", 240, 36, 1, 72, HAIR)]
    vw = col_w - val_gap
    for i, (k, v) in enumerate([("UI", "2 FPS (180 Hz) \u2022 0.0 ms"), ("CPU", "0.4% \u2022 53 th / 582 hd"),
                                ("RAM", "76.7 MB \u2022 26.4 MB Priv"), ("GPU", "0.0%")]):
        kids += row(left_x, 56 + i * 13, k, v, vw)
    for i, (k, v) in enumerate([("CPU", "4%"), ("RAM", "12.7 GB (39%) \u2022 19.2 GB free"),
                                ("GPU", "0% \u2022 RTX 5060 (7.7 GB)"), ("NET", "\u2193 0 B/s \u2191 0 B/s")]):
        kids += row(right_x, 56 + i * 13, k, v, vw)
    kids += [divider(20, 111, w - 2 * PAD, name="Divider"),
             tx("BOTTLENECK & HEALTH ALERTS", left_x, 116, "label", INK2, w=300, name="Heading/alerts"),
             tx("[INIT] Diagnostic engine active. Performance baseline established.", left_x, 132, "caption", INK2,
                w=w - 2 * PAD, name="Alerts")]
    return notch("Part/DebugPanel", w, h, 34, kids)


PARTS = {"Part/Banner/Quota": quota, "Part/Banner/App": app, "Part/Banner/Agent": agent, "Part/Banner/Reminder": reminder,
         "Part/Greeting": greeting, "Part/VolumeHud": volume_hud, "Part/DebugPanel": debug_panel}

if __name__ == "__main__":
    for k, fn in PARTS.items():
        check(fn(), out="out_%s.png" % k.split("/", 1)[1].replace("/", "_"))
