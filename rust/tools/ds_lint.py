#!/usr/bin/env python3
"""Design-system lint for the Slint UI: flags literals that must be Midnight tokens.

Run from anywhere: `python rust/tools/ds_lint.py [--summary]`. Exit 1 when a violation is found.
Rules and tokens: docs/design/DESIGN_SYSTEM.md. Escape hatch (use sparingly, say why):
  `// ds-allow: reason` on the line or the line above, or `// ds-allow-begin: reason` ... `// ds-allow-end`.
"""
import re
import sys
from pathlib import Path

UI = Path(__file__).resolve().parents[1] / "crates"
NUM = r"-?\d+(?:\.\d+)?"
PX = re.compile(rf"(?<![\w.]){NUM}px\b")
PROPS = {
    "font-size": "type size: use a Midnight type token (caption, small, label, ui, body, body-lg, title-sm, title, title-lg, heading, display)",
    "font-weight": "weight: use Midnight.regular / medium / semibold / bold",
    "border-radius": "radius: use a Midnight.r-* token, or `self.height / 2` for a pill",
    "border-width": "border: use Midnight.bw (1px) or Midnight.bw-strong (1.5px)",
    "padding": "spacing: use a Midnight.sp-* token",
    "padding-left": "spacing: use a Midnight.sp-* token",
    "padding-right": "spacing: use a Midnight.sp-* token",
    "padding-top": "spacing: use a Midnight.sp-* token",
    "padding-bottom": "spacing: use a Midnight.sp-* token",
    "spacing": "spacing: use a Midnight.sp-* token",
    "duration": "motion: use a Midnight.dur-* token",
}
DECL = re.compile(r"(?<![-\w])(" + "|".join(sorted(PROPS, key=len, reverse=True)) + r")\s*:\s*([^;{}]*);")
HEX = re.compile(r"#[0-9a-fA-F]{3,8}\b")
WEIGHT = re.compile(r"(?<![\w.-])\d{3}(?![\w.])")


def is_literal_ok(prop, value):
    if prop == "font-weight":
        return not WEIGHT.search(value)
    if prop == "border-radius" and re.search(r"/\s*2\b", value):
        return True  # pill/circle idiom: half of the element's own size
    hits = [m.group(0) for m in PX.finditer(value) if float(m.group(0)[:-2]) != 0]
    if prop == "duration":
        return not re.search(r"\d+ms", value)
    return not hits


def lint(path):
    out = []
    lines = path.read_text(encoding="utf-8").splitlines()
    block = False
    for n, line in enumerate(lines, 1):
        if "ds-allow-begin" in line:
            block = True
        if "ds-allow-end" in line:
            block = False
            continue
        if block or "ds-allow" in line or (n > 1 and "ds-allow:" in lines[n - 2]):
            continue
        code = line.split("//", 1)[0]
        for m in HEX.finditer(code):
            out.append((n, f"colour {m.group(0)}: use a Midnight colour token"))
        for m in DECL.finditer(code):
            if not is_literal_ok(m.group(1), m.group(2)):
                out.append((n, f"{m.group(1)}: {m.group(2).strip()} -> {PROPS[m.group(1)]}"))
    return out


def main():
    total = 0
    summary = "--summary" in sys.argv
    for f in sorted(UI.rglob("*.slint")):
        if f.name == "midnight.slint":
            continue
        found = lint(f)
        total += len(found)
        if found and summary:
            print(f"{len(found):4d} {f.relative_to(UI)}")
        elif found:
            for n, msg in found:
                print(f"{f.relative_to(UI)}:{n}: {msg}")
    print(f"{total} violation(s)")
    return 1 if total else 0


if __name__ == "__main__":
    sys.exit(main())
