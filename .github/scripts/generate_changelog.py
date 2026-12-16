#!/usr/bin/env python3
"""Generate structured release notes or a full CHANGELOG.md from git history.

Stdlib-only Python 3. Designed to work identically on Linux and Windows (UTF-8 / LF).
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

DEFAULT_REPO = "pendiego/V-Notch-Next"

SEMVER_RE = re.compile(
    r"^[vV]?(?P<major>0|[1-9]\d*)\.(?P<minor>0|[1-9]\d*)\.(?P<patch>0|[1-9]\d*)"
    r"(?:-(?P<pre>[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?"
    r"(?:\+(?P<build>[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$"
)

CONVENTIONAL_RE = re.compile(
    r"^(?P<type>[a-zA-Z]+)(?:\((?P<scope>[^)]+)\))?(?P<bang>!)?:\s*(?P<desc>.+)$"
)

BREAKING_FOOTER_RE = re.compile(r"(?m)^BREAKING[ -]CHANGE:\s*(.+)$")

SKIP_SUBJECT_RE = re.compile(
    r"^(?:"
    r"Merge (?:pull request|branch|remote-tracking)\b"
    r"|chore\((?:release|version)\)\s*:"
    r"|release(?:\([^)]*\))?\s*:"
    r"|Release\s+v?\d"
    r"|Bump\s+version\b"
    r")",
    re.IGNORECASE,
)

TRAILING_PR_RE = re.compile(r"\s+\(#(?P<num>\d+)\)\s*$")

SCOPE_LABELS: dict[str, str] = {
    "ai": "AI Usage",
    "ai-usage": "AI Usage",
    "agents": "Agents",
    "app": "App",
    "audio": "Audio",
    "battery": "Battery",
    "calendar": "Calendar",
    "camera": "Camera",
    "capture": "Capture",
    "clipboard": "Clipboard",
    "controls": "Controls",
    "dialog": "Dialogs",
    "i18n": "Localization",
    "locales": "Localization",
    "linux": "Linux",
    "localsend": "LocalSend",
    "media": "Media",
    "motion": "Motion",
    "notch": "Notch",
    "notes": "Notes",
    "pill": "Folded Pill",
    "power": "Power",
    "render": "Rendering",
    "settings": "Settings",
    "setup": "Setup",
    "shell": "Shell",
    "slint": "UI",
    "ui": "UI",
    "speech": "Speech",
    "spotlight": "Spotlight",
    "timer": "Timer",
    "translation": "Translation",
    "tray": "Tray",
    "uninstall": "Uninstaller",
    "updater": "Updater",
    "weather": "Weather",
    "wireless": "Wireless",
}

PRESERVED_ACRONYMS = {"UI", "HID", "API", "DPI", "USB", "AI", "CLI", "GPU", "CPU", "HTTP"}

PRIMARY_SECTIONS = ("Breaking Changes", "Added", "Fixed", "Performance", "Changed")
MAINTENANCE_SECTION = "Maintenance"

TYPE_TO_SECTION: dict[str, str] = {
    "feat": "Added",
    "fix": "Fixed",
    "sec": "Fixed",
    "security": "Fixed",
    "perf": "Performance",
    "revert": "Changed",
    "refactor": MAINTENANCE_SECTION,
    "docs": MAINTENANCE_SECTION,
    "chore": MAINTENANCE_SECTION,
    "build": MAINTENANCE_SECTION,
    "ci": MAINTENANCE_SECTION,
    "style": MAINTENANCE_SECTION,
    "test": MAINTENANCE_SECTION,
}

SLINT_BADGE = (
    '<a href="https://slint.dev">\n'
    '  <picture>\n'
    '    <source media="(prefers-color-scheme: dark)" '
    'srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg">\n'
    '    <img alt="Made with Slint" '
    'src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" '
    'width="140">\n'
    '  </picture>\n'
    '</a>'
)


@dataclass(frozen=True)
class SemVer:
    major: int
    minor: int
    patch: int
    prerelease: tuple[tuple[int, int | str], ...]

    @classmethod
    def parse(cls, raw: str) -> SemVer | None:
        m = SEMVER_RE.match(raw.strip())
        if not m:
            return None
        pre_raw = m.group("pre")
        pre: list[tuple[int, int | str]] = []
        if pre_raw:
            for ident in pre_raw.split("."):
                if ident.isdigit():
                    pre.append((0, int(ident)))
                else:
                    pre.append((1, ident))
        return cls(
            major=int(m.group("major")),
            minor=int(m.group("minor")),
            patch=int(m.group("patch")),
            prerelease=tuple(pre),
        )

    @property
    def is_prerelease(self) -> bool:
        return bool(self.prerelease)

    def _cmp_key(self) -> tuple[int, int, int, int, tuple[tuple[int, int | str], ...]]:
        # Stable release (no prerelease) sorts higher than any prerelease of same M.m.p.
        return (
            self.major,
            self.minor,
            self.patch,
            1 if not self.prerelease else 0,
            self.prerelease,
        )

    def __lt__(self, other: object) -> bool:
        if not isinstance(other, SemVer):
            return NotImplemented
        return self._cmp_key() < other._cmp_key()

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, SemVer):
            return NotImplemented
        return self._cmp_key() == other._cmp_key()

    def __le__(self, other: object) -> bool:
        return self == other or self < other

    def __gt__(self, other: object) -> bool:
        if not isinstance(other, SemVer):
            return NotImplemented
        return other < self

    def __ge__(self, other: object) -> bool:
        return self == other or self > other


def normalize_version(raw: str) -> str:
    stripped = raw.strip()
    if stripped.startswith(("v", "V")) and len(stripped) > 1 and stripped[1].isdigit():
        return stripped[1:]
    return stripped


def run_git(args: list[str], cwd: Path | None = None) -> str:
    proc = subprocess.run(
        ["git", *args],
        cwd=str(cwd) if cwd else None,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)} failed ({proc.returncode}): {proc.stderr.strip()}")
    return proc.stdout


def parse_github_repo(remote_url: str) -> str | None:
    url = remote_url.strip()
    if not url:
        return None
    m = re.search(r"github\.com[:/](?P<owner>[^/]+)/(?P<repo>[^/]+?)(?:\.git)?/?$", url)
    if m:
        return f"{m.group('owner')}/{m.group('repo')}"
    return None


def resolve_repo(explicit: str | None, cwd: Path | None = None) -> str:
    if explicit:
        return explicit.strip()
    env_repo = os.environ.get("GITHUB_REPOSITORY", "").strip()
    if env_repo:
        return env_repo
    try:
        origin = run_git(["remote", "get-url", "origin"], cwd=cwd)
        parsed = parse_github_repo(origin)
        if parsed:
            return parsed
    except RuntimeError:
        pass
    return DEFAULT_REPO


def list_reachable_semver_tags(to_ref: str, cwd: Path | None = None) -> list[tuple[str, SemVer]]:
    out = run_git(["tag", "--merged", to_ref, "--list", "v*"], cwd=cwd)
    tags: list[tuple[str, SemVer]] = []
    for line in out.splitlines():
        tag = line.strip()
        if not tag:
            continue
        sv = SemVer.parse(tag)
        if sv is not None:
            tags.append((tag, sv))
    tags.sort(key=lambda item: item[1])
    return tags


def select_previous_tag(
    target_version: str,
    to_ref: str,
    cwd: Path | None = None,
) -> str | None:
    target_sv = SemVer.parse(target_version)
    if target_sv is None:
        raise ValueError(f"Invalid SemVer target version: {target_version!r}")
    tags = [item for item in list_reachable_semver_tags(to_ref, cwd=cwd) if item[1] < target_sv]
    if not tags:
        return None
    if not target_sv.is_prerelease:
        stable_tags = [item for item in tags if not item[1].is_prerelease]
        if stable_tags:
            return stable_tags[-1][0]
    return tags[-1][0]


def prettify_scope(scope: str | None) -> str | None:
    if not scope:
        return None
    raw = scope.strip()
    if not raw:
        return None
    lower = raw.lower()
    if lower in SCOPE_LABELS:
        return SCOPE_LABELS[lower]
    parts = [p for p in re.split(r"[-_]+", raw) if p]
    if not parts:
        return None
    out: list[str] = []
    for part in parts:
        upper = part.upper()
        if upper in PRESERVED_ACRONYMS:
            out.append(upper)
        else:
            out.append(part[:1].upper() + part[1:])
    return " ".join(out)


def capitalize_desc(desc: str) -> str:
    text = desc.strip()
    if not text:
        return text
    first_token = text.split(None, 1)[0]
    if first_token.startswith("--") or "." in first_token:
        return text
    if any(c.isupper() for c in first_token[1:]):
        return text
    if text[0].isascii() and text[0].islower():
        return text[0].upper() + text[1:]
    return text


def format_reference(full_sha: str, short_sha: str, desc: str, repo: str) -> tuple[str, str]:
    m = TRAILING_PR_RE.search(desc)
    if m:
        num = m.group("num")
        cleaned = desc[: m.start()].rstrip()
        ref = f"[#{num}](https://github.com/{repo}/pull/{num})"
        return cleaned, ref
    ref = f"[`{short_sha}`](https://github.com/{repo}/commit/{full_sha})"
    return desc, ref


@dataclass(frozen=True)
class CommitRecord:
    full_sha: str
    short_sha: str
    subject: str
    body: str


def fetch_commits(
    from_ref: str | None,
    to_ref: str,
    cwd: Path | None = None,
) -> list[CommitRecord]:
    rev_range = f"{from_ref}..{to_ref}" if from_ref else to_ref
    out = run_git(
        ["log", rev_range, "--no-merges", "--format=%H%x1f%h%x1f%s%x1f%b%x1e"],
        cwd=cwd,
    )
    records: list[CommitRecord] = []
    for chunk in out.split("\x1e"):
        if not chunk.strip():
            continue
        fields = chunk.split("\x1f")
        if len(fields) < 3:
            continue
        full_sha = fields[0].strip()
        short_sha = fields[1].strip()
        subject = fields[2].strip()
        body = fields[3].strip() if len(fields) > 3 else ""
        if not subject:
            continue
        records.append(
            CommitRecord(
                full_sha=full_sha,
                short_sha=short_sha,
                subject=subject,
                body=body,
            )
        )
    return records


def build_sections_markdown(records: list[CommitRecord], repo: str) -> str:
    buckets: dict[str, list[str]] = {
        "Breaking Changes": [],
        "Added": [],
        "Fixed": [],
        "Performance": [],
        "Changed": [],
        MAINTENANCE_SECTION: [],
    }
    seen: set[tuple[str, str | None, str]] = set()

    for rec in records:
        if SKIP_SUBJECT_RE.match(rec.subject):
            continue

        m = CONVENTIONAL_RE.match(rec.subject)
        breaking_match = BREAKING_FOOTER_RE.search(rec.body)
        is_breaking = bool((m and m.group("bang")) or breaking_match)

        if m:
            ctype = m.group("type").lower()
            scope_label = prettify_scope(m.group("scope"))
            raw_desc = m.group("desc").strip()
            section = TYPE_TO_SECTION.get(ctype, "Changed")
        else:
            scope_label = None
            raw_desc = rec.subject
            section = "Changed"

        if is_breaking:
            section = "Breaking Changes"
            if breaking_match and breaking_match.group(1).strip():
                raw_desc = breaking_match.group(1).strip()

        clean_desc, ref_md = format_reference(rec.full_sha, rec.short_sha, raw_desc, repo)
        pretty_desc = capitalize_desc(clean_desc)
        dedup_key = (section, scope_label, pretty_desc.lower())
        if dedup_key in seen:
            continue
        seen.add(dedup_key)

        if scope_label:
            bullet = f"- **{scope_label}:** {pretty_desc} ({ref_md})"
        else:
            bullet = f"- {pretty_desc} ({ref_md})"
        buckets[section].append(bullet)

    active_sections: list[str] = [s for s in PRIMARY_SECTIONS if buckets[s]]
    if not active_sections and buckets[MAINTENANCE_SECTION]:
        active_sections = [MAINTENANCE_SECTION]

    if not active_sections:
        return "Maintenance release."

    blocks: list[str] = []
    for sec in active_sections:
        blocks.append(f"### {sec}\n\n" + "\n".join(buckets[sec]))
    return "\n\n".join(blocks)


def apply_curated_notes(
    auto_sections: str,
    version: str,
    notes_dir: Path,
) -> str:
    override_path = notes_dir / f"v{version}.md"
    if not override_path.is_file():
        return auto_sections
    raw = override_path.read_text(encoding="utf-8")
    stripped_leading = raw.lstrip()
    if stripped_leading.startswith("<!-- REPLACE -->"):
        body = stripped_leading[len("<!-- REPLACE -->") :].strip()
        return body if body else auto_sections
    if "<!-- AUTO -->" in raw:
        return raw.replace("<!-- AUTO -->", auto_sections).strip()
    intro = raw.strip()
    if not intro:
        return auto_sections
    return f"{intro}\n\n{auto_sections}".strip()


def build_release_footer(version: str, prev_tag: str | None, repo: str) -> str:
    tag = f"v{version}"
    if prev_tag:
        compare_line = (
            f"**Full Changelog:** [`{prev_tag}...{tag}`]"
            f"(https://github.com/{repo}/compare/{prev_tag}...{tag})"
        )
    else:
        compare_line = (
            f"**Full Changelog:** [`{tag}`]"
            f"(https://github.com/{repo}/commits/{tag})"
        )
    return (
        "---\n\n"
        "### Downloads\n\n"
        "- **Installer (recommended):** `V-Notch-Setup.exe` — per-user install, no admin required, automatic signed updates.\n"
        f"- **Portable:** `V-Notch-Next-{tag}-windows-x64.zip` — extract anywhere and run `vnotch.exe` (checksums in `SHA256SUMS.txt`).\n\n"
        f"{compare_line}\n\n"
        f"{SLINT_BADGE}"
    )


def generate_release_notes(
    version: str,
    from_ref: str | None,
    to_ref: str,
    repo: str,
    notes_dir: Path,
    cwd: Path | None = None,
) -> str:
    norm_ver = normalize_version(version)
    prev_tag = from_ref if from_ref else select_previous_tag(norm_ver, to_ref, cwd=cwd)
    records = fetch_commits(prev_tag, to_ref, cwd=cwd)
    auto_sections = build_sections_markdown(records, repo)
    body = apply_curated_notes(auto_sections, norm_ver, notes_dir)
    footer = build_release_footer(norm_ver, prev_tag, repo)
    return f"{body}\n\n{footer}\n"


def get_tag_date(tag: str, cwd: Path | None = None) -> str:
    out = run_git(["log", "-1", "--format=%cs", tag], cwd=cwd).strip()
    return out


def generate_full_changelog(
    to_ref: str,
    repo: str,
    notes_dir: Path,
    cwd: Path | None = None,
) -> str:
    tags = list_reachable_semver_tags(to_ref, cwd=cwd)
    if not tags:
        records = fetch_commits(None, to_ref, cwd=cwd)
        sections = build_sections_markdown(records, repo)
        return f"# Changelog\n\n## Unreleased\n\n{sections}\n"

    entries: list[str] = []
    # Check if there are commits after the latest tag up to to_ref
    newest_tag = tags[-1][0]
    unreleased_records = fetch_commits(newest_tag, to_ref, cwd=cwd)
    if any(not SKIP_SUBJECT_RE.match(r.subject) for r in unreleased_records):
        unreleased_body = build_sections_markdown(unreleased_records, repo)
        entries.append(f"## Unreleased\n\n{unreleased_body}")

    for idx in range(len(tags) - 1, -1, -1):
        tag, sv = tags[idx]
        norm_ver = normalize_version(tag)
        prev_tag: str | None = None
        if idx > 0:
            if not sv.is_prerelease:
                for p_idx in range(idx - 1, -1, -1):
                    if not tags[p_idx][1].is_prerelease:
                        prev_tag = tags[p_idx][0]
                        break
            if prev_tag is None:
                prev_tag = tags[idx - 1][0]
        records = fetch_commits(prev_tag, tag, cwd=cwd)
        auto_sections = build_sections_markdown(records, repo)
        body = apply_curated_notes(auto_sections, norm_ver, notes_dir)
        date = get_tag_date(tag, cwd=cwd)
        heading = f"## [{tag}](https://github.com/{repo}/releases/tag/{tag})"
        if date:
            heading += f" - {date}"
        entries.append(f"{heading}\n\n{body}")

    return "# Changelog\n\n" + "\n\n".join(entries) + "\n"


def write_atomic(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=".changelog-", suffix=".tmp", dir=str(path.parent))
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(content)
        os.replace(tmp_path, path)
    except BaseException:
        try:
            tmp_path.unlink(missing_ok=True)
        except OSError:
            pass
        raise


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Generate Keep-a-Changelog release notes from Conventional Commits."
    )
    parser.add_argument(
        "--version",
        help="Target version (e.g. 0.2.4 or v0.2.4). Required for --mode release.",
    )
    parser.add_argument(
        "--from-ref",
        default=None,
        help="Exclusive base git ref. Auto-detected from SemVer tags when omitted.",
    )
    parser.add_argument(
        "--to-ref",
        default="HEAD",
        help="Inclusive target git ref (default: HEAD).",
    )
    parser.add_argument(
        "--repo",
        default=None,
        help="GitHub owner/repo (default: GITHUB_REPOSITORY, origin remote, or pendiego/V-Notch-Next).",
    )
    parser.add_argument(
        "--notes-dir",
        default=".github/release-notes",
        help="Directory for optional per-version curated markdown overrides (default: .github/release-notes).",
    )
    parser.add_argument(
        "--output",
        default=None,
        help="Optional output file path (written atomically as UTF-8 LF).",
    )
    parser.add_argument(
        "--mode",
        choices=("release", "changelog"),
        default="release",
        help="Output mode: single 'release' notes or full 'changelog' across all tags.",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    if args.mode == "release" and not args.version:
        parser.error("--version is required when --mode is 'release'")

    repo = resolve_repo(args.repo)
    notes_dir = Path(args.notes_dir)

    if args.mode == "release":
        output_text = generate_release_notes(
            version=args.version,
            from_ref=args.from_ref,
            to_ref=args.to_ref,
            repo=repo,
            notes_dir=notes_dir,
        )
    else:
        output_text = generate_full_changelog(
            to_ref=args.to_ref,
            repo=repo,
            notes_dir=notes_dir,
        )

    if args.output:
        write_atomic(Path(args.output), output_text)
    else:
        if hasattr(sys.stdout, "reconfigure"):
            sys.stdout.reconfigure(encoding="utf-8", newline="\n")
        sys.stdout.write(output_text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
