"""Setup wizard and What's New windows in the Midnight language: Window/setup-<state> at 560 x 400 (every wizard page, plus
the terms, location, install and cancel states) and Window/whats-new at 520 x 400.

Structure follows ui/setup/setup.slint, ui/whats_new/whats_new.slint and setup_wizard/wizard.rs (step order, footer rules).
Copy comes from Locales/en.json. The release notes and the install path are sample copy: the app fetches the first from
the network and the second is chosen by the installer.
"""
import json, math, os, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
from fcbuild import *
from theme import *
from PIL import ImageFont

REPO = os.path.normpath(os.path.join(HERE, "..", "..", "..", ".."))
LOC = json.load(open(os.path.join(REPO, "Locales", "en.json"), encoding="utf-8"))

W_SETUP, H_SETUP, W_NEWS, H_NEWS = 560, 400, 520, 400
CX, CW = 170, 378            # setup content column, right of the 142 DIP sidebar
LH = 1.33                    # Segoe UI line height in em (theme._mid uses the same)
STEPS = ["language", "welcome", "terms", "about", "location", "startup", "install", "finish"]
STEP = {k: i for i, k in enumerate(STEPS)}
BRAND = "V-Notch Next"       # branding.rs DISPLAY_NAME

_FONT = {True: "C:/Windows/Fonts/segoeuib.ttf", False: "C:/Windows/Fonts/segoeui.ttf"}


def loc(key, *args):
    s = LOC[key]
    for i, a in enumerate(args):
        s = s.replace("{%d}" % i, str(a))
    return s


def tw(s, size, bold):
    """Width in DIPs of one line of Segoe UI (as controls_battery.py measures it)."""
    return ImageFont.truetype(_FONT[bold], round(size * 10)).getlength(s) / 10


def wrap(t, role, w):
    """Lines of `t` in a type role at width w: greedy word wrap, '\\n' starts a new paragraph (blank lines kept)."""
    size, bold = TYPE[role]
    out = []
    for para_text in t.split("\n"):
        cur = ""
        for word in para_text.split(" "):
            cand = f"{cur} {word}" if cur else word
            if cur and tw(cand, size, bold) > w:
                out.append(cur)
                cur = word
            else:
                cur = cand
        out.append(cur)
    return out


def block_h(t, role, w):
    return len(wrap(t, role, w)) * TYPE[role][0] * LH


def para(t, role, x, y, w, color, name=None):
    """A wrapped text block: (node, height)."""
    return tx(t, x, y, role, color, w=w, name=name), block_h(t, role, w)


def header(heading, body=None, y=24):
    """The page heading (display role) and its body under it. Returns (nodes, y below the block)."""
    node, h = para(heading, "heading", CX, y, CW, INK, name="Heading")
    kids, y = [node], y + h
    if body:
        node, h = para(body, "body", CX, y + 10, CW, INK2, name="Body")
        kids.append(node)
        y += 10 + h
    return kids, y


def seg(name, x1, y1, x2, y2, color, weight):
    """A straight stroke from (x1, y1) to (x2, y2): a line node centred on its midpoint, turned to the angle."""
    length = math.hypot(x2 - x1, y2 - y1)
    mx, my = (x1 + x2) / 2, (y1 + y2) / 2
    return line(name, mx - length / 2, my, length, color, weight, rotation=-math.degrees(math.atan2(y2 - y1, x2 - x1)))


def glyph(name, x, y, side, color, pts, weight):
    """A glyph given in a 24-unit box (pts), scaled to side x side at (x, y) and drawn as strokes."""
    k = side / 24
    kids = [seg(f"{name}/{i}", pts[i][0] * k, pts[i][1] * k, pts[i + 1][0] * k, pts[i + 1][1] * k, color, weight)
            for i in range(len(pts) - 1)]
    return frame(name, x, y, side, side, clip=False, children=kids)


def tick(name, x, y, side, color):
    return glyph(name, x, y, side, color, [(5, 12.5), (10, 17), (19, 7)], max(1.6, side * 0.16))


def chevron(name, x, y, side, color, left=True):
    pts = [(15, 6), (9, 12), (15, 18)] if left else [(9, 6), (15, 12), (9, 18)]
    return glyph(name, x, y, side, color, pts, 2)


def checkbox(name, x, y, on):
    """18 DIP box: accent with a dark tick when on, an outlined S2 box when off."""
    if not on:
        return rect(name, x, y, 18, 18, S2, R_XS, stroke=HAIR_STRONG)
    return frame(name, x, y, 18, 18, fill=ACCENT, radius=R_XS, clip=False, children=[tick("Tick", 2, 2, 14, ON_ACCENT)])


def window(name, w, h, kids):
    """Transparent window frame; the WIN_BG body carries the rounded corners and the hairline."""
    body = frame("Frame/Body", 0, 0, w, h, fill=WIN_BG, radius=R_LG, stroke=HAIR, children=kids)
    return frame(name, 0, 0, w, h, clip=False, children=[body])


# ---------------------------------------------------------------- setup wizard chrome

def sidebar(current):
    """Brand, tagline and the step rail: a done step shows an OK check, the current one an accent disc, later ones stay dim."""
    kids = [rect("Sidebar", 12, 12, 142, 312, WIN_SIDEBAR, R_MD),
            tx(BRAND, 30, 30, "title", INK, w=118, name="Brand"),
            tx(loc("setup.tagline"), 30, 54, "caption", INK2, w=118, name="Tagline")]
    top, pitch = 100, 24
    kids.append(rect("Rail", 37.5, top + 8, 1, pitch * (len(STEPS) - 1), HAIR_STRONG))
    for i, key in enumerate(STEPS):
        y = top + i * pitch
        if i < current:
            kids += [ellipse(f"Step/{key}/Disc", 30, y, 16, 16, OK_SOFT), tick(f"Step/{key}/Check", 33, y + 3, 10, OK)]
            ink = INK2
        elif i == current:
            kids += [ellipse(f"Step/{key}/Disc", 30, y, 16, 16, ACCENT), ellipse(f"Step/{key}/Dot", 35, y + 5, 6, 6, ON_ACCENT)]
            ink = INK
        else:
            kids += [ellipse(f"Step/{key}/Disc", 30, y, 16, 16, S2), ellipse(f"Step/{key}/Dot", 35, y + 5, 6, 6, INK3)]
            ink = INK3
        kids.append(tx(loc(f"setup.step.{key}"), 54, y + 1, "label", ink, w=92, name=f"Step/{key}"))
    return kids


def footer(buttons):
    """The footer hairline and right-aligned buttons in display order: (label, kind, width, enabled)."""
    span = sum(b[2] for b in buttons) + 8 * max(0, len(buttons) - 1)
    x = W_SETUP - 12 - span
    kids = [rect("Footer/Rule", 0, 336, W_SETUP, 1, HAIR_STRONG)]
    for label, kind, w, enabled in buttons:
        b = button(label, x, 351, w, 34, kind=kind)
        if not enabled:
            b["props"]["opacity"] = 0.4
        kids.append(b)
        x += w + 8
    return kids


def nav(next_label, back=True, next_on=True):
    """Cancel, Back, then the primary Next (Continue). The first page has no Back."""
    buttons = [(loc("setup.btn.cancel"), "ghost", 116, True)]
    if back:
        buttons.append((loc("setup.btn.back"), "secondary", 116, True))
    buttons.append((next_label, "primary", 132, next_on))
    return footer(buttons)


def setup(name, current, kids, buttons):
    return window(name, W_SETUP, H_SETUP, sidebar(current) + kids + buttons)


# ---------------------------------------------------------------- setup pages

LANGUAGES = [("English", "English", True), ("Português", "Portuguese", False), ("Español", "Spanish", False),
             ("Français", "French", False), ("Deutsch", "German", False), ("日本語", "Japanese", False),
             ("中文", "Chinese", False), ("Tiếng Việt", "Vietnamese", False)]


def p_language():
    kids, y = header(loc("setup.language.headline"), loc("setup.language.description"))
    for i, (native, english, on) in enumerate(LANGUAGES):
        x, yy = CX + (i % 4) * 96.5, y + 20 + (i // 4) * 42
        kids.append(frame(f"Language/{english}", x, yy, 88.5, 36, fill=ACCENT_SOFT if on else S1, radius=R_SM,
                          stroke=ACCENT if on else HAIR_STRONG, clip=False, children=[
                              tx(native, 0, 5, "label", ACCENT_INK if on else INK, w=88.5, align="CENTER", name="Native"),
                              tx(english, 0, 20, "caption", INK2 if on else INK3, w=88.5, align="CENTER", name="English")]))
    return setup("Window/setup-language", STEP["language"], kids, nav(loc("setup.btn.continue"), back=False))


def p_welcome():
    # The headline already says "Welcome to Notch.", so the body starts at its second paragraph.
    body = loc("setup.welcome.body").split("\n\n", 1)[1]
    kids, _ = header(loc("setup.welcome.headline"), body, y=48)
    return setup("Window/setup-welcome", STEP["welcome"], kids, nav(loc("setup.btn.continue")))


TERMS_TEXT = [
    ("V-Notch - Terms of Use", "title", INK),
    ("Effective date: October 31, 2026", "body", INK2),
    ("1. Scope and assent", "label", INK),
    ("These Terms describe the maintainer's official distribution channels, ancillary communications, optional network "
     "features, project branding, and general risk allocation to the extent permitted by applicable law. They are presented "
     "for your review before installation or use where reasonably practicable.", "body", INK2),
    ("2. Open-source rights, attribution and branding", "label", INK),
    ("The project identifies its own original code as licensed under Apache License 2.0; see LICENSE. You may use, modify, "
     "fork, redistribute and sell copies of material to which that license validly applies, in source or object form, "
     "subject to its conditions.", "body", INK2),
]


def p_terms(agreed):
    kids, y = header(loc("setup.terms.headline"), loc("setup.terms.description"))
    box_y = y + 12
    box_h = 262 - box_y                       # the box ends above the status line at 276
    inner_w = CW - 28 - 10                    # 14 DIP padding each side, 10 DIP for the scroll track
    blocks, cy = [], 14
    for t, role, color in TERMS_TEXT:
        node, h = para(t, role, 14, cy, inner_w, color)
        blocks.append(node)
        cy += h + (12 if role == "body" else 6)
    content_h = cy
    offset = min(0, box_h - content_h) if agreed else 0   # agreed = scrolled to the end
    box_kids = [frame("Terms/Content", 0, offset, CW, content_h, clip=False, children=blocks)]
    if content_h > box_h:
        thumb_h = max(28, box_h * box_h / content_h)
        thumb_y = (box_h - thumb_h) * (-offset / (content_h - box_h))
        box_kids.append(rect("Terms/Scroll", CW - 9, thumb_y, 4, thumb_h, INK3, 2))
    kids.append(frame("Terms/Box", CX, box_y, CW, box_h, fill=S1, radius=R_MD, stroke=HAIR_STRONG, children=box_kids))
    if agreed:
        kids.append(tx(f"\u2713 {loc('setup.terms.scrollCompleted')}", CX, 276, "label", OK, w=CW, name="Status"))
    else:
        kids.append(tx(f"\u2193 {loc('setup.terms.scrollHint')}", CX, 276, "label", INK2, w=CW, name="Status"))
    box = checkbox("Terms/Agree", CX, 296, agreed)
    if not agreed:
        box["props"]["opacity"] = 0.5        # the box stays inert until the terms are read to the end
    kids.append(box)
    kids.append(tx(loc("setup.terms.checkbox"), CX + 28, 297, "body", INK if agreed else INK3, w=CW - 28, name="Label"))
    name = "Window/setup-terms-agreed" if agreed else "Window/setup-terms-unread"
    return setup(name, STEP["terms"], kids, nav(loc("setup.btn.continue"), next_on=agreed))


def p_about():
    eyebrow = loc("setup.intro.eyebrow")
    ew = tw(eyebrow, 10.5, False) + 22
    kids = [frame("About/Eyebrow", CX, 20, ew, 22, fill=S2, radius=R_PILL, clip=False,
                  children=[tx(eyebrow, 11, 4.5, "caption", INK2, name="Eyebrow")])]
    head, y = header(loc("setup.intro.headline"), loc("setup.intro.lead"), y=20 + 22 + 10)
    kids += head
    y += 14
    cards = [(loc("setup.intro.projectTitle"), loc("setup.intro.projectBody")),
             (loc("setup.intro.sourceTitle"), loc("setup.intro.sourceBody"))]
    for i, (title, body) in enumerate(cards):
        tn, th = para(title, "label", 12, 12, CW - 24, INK, name="Title")
        bn, bh = para(body, "body", 12, 12 + th + 4, CW - 24, INK2, name="Body")
        h = 12 + th + 4 + bh + 12
        kids.append(card(f"About/Card {i + 1}", CX, y, CW, h, fill=S1, radius=R_MD, stroke=HAIR, children=[tn, bn]))
        y += h + 6
    return setup("Window/setup-about", STEP["about"], kids, nav(loc("setup.btn.continue")))


def p_location(error):
    kids, y = header(loc("setup.directory.headline"), loc("setup.directory.description"))
    fy = y + 16
    kids.append(frame("Location/Field", CX, fy, CW, 40, fill=S2, radius=R_SM, stroke=DANGER if error else HAIR_STRONG,
                      children=[] if error else [tx("C:\\Users\\you\\AppData\\Local\\Programs\\V-Notch Next", 12, 12, "body",
                                                    INK, w=CW - 24, name="Path")]))
    by = fy + 40 + 10
    kids.append(button(loc("setup.directory.browse"), CX + CW - 112, by, 112, 30, kind="secondary", name="Button/Browse"))
    if error:
        node, _ = para(loc("setup.directory.required"), "body", CX, by + 30 + 12, CW, DANGER, name="Error")
        kids.append(node)
    name = "Window/setup-location-error" if error else "Window/setup-location-valid"
    return setup(name, STEP["location"], kids, nav(loc("setup.btn.continue")))


def p_startup():
    kids, y = header(loc("setup.startup.headline"), loc("setup.startup.description"))
    ry = y + 24
    kids += [checkbox("Startup/Checkbox", CX, ry, True),
             tx(loc("setup.startup.checkbox"), CX + 30, ry + 1, "body", INK, w=CW - 30, name="Label")]
    return setup("Window/setup-startup", STEP["startup"], kids, nav(loc("setup.btn.continue")))


def p_install(failed):
    kids, y = header(loc("setup.install.headline"))
    if failed:
        status, color = loc("setup.install.failed", "Access is denied."), DANGER
    else:
        status, color = loc("setup.install.copying"), INK
    node, h = para(status, "title", CX, y + 12, CW, color, name="Status")
    kids.append(node)
    by = y + 12 + h + 18
    kids.append(rect("Install/Track", CX, by, CW, 8, DANGER_SOFT if failed else TRACK, 4))
    if failed:
        buttons = footer([(loc("setup.btn.cancel"), "ghost", 116, True), (loc("setup.btn.back"), "secondary", 116, True)])
        name = "Window/setup-install-failed"
    else:
        # Indeterminate: a 30 % segment, drawn at its mid-sweep position.
        kids.append(rect("Install/Sweep", CX + CW * 0.35, by, CW * 0.3, 8, ACCENT, 4))
        node, _ = para(loc("setup.install.inProgress"), "body", CX, by + 8 + 14, CW, INK2, name="Notice")
        kids.append(node)
        buttons = footer([])
        name = "Window/setup-install-running"
    return setup(name, STEP["install"], kids, buttons)


def p_finish():
    badge = frame("Finish/Badge", CX, 24, 56, 56, clip=False, children=[
        ellipse("Ring", 0, 0, 56, 56, OK_SOFT), ellipse("Core", 6, 6, 44, 44, OK), tick("Check", 12, 12, 32, ON_ACCENT)])
    kids, y = header(loc("setup.finish.headline"), loc("setup.finish.description"), y=24 + 56 + 18)
    ry = y + 16
    kids += [checkbox("Finish/Launch", CX, ry, True),
             tx(loc("setup.finish.launch"), CX + 30, ry + 1, "body", INK, w=CW - 30, name="Label")]
    return setup("Window/setup-finish", STEP["finish"], [badge] + kids,
                 footer([(loc("setup.btn.finish"), "primary", 132, True)]))


def p_cancel():
    kids, y = header(loc("setup.cancel.headline"), loc("setup.cancel.description"))
    y += 18
    tn, th = para(loc("setup.cancel.warningTitle"), "label", 16, 14, CW - 32, INK, name="Title")
    bn, bh = para(loc("setup.cancel.warningBody"), "body", 16, 14 + th + 6, CW - 32, INK2, name="Body")
    h = 14 + th + 6 + bh + 14
    kids.append(card("Cancel/Warning", CX, y, CW, h, fill=S1, radius=R_MD, stroke=HAIR, children=[tn, bn]))
    buttons = footer([(loc("setup.btn.keepSetup"), "secondary", 132, True),
                      (loc("setup.btn.cancelSetup"), "danger", 132, True)])
    return setup("Window/setup-cancel", STEP["startup"], kids, buttons)


# ---------------------------------------------------------------- What's New (520 x 400)

# Sample release notes: grouped by type; the app receives them as plain text from the release feed.
NEWS = [
    ("Added", ["Timer shows the time left in the notch.", "Clipboard tray keeps the files you copied last."]),
    ("Fixed", ["Battery Hub lists 2.4 GHz receivers again.", "Calendar events no longer repeat after a restart."]),
    ("Changed", ["Settings sections fold, so long pages stay short.", "AI usage refreshes when the notch opens."]),
]
VERSION, RELEASED = "v2.4.0", "2026-10-31"
NOTES_X, NOTES_Y, NOTES_W, NOTES_H = 24, 156, 472, 196


def notes_content(w):
    """The grouped notes as one column: a type chip per group, then bulleted items. Returns (nodes, height)."""
    kids, y = [], 0
    for group, items in NEWS:
        kids.append(chip(group, 0, y, tw(group, 11, False) + 24, h=20, name=f"Type/{group}"))
        y += 28
        for item in items:
            kids.append(ellipse("Bullet", 2, y + 6.5, 4, 4, INK3))
            node, h = para(item, "body", 14, y, w - 14, INK, name="Item")
            kids.append(node)
            y += h + 8
        y += 8
    return kids, y - 8


def p_whats_new():
    kids = [tx(loc("changelog.title"), 24, 16, "heading", INK, w=472, name="Heading"),
            tx(loc("changelog.subtitle"), 24, 72, "body", INK2, w=472, name="Subtitle")]
    vw = tw(VERSION, 11, True) + 24
    kids.append(chip(VERSION, 24, 104, vw, selected=True, h=24, name="Version"))
    x = 24 + vw + 6
    for badge in (loc("changelog.latest"), loc("changelog.current")):
        bw = tw(badge, 11, False) + 24
        kids.append(chip(badge, x, 104, bw, h=24, name=f"Badge/{badge}"))
        x += bw + 6
    kids.append(tx(RELEASED, 396, 109, "caption", INK3, w=100, align="RIGHT", name="Date"))
    kids.append(divider(24, 144, 472))

    content, ch = notes_content(NOTES_W - 14 - 10)
    viewport = [frame("Notes/Content", 0, 0, NOTES_W, ch, clip=False, children=content)]
    if ch > NOTES_H:
        viewport.append(rect("Notes/Scroll", NOTES_W - 5, 0, 3, NOTES_H * NOTES_H / ch, INK3, 1.5))
    kids.append(frame("Notes/Viewport", NOTES_X, NOTES_Y, NOTES_W, NOTES_H, clip=True, children=viewport))

    # Footer: newer / older chevrons, position counter, Close. Index 0 is the latest, so "newer" is off.
    fy = 364
    kids.append(frame("Nav/Newer", 24, fy, 28, 28, fill=S2, radius=R_PILL, clip=False, opacity=0.4,
                      children=[chevron("Chevron", 8, 8, 12, INK, left=True)]))
    kids.append(frame("Nav/Older", 60, fy, 28, 28, fill=S2, radius=R_PILL, clip=False,
                      children=[chevron("Chevron", 8, 8, 12, INK, left=False)]))
    kids.append(tx("1 / 3", 100, fy + 6, "caption", INK2, w=120, name="Counter"))
    kids.append(button(loc("spotlight.close"), 396, fy, 100, 28, kind="secondary", name="Button/Close"))
    return window("Window/whats-new", W_NEWS, H_NEWS, kids)


PARTS = {
    "Window/setup-language": p_language,
    "Window/setup-welcome": p_welcome,
    "Window/setup-terms-unread": lambda: p_terms(False),
    "Window/setup-terms-agreed": lambda: p_terms(True),
    "Window/setup-about": p_about,
    "Window/setup-location-valid": lambda: p_location(False),
    "Window/setup-location-error": lambda: p_location(True),
    "Window/setup-startup": p_startup,
    "Window/setup-install-running": lambda: p_install(False),
    "Window/setup-install-failed": lambda: p_install(True),
    "Window/setup-finish": p_finish,
    "Window/setup-cancel": p_cancel,
    "Window/whats-new": p_whats_new,
}

if __name__ == "__main__":
    for name, fn in PARTS.items():
        check(fn(), out=f"{name.split('/', 1)[1]}.png")
