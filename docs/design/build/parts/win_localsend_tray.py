"""LocalSend in the clipboard tray, "Midnight" language: the card menu with its "Send to <alias>" group (and the Private
variant without it), and the status toast of each send state. Built on win_capture_overlays (menu metrics, toast strip,
notch page) and overlays (glyph fitting). Strings: section 6 of docs/plans/envio-localsend.md, used verbatim until they are in
Locales/en.json (then the NEW table below goes away).
Device names are sample aliases. The phone glyph is the app's DEV_PHONE; the tablet is drawn (no tablet glyph exists)."""
import math, os, re, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
sys.path.insert(0, HERE)
from fcbuild import frame, rect, ellipse
from theme import S2, S3, HAIR, HAIR_STRONG, INK, INK2, TRACK, ACCENT, OK, WARN, DANGER, R_XS, R_LG, NOTCH, TYPE, tx, progress
from overlays import vec, fit_icon
import win_capture_overlays as wco

NEW = {
    "clipboard.sendTo": "Send to {0}",
    "clipboard.sendWaiting": "Waiting for {0} to accept…",
    "clipboard.sendProgress": "Sending to {0}… {1}%",
    "clipboard.sendDone": "Sent to {0}",
    "clipboard.sendRejected": "{0} declined",
    "clipboard.sendPin": "{0} asks for a PIN, which isn't supported yet",
    "clipboard.sendNoNetwork": "LocalSend needs a local network connection",
    "clipboard.sendPortBusy": "Another app is using port 53317, so LocalSend devices can't be found",
}


def tr(key):
    return wco.LOC[key] if key in wco.LOC else NEW[key]


_ICON = os.path.join(HERE, *[".."] * 4, "rust", "crates", "vnotch-app", "src", "icon_data.rs")
PHONE = re.search(r'pub const DEV_PHONE: &str = "([^"]*)";', open(_ICON, encoding="utf8").read()).group(1)

DEVICES = ("phone", "tablet")
ALIASES = [("phone", "Pixel 8"), ("phone", "Ana's iPhone"), ("tablet", "Galaxy Tab S9")]
ALIAS = "Pixel 8"

# state glyph box and toast metrics (DIPs)
G_BOX, G_GAP, P_PAD, BAR_GAP, BAR_W = 16, 10, 14, 12, 72
TOAST_H = {1: 28, 2: 44}


# ---- glyphs --------------------------------------------------------------------------------------------------------------

def stroked(name, d, bx, by, color, sw=2):
    """A stroke-only path written in a 16 DIP box at (bx, by); vec() moves it to its own bounds."""
    n = vec(name, d, fill="none", stroke=color, strokeWeight=sw, strokeCap="round", strokeJoin="round")
    n["x"], n["y"] = round(bx + n["x"], 2), round(by + n["y"], 2)
    return n


def device_glyph(kind, cx, cy, color):
    if kind == "phone":
        return fit_icon("Icon", PHONE, cx, cy, 12, color, canvas=256)
    return rect("Icon", cx - 6, cy - 4.5, 12, 9, "none", radius=2, stroke=color, strokeWeight=1.4)


def state_glyph(kind, x, cy):
    """The 16 DIP leading glyph of a toast: its colour and shape say the state, the words say it again."""
    by = cy - G_BOX / 2
    if kind == "wait":
        return [ellipse(f"Dot {i + 1}", x + c - 1.75, cy - 1.75, 3.5, 3.5, ACCENT + a)
                for i, (c, a) in enumerate([(3, ""), (8, "99"), (13, "4d")])]
    if kind == "arrow":
        return [fit_icon("Icon", wco.G["ARROW"], x + 8, cy, 14, ACCENT)]
    if kind == "lock":
        return [fit_icon("Icon", wco.G["LOCK"], x + 8, cy, 14, WARN)]
    if kind == "ok":
        return [stroked("Icon", "M3.4 8.6 L6.6 11.8 L12.6 4.8", x, by, OK)]
    if kind == "x":
        return [stroked("Icon", "M3.8 3.8 L12.2 12.2 M12.2 3.8 L3.8 12.2", x, by, DANGER)]
    if kind == "alert":
        return [stroked("Icon", "M8 2.6 L14.2 13.4 L1.8 13.4 Z M8 6.4 L8 9.6 M8 11.2 L8 11.6", x, by, WARN, 1.6)]
    raise ValueError(kind)


# ---- card menu -----------------------------------------------------------------------------------------------------------

def menu(name, rows, hover):
    """The card menu of win_capture_overlays.card_menu, with device rows: a 20 DIP badge on S2 and the device glyph in it.
    rows: (glyph, label, danger) or None for a separator; hover: index into rows."""
    h = 2 * wco.MPAD + sum(wco.SEP if r is None else wco.ROW for r in rows)
    kids, y = [], wco.MPAD
    for i, r in enumerate(rows):
        if r is None:
            kids.append(rect("Separator", 14, y + 5, 192, 1, HAIR))
            y += wco.SEP
            continue
        glyph, label, danger = r
        on = i == hover
        ink = DANGER if danger else (INK if on else INK2)
        cy = y + wco.ROW / 2
        if on:
            kids.append(rect("Hover", wco.MPAD, y + 1, 210, wco.ROW - 2, S3, R_XS))
        if glyph in DEVICES:
            kids.append(ellipse("Badge", wco.MPAD + 8, y + 7, 20, 20, S2))
            kids.append(device_glyph(glyph, wco.MPAD + 18, cy, ink))
        else:
            kids.append(fit_icon("Icon", wco.G[glyph], wco.MPAD + 18, cy, 14, ink))
        kids.append(wco.vmid(label, wco.MPAD + 36, y, wco.ROW, "body", ink, name="Label"))
        y += wco.ROW
    return wco.group(name, 0, 0, wco.MENU_W, h, kids, fill=NOTCH, radius=R_LG, stroke=HAIR)


TOP = [("COPY", "clipboard.copy", False), ("TEXT", "clipboard.pastePlain", False), ("PIN", "clipboard.pin", False),
       ("INFO", "clipboard.details", False), ("IMAGES", "clipboard.showQr", False)]
BOTTOM = [("SHOPPING", "clipboard.groups", False), ("PERSONAL", "clipboard.movePersonal", False),
          ("ARCHIVE", "clipboard.archive", False), None, ("DELETE", "clipboard.delete", True)]


def rows_for(devices):
    """Base card rows; with devices, a separator, one 'Send to' row each, and a separator before the management rows."""
    top = [(g, wco.loc(k), d) for g, k, d in TOP]
    bottom = [None if r is None else (r[0], wco.loc(r[1]), r[2]) for r in BOTTOM]
    if not devices:
        return top + [None] + bottom
    sends = [(kind, tr("clipboard.sendTo").replace("{0}", alias), False) for kind, alias in devices]
    return top + [None] + sends + [None] + bottom


def localsend_menu():
    # hover on the first device row: index 5 is the separator after the QR row, 6 is the device
    return menu("Window/localsend-menu", rows_for(ALIASES), hover=len(TOP) + 1)


def localsend_private_menu():
    return menu("Window/localsend-private-menu", rows_for([]), hover=3)


# ---- status toasts -------------------------------------------------------------------------------------------------------

def wait_bar(x, y):
    return [rect("Track", x, y, BAR_W, 4, TRACK, 2), rect("Sweep", x + 18, y, 30, 4, ACCENT, 2)]


def send_toast(name, glyph, lines, bar=None):
    """Toast on the clip-toast page: leading 16 DIP state glyph, text, trailing progress (bar: None, "wait" or 0..1).
    Width hugs the content, up to 520."""
    lh = wco.line_h("body")
    body_w = max(wco.text_w(t, TYPE["body"][0]) for t in lines)
    w = round(P_PAD + G_BOX + G_GAP + body_w + (BAR_GAP + BAR_W if bar is not None else 0) + P_PAD)
    assert w <= 520, f"{name}: {w} DIP"
    h = TOAST_H[len(lines)]
    x = round((wco.PW - w) / 2, 1)
    y = wco.ZONE_Y + wco.ZONE_H - 8 - h
    cy = y + h / 2
    tx0 = x + P_PAD + G_BOX + G_GAP
    kids = state_glyph(glyph, x + P_PAD, cy)
    if len(lines) == 1:
        kids.append(wco.vmid(lines[0], tx0, y, h, "body", INK, name="Text"))
    else:
        top = y + (h - len(lines) * lh) / 2
        kids += [tx(t, tx0, round(top + i * lh, 2), "body", INK, name="Text") for i, t in enumerate(lines)]
    bx, by = x + w - P_PAD - BAR_W, cy - 2
    if bar == "wait":
        kids += wait_bar(bx, by)
    elif bar is not None:
        kids.append(progress(bx, by, BAR_W, bar))
    toast = wco.group("Toast", x, y, w, h, kids, fill=S2, radius=h / 2, stroke=HAIR_STRONG)
    return wco.page(name, wco.strip() + [toast])


def toast(name, glyph, text, bar=None):
    return lambda: send_toast(name, glyph, [text], bar)


def portbusy():
    head, tail = tr("clipboard.sendPortBusy").split(", so ")
    return send_toast("Window/localsend-portbusy", "alert", [head + ",", "so " + tail])


PARTS = {
    "Window/localsend-menu": localsend_menu,
    "Window/localsend-private-menu": localsend_private_menu,
    "Window/localsend-waiting": toast("Window/localsend-waiting", "wait",
                                      tr("clipboard.sendWaiting").replace("{0}", ALIAS), "wait"),
    "Window/localsend-progress": toast("Window/localsend-progress", "arrow",
                                       tr("clipboard.sendProgress").replace("{0}", ALIAS).replace("{1}", "62"), 0.62),
    "Window/localsend-done": toast("Window/localsend-done", "ok", tr("clipboard.sendDone").replace("{0}", ALIAS)),
    "Window/localsend-rejected": toast("Window/localsend-rejected", "x", tr("clipboard.sendRejected").replace("{0}", ALIAS)),
    "Window/localsend-pin": toast("Window/localsend-pin", "lock", tr("clipboard.sendPin").replace("{0}", ALIAS)),
    "Window/localsend-nonet": toast("Window/localsend-nonet", "alert", tr("clipboard.sendNoNetwork")),
    "Window/localsend-portbusy": portbusy,
}

if __name__ == "__main__":
    from fcbuild import check
    for k, fn in PARTS.items():
        check(fn(), out="out_%s.png" % k.split("/", 1)[1])
