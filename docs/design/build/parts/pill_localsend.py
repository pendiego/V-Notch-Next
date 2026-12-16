"""LocalSend send pills (Pill/send-*): the folded pill while a tray item goes to a phone (docs/plans/envio-localsend.md).
Same frame, width, inset and baseline as Pill/download, so the notch does not resize between states. The leading chip
carries the state glyph (phone = waiting, arrow = sending, check = sent, cross = failed) and the words repeat it, so no
state rests on colour alone. The alias elides with an ellipsis when it would run into the trailing content."""
import os, re, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fcbuild import *
from pills import EAR_W, INSET, GAP, GAP_IN, MID, WIDTH, pill, fit, label, rl, tw, dot
from theme import ACCENT, OK, DANGER, INK, INK2, S2, TYPE, progress


_ICON = os.path.join(os.path.dirname(os.path.abspath(__file__)), *[".."] * 4, "rust", "crates", "vnotch-app", "src", "icon_data.rs")
PHONE_D = re.search(r'pub const DEV_PHONE: &str = "([^"]*)";', open(_ICON, encoding="utf8").read()).group(1)
SEND_D = "M12 15V3 M6 9l6-6 6 6 M19 21H5"          # arrow up onto a tray (24 grid, stroked, mirrors Pill/download's ARROW_D)
CHECK_D = "M5,12.5 L10,17.5 L19,7.5"
CROSS_D = "M7,7 L17,17 M17,7 L7,17"

W = WIDTH["download"]                              # same width as Pill/download: the notch does not resize between states
BL = EAR_W
CHIP = 24.0
CHIP_X = BL + INSET                                # leading chip, same x as Pill/download
NAME_X = CHIP_X + CHIP + GAP                       # text column, same x as Pill/download
RIGHT = BL + W - INSET                             # trailing content edge
BODY, CAP = TYPE["body"][0], TYPE["caption"][0]
CY1 = MID - 0.5                                    # one-line state: label drop 0.5 puts its visual centre on MID
CY2, CY_BAR = MID - 3.5, MID + 4.5                 # two-line progress state: Pill/download's rhythm
WAIT_WORD, DOTS_W = "Waiting", 16.0                # three 4 DIP dots, 6 DIP apart


def _elide(t, size, max_w):
    """t, or t cut back so that it and a trailing ellipsis fit max_w."""
    if tw(t, size) <= max_w: return t
    while len(t) > 1 and tw(t.rstrip() + "…", size) > max_w: t = t[:-1]
    return t.rstrip() + "…"


def _line(prefix, alias, max_w, cy, name):
    """prefix + alias in body text; only the alias gives way, with an ellipsis, when the line would exceed max_w."""
    t = prefix + _elide(alias, BODY, max_w - tw(prefix, BODY))
    return label(t, NAME_X, cy, size=BODY, color=INK, bold=False, name=name)


def _chip(mark):
    """24 DIP round S2 chip, the state glyph centred in it (child coordinates are chip-relative)."""
    return frame("Chip/State", CHIP_X, MID - CHIP / 2, CHIP, CHIP, radius=CHIP / 2, fill=S2, children=[mark])


def _stroked(name, d, color, sw):
    n = fit(name, d, 12, 12, centre=True, stroke=color, sw=sw)
    n["props"]["strokeCap"] = "round"
    return n


def _phone():
    return fit("Phone", PHONE_D, 12, 12, centre=True, fill=INK)


def send_waiting(alias="Pixel 8"):
    word_x = RIGHT - tw(WAIT_WORD, CAP)            # left edge of the right-aligned word
    dots_x = word_x - GAP_IN - DOTS_W
    kids = [_chip(_phone()),
            _line("", alias, dots_x - GAP - NAME_X, CY1, "Device"),
            *[dot(f"Dot {i + 1}", dots_x + 2 + 6 * i, MID, 2, ACCENT) for i in range(3)],
            rl(WAIT_WORD, RIGHT, "caption", INK2, align="right", cy=CY1, name="Status")]
    return pill("Pill/send-waiting", W, kids)


def send_progress(alias="Pixel 8", pct=62):
    pct_text = f"{pct}%"
    kids = [_chip(_stroked("Send", SEND_D, ACCENT, 1.3)),
            _line("", alias, RIGHT - tw(pct_text, CAP) - GAP - NAME_X, CY2, "Device"),
            rl(pct_text, RIGHT, "caption", INK2, align="right", cy=CY2, name="Percent"),
            progress(NAME_X, CY_BAR, RIGHT - NAME_X, pct / 100, color=ACCENT, h=3, name="Progress")]
    return pill("Pill/send-progress", W, kids)


def send_done(alias="Pixel 8"):
    return pill("Pill/send-done", W, [_chip(_stroked("Done", CHECK_D, OK, 1.6)),
                                      _line("Sent to ", alias, RIGHT - NAME_X, CY1, "Message")])


def send_failed(alias="Pixel 8"):
    return pill("Pill/send-failed", W, [_chip(_stroked("Failed", CROSS_D, DANGER, 1.6)),
                                        _line("Couldn't send to ", alias, RIGHT - NAME_X, CY1, "Message")])


PARTS = {"Pill/send-waiting": send_waiting, "Pill/send-progress": send_progress,
         "Pill/send-done": send_done, "Pill/send-failed": send_failed}

if __name__ == "__main__":
    for nm, fn in PARTS.items():
        check(fn(), out=f"out_{nm.split('/')[1]}.png")
    check(send_failed(alias="Diego's Galaxy S24 Ultra Work Phone"), out="out_send-failed-long.png")
