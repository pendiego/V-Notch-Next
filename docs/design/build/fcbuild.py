"""Shared helpers for the native FigCraft notch board. A part module exposes `build() -> dict`: ONE top-level frame node
(nested `children`), named `Pill/<x>` or `Page/<x>` or `Part/<x>`; the assembler makes every such frame a main component.
Node dicts are node.create params: {type: frame|rectangle|ellipse|text|vector|line|arrow, x, y, width, height, name, props, children}.
x/y are relative to the parent frame, in DIPs (1x). Reference screenshots in ../assets are scale 2."""
import json, os, subprocess, sys, tempfile
CLI = r"C:\Program Files\ArtCraft\FigCraft\figcraft-cli.exe"
FONT = "Segoe UI Variable Display"
BLACK, WHITE, DIM, PIN_ON, GREEN, ORANGE, RED = "#000000", "#ffffff", "#ffffff99", "#f5c84b", "#30d158", "#ff9f0a", "#ff453a"

def _n(type, name, props, children, **k):
    d = dict(type=type, name=name, props={kk: v for kk, v in props.items() if v is not None}, **{kk: v for kk, v in k.items() if v is not None})
    if children: d["children"] = children
    return d

def frame(name, x, y, w, h, fill=None, radius=None, clip=True, stroke=None, children=None, **props):
    return _n("frame", name, dict(fill=fill or "none", cornerRadius=radius, clipsContent=clip, stroke=stroke, **props), children, x=x, y=y, width=w, height=h)

def rect(name, x, y, w, h, fill, radius=None, stroke=None, **props):
    return _n("rectangle", name, dict(fill=fill, cornerRadius=radius, stroke=stroke, **props), None, x=x, y=y, width=w, height=h)

def ellipse(name, x, y, w, h, fill, stroke=None, **props):
    return _n("ellipse", name, dict(fill=fill, stroke=stroke, **props), None, x=x, y=y, width=w, height=h)

def text(t, x, y, size=12, color=WHITE, weight=400, w=None, name=None, **props):
    """Top-left (x, y). `w` fixes the width (wraps). fontFamily defaults to the notch's window font."""
    return _n("text", name or t[:24], {**dict(fontSize=size, fontWeight=weight, fontFamily=FONT, fill=color), **props}, None, text=t, x=x, y=y, width=w)

def icon(name, path, x, y, size, color=WHITE, viewbox=256):
    """An SVG path (the `icon_data.rs` paths use a 256 viewbox) scaled to size x size at (x, y)."""
    return _n("vector", name, dict(fill=color), None, path=path, x=x, y=y, width=size, height=size)

def line(name, x, y, length, color=DIM, weight=1, rotation=None):
    return _n("line", name, dict(stroke=color, strokeWeight=weight, rotation=rotation), None, x=x, y=y, width=length)

def _run(steps, src=None, dst=None):
    d = tempfile.mkdtemp(prefix="fcp_"); p = os.path.join(d, "s.json"); json.dump(steps, open(p, "w"))
    r = subprocess.run([CLI, "run", p] + (["--in", src] if src else []) + (["--out", dst] if dst else []), capture_output=True, text=True)
    res = [json.loads(l) for l in r.stdout.splitlines() if l.startswith("{")]
    bad = [x for x in res if not x.get("ok", True)]
    if r.returncode or bad: sys.exit(f"figcraft-cli failed: {bad[:2]}\n{r.stdout[-600:]}\n{r.stderr[-600:]}")
    return [x["result"] for x in res]

def preview(node, out_png, bg="#16181d", margin=20):
    """Render one part on its own: python parts/<x>.py writes <out_png> (1x). Compare with ../assets/<ref>.png (2x)."""
    w, h = node["width"], node["height"]; node = dict(node, x=margin, y=margin)
    root = dict(type="frame", x=0, y=0, width=w + 2 * margin, height=h + 2 * margin, name="preview", props=dict(fill=bg), children=[node], select=False)
    f = os.path.join(tempfile.mkdtemp(prefix="fcp_"), "p.figcraft")
    _run([{"command": "node.create", "params": root}], None, f)
    subprocess.run([CLI, "render", "--out", out_png, f], check=True, capture_output=True)
    return out_png

def check(node, ref_png=None, out="preview.png"):
    """Entry point for `python parts/<x>.py`: builds, renders to <out>, prints the path."""
    print(preview(node, os.path.abspath(out)))
