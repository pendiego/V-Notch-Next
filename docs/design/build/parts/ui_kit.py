"""UI kit specimens: the shared controls of the Midnight language (buttons, chips, slider, switch, progress, segmented, surfaces),
each on a black notch panel so the board documents what every page is built from."""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from fcbuild import *
from theme import *
from theme import _mid


def _panel(name, w, h, children):
    return frame(name, 0, 0, w, h, fill=NOTCH, radius=R_LG, stroke=HAIR, clip=False, children=children)


def buttons():
    return _panel("UI/Buttons", 300, 116, [
        button("Start", PAD, 20, 120, 32, "primary"), button("Pause", 160, 20, 120, 32, "secondary"),
        button("Shut down", PAD, 64, 120, 32, "danger"), button("Cancel", 160, 64, 120, 32, "ghost")])


def chips():
    return _panel("UI/Chips", 340, 56, [
        chip("All 6", PAD, 16, 52, True), chip("Pinned", 80, 16, 64), chip("Links", 152, 16, 52), chip("Images", 212, 16, 64)])


def sliders():
    return _panel("UI/Sliders", 260, 96, [
        tx("Volume", PAD, 14, "label", INK2), tx("64%", 200, 14, "label", INK, w=40, align="RIGHT"), slider(PAD, 52, 220, 0.64),
        slider(PAD, 76, 220, 0.18, name="Slider/low")])


def switches():
    return _panel("UI/Switch", 220, 96, [
        toggle(PAD, 16, True, "Toggle/on"), tx("Sync with timer", 64, 19, "body", INK),
        toggle(PAD, 56, False, "Toggle/off"), tx("Always on top", 64, 59, "body", INK2)])


def progresses():
    return _panel("UI/Progress", 260, 112, [
        tx("5 hours", PAD, 14, "caption", INK2), tx("58% left", 160, 14, "label", INK, w=80, align="RIGHT"), progress(PAD, 34, 220, 0.58, OK),
        tx("7 days", PAD, 50, "caption", INK2), tx("22% left", 160, 50, "label", INK, w=80, align="RIGHT"), progress(PAD, 70, 220, 0.22, WARN),
        progress(PAD, 90, 220, 0.08, DANGER, name="Progress/danger")])


def segments():
    return _panel("UI/Segmented", 260, 56, [segmented(["Day", "Week", "Month"], PAD, 14, 220, 1)])


def surfaces():
    ws = [(S1, "S1 card"), (S2, "S2 field"), (S3, "S3 selected")]
    kids = [card(f"Surface/{t}", PAD + i * 92, 20, 84, 56, f, R_MD, HAIR, [tx(t, 0, 20, "caption", INK2, w=84, align="CENTER", name="Label")])
            for i, (f, t) in enumerate(ws)]
    return _panel("UI/Surfaces", 300, 96, kids)


def states():
    """Interaction states: default, hover (one surface step up), pressed (one down + 2% inset), focus (accent ring), disabled (40%)."""
    cols = [("Default", S2, None, 1), ("Hover", S3, None, 1), ("Pressed", "#14151b", None, 1), ("Focus", S2, ACCENT, 1), ("Disabled", S2, None, 0.4)]
    kids = []
    for i, (n, f, st, op) in enumerate(cols):
        x = PAD + i * 108
        b = frame(f"State/{n}", x, 20, 96, 32, fill=f, radius=R_MD, stroke=st, clip=False, opacity=op, children=[_mid("Button", 96, 32, 12, INK, 700)])
        kids += [b, tx(n, x, 60, "caption", INK3, w=96, align="CENTER", name="Caption")]
    return _panel("UI/States", PAD * 2 + 5 * 108 - 12, 92, kids)


def fields():
    return _panel("UI/Fields", 520, 112, [
        card("Field/Default", PAD, 16, 232, 36, S2, R_SM, None, [tx("Search history", 12, 9, "body", INK3, name="Placeholder")]),
        card("Field/Focus", 268, 16, 232, 36, S2, R_SM, ACCENT, [tx("Meeting notes", 12, 9, "body", INK, name="Value")]),
        card("Field/Error", PAD, 64, 232, 36, S2, R_SM, DANGER, [tx("12:99", 12, 9, "body", INK, name="Value"), tx("Invalid time", 150, 11, "caption", DANGER, w=70, align="RIGHT", name="Hint")]),
        card("Field/Disabled", 268, 64, 232, 36, S2, R_SM, None, [tx("Managed by policy", 12, 9, "body", INK3, name="Value")])])


PARTS = {"UI/States": states, "UI/Fields": fields, "UI/Buttons": buttons, "UI/Chips": chips, "UI/Sliders": sliders, "UI/Switch": switches, "UI/Progress": progresses,
         "UI/Segmented": segments, "UI/Surfaces": surfaces}

if __name__ == "__main__":
    for k, f in PARTS.items():
        check(f(), out=f"out_{k.split('/')[1]}.png")
