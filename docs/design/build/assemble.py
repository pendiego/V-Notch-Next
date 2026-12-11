"""Assembles every part in parts/*.py into docs/design/notch-design-native.figcraft: all notch pieces as native layers,
each Pill/Page/Part frame a main component, colour variables + paint styles + text styles.
Run: python docs/design/build/assemble.py   (needs FigCraft installed)."""
import importlib.util, glob, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fcbuild import *
from theme import *
from fcbuild import _run

HERE = os.path.dirname(os.path.abspath(__file__)); OUT = os.path.join(os.path.dirname(HERE), "notch-design-native.figcraft")
FG, MUTED, BG, W = "#f2f4f8", "#9aa3b2", "#16181d", 2400
PARTS = {}
for p in sorted(glob.glob(os.path.join(HERE, "parts", "[!_]*.py"))):
    spec = importlib.util.spec_from_file_location(os.path.basename(p)[:-3], p); m = importlib.util.module_from_spec(spec); sys.modules[spec.name] = m; spec.loader.exec_module(m)
    PARTS.update(getattr(m, "PARTS", {}))
shell = sys.modules.get("shell")
VIEW_OF = {"media": "media", "timer": "timer", "timer-running": "timer", "controls": "controls", "battery": "battery", "battery-empty": "battery",
           "aiusage": "aiusage", "aiusage-empty": "aiusage", "audiomixer": "audiomixer", "camera": "camera", "notes": "notes", "secondary": "secondary", "secondary-empty": "secondary"}
ORDER = ["media", "secondary", "timer", "audiomixer", "camera", "aiusage", "controls", "notes", "battery"]
def build(name):
    node = PARTS[name]()
    if name.startswith("Page/") and shell and name[5:] in VIEW_OF:
        node = shell.wrap(node, VIEW_OF[name[5:]]); node["name"] = name
    return node

kids, comp_names = [], []
def lab(t, x, y, name="T/caption", size=13, color=MUTED, weight=400):
    kids.append(text(t, x, y, size, color, weight, name=name, fontFamily="Inter"))

def section(prefix, title, x0, y, gap_x=40, gap_y=56):
    names = [n for n in PARTS if n.startswith(prefix)]
    if prefix == "Page/": names.sort(key=lambda n: (ORDER.index(n[5:].split('-')[0]) if n[5:].split('-')[0] in ORDER else 99, n))
    if not names: return y
    lab(title, 60, y, "T/section", 26, FG, 700); y += 56
    x, rowH = x0, 0
    for n in names:
        node = build(n); w, h = node["width"], node["height"]
        if x + w > W - 60: x, y, rowH = x0, y + rowH + gap_y, 0
        node["x"], node["y"] = x, y; kids.append(node); comp_names.append(n)
        lab(n.split("/", 1)[1], x, y + h + 8); x += w + gap_x; rowH = max(rowH, h)
    return y + rowH + 90

lab("V-Notch Next: notch design", 60, 36, "T/title", 44, FG, 700)
lab("Midnight redesign. Native layers, 1x DIPs. Window font Segoe UI. Every Pill/Page/Window/Part/UI frame is a main component.", 60, 100)
y = 150

# ---- 1 Design language -------------------------------------------------------------------------------------------------
lab("1  Design language", 60, y, "T/section", 26, FG, 700); y += 56
for i, line_ in enumerate([
        "Black is the hardware: the notch silhouette stays pure #000 so it melts into the screen edge.",
        "Inside, three quiet surfaces (S1 card, S2 field, S3 selected), one hairline, three ink steps.",
        "One accent (azure) means active, selected, progress. Green, amber, red mean state only.",
        "4 DIP grid, radii 6 / 10 / 14 / 18 / pill, page padding 20, content starts 44 below the screen edge."]):
    lab(line_, 60, y + i * 24, size=15, color=FG)
y += 124
tokens = [("notch", NOTCH), ("surface-1", S1), ("surface-2", S2), ("surface-3", S3), ("hairline", HAIR_STRONG),
          ("ink", INK), ("ink-secondary", INK2), ("ink-tertiary", INK3),
          ("accent", ACCENT), ("accent-soft", ACCENT_SOFT), ("accent-ink", ACCENT_INK), ("on-accent", ON_ACCENT),
          ("ok", OK), ("warn", WARN), ("danger", DANGER)]
for i, (n, c) in enumerate(tokens):
    x0, y0 = 60 + (i % 8) * 280, y + (i // 8) * 110
    kids.append(rect("Swatch/" + n, x0, y0, 64, 64, c, 12, "#3a4050")); lab(f"{n}", x0 + 76, y0 + 16, size=14, color=FG); lab(c, x0 + 76, y0 + 38, size=12)
y += 250
kids.append(frame("T/type-panel", 60, y, 1100, 230, fill=NOTCH, radius=R_LG, stroke=HAIR, clip=False, children=[
    tx("15:40", 24, 14, "display", INK, name="Sample/display"), tx("display 40 bold: clocks; heading 24 bold: window pages", 200, 34, "caption", INK3),
    tx("Clipboard tray", 24, 80, "title", INK, name="Sample/title"), tx("title 15 bold: page and card titles", 200, 83, "caption", INK3),
    tx("Remind me at 15:00, in 10 minutes", 24, 114, "body", INK, name="Sample/body"), tx("body 12.5: content", 340, 116, "caption", INK3),
    tx("5 HOURS", 24, 146, "label", INK2, name="Sample/label"), tx("label 11.5 bold: tabs, buttons, section labels", 200, 148, "caption", INK3),
    tx("Copied just now", 24, 176, "caption", INK2, name="Sample/caption"), tx("caption 10.5: sources, timestamps, hints", 200, 176, "caption", INK3)]))
for i, (r_, n) in enumerate([(R_XS, "6 xs"), (R_SM, "10 sm"), (R_MD, "14 md"), (R_LG, "18 lg"), (R_PILL, "pill")]):
    x0 = 1240 + i * 220 if i < 3 else 1240 + (i - 3) * 220
    y0 = y + (0 if i < 3 else 120)
    kids.append(rect("Radius/" + n, x0, y0, 96, 96 if i < 3 else 48, S2, r_ if r_ < 99 else 24, HAIR_STRONG)); lab(n, x0 + 108, y0 + 36, size=13, color=FG)
y += 290

y = section("UI/", "2  Components", 60, y)
y = section("Pill/", "3  Folded pill content", 60, y)
y = section("Page/", "4  Expanded pages", 60, y)
y = section("Window/", "5  Windows and overlays", 60, y)
y = section("Part/", "6  Parts", 60, y)

lab("7  Structure", 60, y, "T/section", 26, FG, 700); y += 60
def box(t, x, y0, w, fill):
    kids.append(rect("Box", x, y0, w, 64, fill, 8, "#3a4050")); kids.append(text(t, x + 14, y0 + 22, 15, "#101216", 500, name="T/box", fontFamily="Inter"))
box("host.rs: window, region, tray, input", 60, y, 420, "#bcd7ff"); box("shell.rs: tweens, tabs, pages", 560, y, 420, "#c8f0d2")
box("shell.slint + NotchBridge", 1060, y, 420, "#ffe3a8"); box("NotchPage trait + <Name>Bridge", 1560, y, 480, "#f3c6ff")
box("pill.rs + PillCx: folded content", 560, y + 130, 420, "#c8f0d2"); box("overlay: greeting, banners, HUD", 1060, y + 130, 420, "#ffe3a8")
for x0, t in [(480, "tick, pointer"), (980, "properties"), (1480, "active page")]:
    kids.append(dict(type="arrow", x=x0, y=y + 32, width=80, name="Link", props=dict(stroke=MUTED))); lab(t, x0 + 6, y + 8, size=12)
for x0 in (770, 1270):
    kids.append(dict(type="arrow", x=x0, y=y + 84, width=46, name="Link", props=dict(stroke=MUTED, rotation=-90)))
box("settings: SettingsBridge, 9 pages", 60, y + 260, 420, "#bcd7ff"); box("setup + whats_new: wizard, release notes", 560, y + 260, 420, "#c8f0d2")
box("spotlight + translation: floating panels", 1060, y + 260, 420, "#ffe3a8"); box("capture overlay + clipboard dialogs", 1560, y + 260, 480, "#f3c6ff")
y += 390
lab("Geometry (DIPs): nav slot 28, glyph 18, pill-gap 2, gear centre 25.6 from right, pin 81.2 (178 on clipboard), page boxes 480x147 to 620x378.", 60, y)
lab("Motion: expand/collapse cubic-bezier(0.32, 0.72, 0, 1); idle notch draws no frames; folded edge drift 30 fps.", 60, y + 26)

d = os.path.join(os.path.dirname(OUT), "build", ".tmp"); os.makedirs(d, exist_ok=True)
f1, f2 = os.path.join(d, "1.figcraft"), os.path.join(d, "2.figcraft")
_run([{"command": "node.create", "params": dict(type="frame", x=0, y=0, width=W, height=y + 80, name="V-Notch Next design", props=dict(fill=BG), children=kids, select=False)}], None, f1)
finds = [{"command": "node.find", "params": {"name": n, "type": "frame", "limit": 50}} for n in comp_names]
finds += [{"command": "node.find", "params": {"name": "Swatch/", "limit": 50}}] + [{"command": "node.find", "params": {"name": t, "type": "text", "limit": 400}} for t in ("T/title", "T/section", "T/caption", "T/box")]
res = _run(finds, f1)
ids = {}
for n, r in zip(comp_names, res):   # exact-name match among substring hits, top-level (shallowest = first)
    ids[n] = r["ids"][0]
sw = res[len(comp_names)]["ids"]; ts = dict(zip(("title", "section", "caption", "box"), (r["ids"] for r in res[len(comp_names) + 1:])))
steps = [{"command": "variable.createCollection", "params": {"name": "Notch tokens"}}]
steps += [{"command": "variable.create", "params": dict(collection="Notch tokens", name="color/" + n, type="color", value=c)} for n, c in tokens]
steps += [{"command": "variable.create", "params": dict(collection="Notch tokens", name="dip/" + n, type="number", value=v)}
          for n, v in [("nav-slot", 28), ("nav-glyph", 18), ("nav-pill-gap", 2), ("gear-right", 25.6), ("pin-right", 81.2), ("pin-right-clipboard", 178)]]
for sid, (n, _) in zip(sw, tokens):
    steps += [{"command": "variable.bind", "params": dict(ids=[sid], field="fill", variable="color/" + n)},
              {"command": "style.create", "params": dict(type="paint", name="Notch/" + n, **{"from": sid})},
              {"command": "style.bind", "params": dict(style="Notch/" + n, field="fill", variable="color/" + n)}]
for key, label in [("title", "Notch/Title"), ("section", "Notch/Section"), ("caption", "Notch/Caption"), ("box", "Notch/Box label")]:
    steps += [{"command": "style.create", "params": dict(type="text", name=label, **{"from": ts[key][0]})}, {"command": "style.apply", "params": dict(ids=ts[key], style=label)}]
steps += [{"command": "component.create", "params": {"ids": [i]}} for i in ids.values()]
_run(steps, f1, f2); _run([], f2, OUT)
print("wrote", OUT, len(comp_names), "components")
