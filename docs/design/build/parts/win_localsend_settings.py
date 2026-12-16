"""File Tray page with the LocalSend send group (docs/plans/envio-localsend.md sections 2, 5, 6) in the Midnight settings shell.

Window/settings-filetray-localsend-off: the File Tray rows of pages.rs FILE_TRAY, with the group "Send to phone with LocalSend" (off) and its hint right after settings.trayDeleteSensitive (plan section 2); the FILTERS & LIMITS rows follow it.
Window/settings-filetray-localsend-draft: the toggle flipped on but not applied yet (unsaved dot, Apply enabled). Nothing is discovered yet: the plan starts discovery when the tray opens with the saved setting on.
Window/settings-filetray-localsend-on: the setting applied (no unsaved dot, Apply disabled) with a note that devices show up in the card menu while the tray is open.
Shell, rows and blocks come from win_settings.py. All states scroll to the same offset: the viewport starts with the last two rows before the group, so everything above it is identical in all states, and the rows after the group fill the viewport to the footer.
Copy: Locales/en.json, plus the plan section 6 keys (added to the in-memory catalogue here, not yet in Locales/*.json) and one
key this file introduces for the applied note (NEW).
"""
import os, re, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.dirname(HERE))
import win_settings as ws
from fcbuild import *
from theme import *
from overlays import fit_icon

NEW = {
    "settings.trayLocalSend": "Send to phone with LocalSend",
    "settings.trayLocalSend.hint": "Lists nearby devices running the LocalSend app in the card menu. Windows may ask to allow network access the first time.",
    "settings.trayLocalSend.applied": "Nearby devices appear in the card menu while the tray is open.",
}
ws.LOC.update(NEW)

_ICON_SRC = os.path.join(ws.REPO, "rust", "crates", "vnotch-app", "src", "icon_data.rs")
DEV_PHONE = re.search(r'pub const DEV_PHONE: &str = "([^"]*)";', open(_ICON_SRC, encoding="utf-8").read()).group(1)
EXCLUDED = "1Password;Bitwarden;KeePass;KeePassXC;Dashlane;LastPass;Enpass;NordPass"
ANCHOR_INSET = ws.GAP                  # the row two above the group sits one row gap below the viewport top (no sliver of the card above)


def applied_note(oy):
    """Caption under the hint once the setting is applied: discovery runs only while the tray is open (plan section 5)."""
    lh = ws.LH("caption")
    return [ellipse("Status/dot", ws.CHILD + 4, oy + (lh - 6) / 2, 6, 6, INK3),
            tx(ws.t("settings.trayLocalSend.applied"), ws.CHILD + 16, oy, "caption", INK2, w=ws.CW - ws.CHILD - 16)], lh + ws.GAP



def build(name, on, dirty):
    rows = [
        [ws.S("settings.trayAdvanced")],
        [ws.N("settings.trayAdvanced.hint")],
        [ws.T("settings.trayCaptureText", True)],
        [ws.T("settings.trayCaptureImages", True)],
        [ws.T("settings.trayCaptureFiles", True)],
        [ws.T("settings.trayDeleteSensitive", False)],
    ]
    anchor = len(rows)
    rows += [[ws.T("settings.trayLocalSend", on)], [ws.N("settings.trayLocalSend.hint")]]
    if on and not dirty:
        rows += [applied_note]
    rows += [
        [ws.S("settings.secTrayLimits")],
        [ws.SL("settings.trayCaptureDelay", 0.079, "250 ms")],
        [ws.TX("settings.trayExcludedApps", EXCLUDED)],
        [ws.SL("settings.trayMaxEntries", 0.049, "500")],
        [ws.SL("settings.trayMaxSize", 0.122, "2048 MB")],
        [ws.SL("settings.trayRetentionDays", 0.008, "30 days")],
    ]

    stack, y, starts = [], 0, []
    for blk in rows:
        starts.append(y)
        nodes, h = blk(y) if callable(blk) else ws.block(blk, y)
        stack += nodes
        y += h
    off = starts[anchor - 2] - ANCHOR_INSET
    for n in stack:
        n["y"] -= off
    ws.STATE_NAV = "filetray"
    viewport = frame("Viewport", ws.CX, ws.VP_Y, ws.CW, ws.VP_H, fill="none", clip=True, children=stack)
    body = frame("Body", 0, 0, ws.WIN_W, ws.WIN_H, fill=WIN_BG, radius=R_LG, stroke=HAIR, clip=True,
                 children=ws.sidebar() + ws.header("settings.trayAdvanced", "settings.trayAdvanced.hint", dirty)
                 + [viewport] + ws.footer(dirty))
    return frame(f"Window/{name}", 0, 0, ws.WIN_W, ws.WIN_H, fill="none", clip=False, children=[body])


PARTS = {
    "Window/settings-filetray-localsend-off": lambda: build("settings-filetray-localsend-off", False, False),
    "Window/settings-filetray-localsend-draft": lambda: build("settings-filetray-localsend-draft", True, True),
    "Window/settings-filetray-localsend-on": lambda: build("settings-filetray-localsend-on", True, False),
}

if __name__ == "__main__":
    for key, fn in PARTS.items():
        check(fn(), out=f"out_{key.split('/')[1]}.png")
    print("keys without a locale value:", sorted(ws.MISSING) or "none")
