"""Board/app parity sheets (plan Verification 1): renders each mapped board part at scale 2, runs the matching app
snapshot at scale 2 with isolated APPDATA, crops both to their content and writes build/.tmp/parity/<name>.png
(board left, app right) plus report.txt with the bbox sizes. Pass criteria are checked by reading the sheets.
Run: python docs/design/build/parity.py [name-substring ...]   (needs FigCraft and target/debug/vnotch.exe)"""
import glob, importlib.util, os, shutil, subprocess, sys, tempfile
from PIL import Image, ImageChops

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from fcbuild import CLI, _run  # noqa: E402

EXE = os.path.normpath(os.path.join(HERE, "..", "..", "..", "rust", "target", "debug", "vnotch.exe"))
OUT = os.path.join(HERE, ".tmp", "parity")
BG = "#16181d"
PARTS = {}
for p in sorted(glob.glob(os.path.join(HERE, "parts", "[!_]*.py"))):
    spec = importlib.util.spec_from_file_location(os.path.basename(p)[:-3], p)
    m = importlib.util.module_from_spec(spec); sys.modules[spec.name] = m; spec.loader.exec_module(m)
    PARTS.update(getattr(m, "PARTS", {}))
shell = sys.modules.get("shell")
VIEW_OF = {"media": "media", "timer": "timer", "timer-running": "timer", "controls": "controls", "battery": "battery", "battery-empty": "battery",
           "aiusage": "aiusage", "aiusage-empty": "aiusage", "audiomixer": "audiomixer", "camera": "camera", "notes": "notes",
           "secondary": "secondary", "secondary-empty": "secondary"}

def nv(view, env=None):  # expanded notch page
    return ("notch", ["--expanded", "--view", view], env or {})
def pill(kind):
    return ("notch", ["--pill", kind], {})
def ov(spec, expanded=False):
    return ("notch", ["--expanded"] if expanded else [], {"VNOTCH_OVERLAY": spec})
def clip(spec):
    return ("notch", ["--expanded", "--view", "secondary"], {"VNOTCH_CLIPBOARD_SAMPLE": "1", "VNOTCH_CLIPBOARD_OVERLAY": spec})
def win(kind, *a, env=None):
    return (kind, list(a), env or {})

MAP = {
    "Page/media": nv("media", {"VNOTCH_MEDIA_SAMPLE": "1"}),
    "Page/secondary": nv("secondary", {"VNOTCH_CLIPBOARD_SAMPLE": "1"}),
    "Page/secondary-empty": nv("secondary"),
    "Page/timer": nv("timer"),
    "Page/timer-running": nv("timer", {"VNOTCH_TIMER": "running"}),
    "Page/audiomixer": nv("audiomixer"),
    "Page/camera": nv("camera"),
    "Page/aiusage": nv("aiusage", {"VNOTCH_AI_SAMPLE": "ai"}),
    "Page/aiusage-empty": nv("aiusage", {"VNOTCH_AI_SAMPLE": "empty"}),
    "Page/controls": nv("controls"),
    "Page/notes": nv("notes"),
    "Page/battery": nv("battery", {"VNOTCH_BATTERY_SAMPLE": "1"}),
    "Page/battery-empty": nv("battery"),
    "Part/Banner/Quota": ov("quota"), "Part/Banner/App": ov("app"), "Part/Banner/Agent": ov("agent"),
    "Part/VolumeHud": ov("volume"), "Part/DebugPanel": ov("debug", True), "Part/Greeting": ov("greeting:1200"),
    "Window/whats-new": win("changelog", "--fixture"),
    "Window/spotlight-empty": win("spotlight"),
    "Window/spotlight-results": win("spotlight", "--query", "no"),
    "Window/translation-ready": win("translation", "--text", "The notch remembers where you left the cursor.", "--fixture", "ready"),
    "Window/translation-loading": win("translation", "--text", "The notch remembers where you left the cursor.", "--fixture", "loading"),
    "Window/translation-error": win("translation", "--text", "The notch remembers where you left the cursor.", "--fixture", "error"),
    "Window/capture-selecting": win("capture", "--fixture"), "Window/capture-color": win("capture", "--fixture"),
    "Window/setup-welcome": win("setup", "--page", "welcome"), "Window/setup-language": win("setup", "--page", "language"),
    "Window/setup-startup": win("setup", "--page", "startup"), "Window/setup-about": win("setup", "--page", "about"),
    "Window/setup-finish": win("setup", "--page", "finish"), "Window/setup-location-valid": win("setup", "--page", "directory"),
    "Window/setup-terms-unread": win("setup", "--fixture", "terms-unread"), "Window/setup-terms-agreed": win("setup", "--fixture", "terms-agreed"),
    "Window/setup-location-error": win("setup", "--fixture", "location-error"),
    "Window/setup-install-running": win("setup", "--fixture", "install-running"),
    "Window/setup-install-failed": win("setup", "--fixture", "install-failed"), "Window/setup-cancel": win("setup", "--fixture", "cancel"),
    "Window/localsend-menu": clip("card-menu"), "Window/clip-card-menu": clip("menu"), "Window/clip-selection-menu": clip("selection-menu"),
    "Window/clip-approval": clip("approval"), "Window/clip-delete": clip("delete"), "Window/clip-details": clip("details"),
    "Window/clip-groups": clip("groups"), "Window/clip-label": clip("label"), "Window/clip-reset": clip("reset"),
    "Window/clip-toast": clip("toast:plain"), "Window/localsend-waiting": clip("toast:waiting"), "Window/localsend-progress": clip("toast:progress"),
    "Window/localsend-done": clip("toast:done"), "Window/localsend-nonet": clip("toast:warn"), "Window/localsend-rejected": clip("toast:failed"),
}
for n in ["ai", "charging", "download", "garland", "idle", "music", "pet", "privacy", "recording", "sensors", "timer", "voice"]:
    MAP["Pill/" + n] = pill(n)
for n in ["waiting", "progress", "done", "failed"]:
    MAP["Pill/send-" + n] = pill("send")
for part, page in [("advanced", "advanced"), ("ai-usage", "aiusage"), ("appearance", "appearance"), ("behavior", "behavior"),
                   ("performance", "performance"), ("updates", "updates"), ("filetray-localsend-on", "filetray")]:
    MAP["Window/settings-" + part] = ("settings", ["--page", page], {})

def board(name, out):
    node = PARTS[name]()
    if name.startswith("Page/") and shell and name[5:] in VIEW_OF:
        node = shell.wrap(node, VIEW_OF[name[5:]]); node["name"] = name
    w, h = node["width"], node["height"]; node = dict(node, x=20, y=20)
    root = dict(type="frame", x=0, y=0, width=w + 40, height=h + 40, name="preview", props=dict(fill=BG), children=[node], select=False)
    f = os.path.join(tempfile.mkdtemp(prefix="fcp_"), "p.figcraft")
    _run([{"command": "node.create", "params": root}], None, f)
    subprocess.run([CLI, "render", "--scale", "2", "--out", out, f], check=True, capture_output=True)

def app(spec, out, tmp):
    kind, args, env = spec
    e = dict(os.environ, LOCALAPPDATA=os.path.join(tmp, "la"), APPDATA=os.path.join(tmp, "ap"), **env)
    if kind == "settings":  # plan order: settings --page <id> --scale 2 <png>
        cmd = [EXE, "--snapshot-window", kind, *args, "--scale", "2", out]
    else:
        cmd = [EXE, "--snapshot-window", kind, out, *args, "--scale", "2"]
    for _ in range(2):  # renders are occasionally flaky on the first run
        if subprocess.run(cmd, env=e, capture_output=True, timeout=120).returncode == 0 and os.path.exists(out):
            return True
    return False

def content(img, crop=True):
    img = img.convert("RGBA")
    if not crop:
        return img
    # backdrop = the bottom-right pixel (the notch is black at the top-left corner)
    rgb = img.convert("RGB")  # getbbox on RGBA looks at alpha only
    box = ImageChops.difference(rgb, Image.new("RGB", img.size, rgb.getpixel((img.width - 1, img.height - 1)))).getbbox()
    return img.crop(box) if box else img

def main():
    want = sys.argv[1:]
    shutil.rmtree(OUT, ignore_errors=True)
    for d in ("board", "app"):
        os.makedirs(os.path.join(OUT, d))
    tmp = tempfile.mkdtemp(prefix="vnpar_")
    os.makedirs(os.path.join(tmp, "la")); os.makedirs(os.path.join(tmp, "ap"))
    lines = []
    for name, spec in MAP.items():
        if want and not any(w in name for w in want):
            continue
        key = name.replace("/", "_")
        b, a = os.path.join(OUT, "board", key + ".png"), os.path.join(OUT, "app", key + ".png")
        try:
            board(name, b)
        except (SystemExit, subprocess.CalledProcessError) as ex:
            lines.append(f"{name}: board render failed {ex}"); continue
        if not app(spec, a, tmp):
            lines.append(f"{name}: app snapshot failed {spec}"); continue
        window = name.startswith("Window/")
        bi, ai = content(Image.open(b)), content(Image.open(a), crop=not window)
        sheet = Image.new("RGBA", (bi.width + ai.width + 40, max(bi.height, ai.height) + 20), (40, 44, 52, 255))
        sheet.paste(bi, (10, 10)); sheet.paste(ai, (bi.width + 30, 10))
        sheet.convert("RGB").save(os.path.join(OUT, key + ".png"))
        lines.append(f"{name}: board {bi.size} app {ai.size}")
    shutil.rmtree(tmp, ignore_errors=True)
    open(os.path.join(OUT, "report.txt"), "w").write("\n".join(lines) + "\n")
    print("\n".join(lines))

if __name__ == "__main__":
    main()
