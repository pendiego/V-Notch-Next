#!/usr/bin/env python3
"""Unit and end-to-end tests for .github/scripts/generate_changelog.py."""

from __future__ import annotations

import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import generate_changelog as gc  # noqa: E402


class SemVerAndTagTests(unittest.TestCase):
    def test_semver_ordering_numeric_and_prerelease(self) -> None:
        v02 = gc.SemVer.parse("v0.2.0")
        v010 = gc.SemVer.parse("v0.10.0")
        beta1 = gc.SemVer.parse("0.2.0-beta.1")
        beta2 = gc.SemVer.parse("0.2.0-beta.2")
        rc1 = gc.SemVer.parse("0.2.0-rc.1")
        assert v02 and v010 and beta1 and beta2 and rc1

        self.assertLess(v02, v010)
        self.assertLess(beta1, beta2)
        self.assertLess(beta2, rc1)
        self.assertLess(rc1, v02)

    def test_parse_github_repo_urls(self) -> None:
        self.assertEqual(
            gc.parse_github_repo("https://github.com/pendiego/V-Notch-Next.git"),
            "pendiego/V-Notch-Next",
        )
        self.assertEqual(
            gc.parse_github_repo("https://github.com/pendiego/V-Notch-Next"),
            "pendiego/V-Notch-Next",
        )
        self.assertEqual(
            gc.parse_github_repo("git@github.com:pendiego/V-Notch-Next.git"),
            "pendiego/V-Notch-Next",
        )
        self.assertIsNone(gc.parse_github_repo("https://example.com/foo/bar"))


class FormattingAndCategorizationTests(unittest.TestCase):
    def test_scope_prettifier(self) -> None:
        self.assertEqual(gc.prettify_scope("localsend"), "LocalSend")
        self.assertEqual(gc.prettify_scope("ai-usage"), "AI Usage")
        self.assertEqual(gc.prettify_scope("slint"), "UI")
        self.assertEqual(gc.prettify_scope("usb-hid"), "USB HID")
        self.assertEqual(gc.prettify_scope("custom_widget"), "Custom Widget")
        self.assertIsNone(gc.prettify_scope(None))

    def test_categorization_pr_links_and_maintenance_suppression(self) -> None:
        records = [
            gc.CommitRecord("1111111aaaa", "1111111", "Merge pull request #9 from pendiego/x", ""),
            gc.CommitRecord("2222222bbbb", "2222222", "chore(release): v0.2.4", ""),
            gc.CommitRecord("3333333cccc", "3333333", "feat(localsend): drag and drop files (#8)", ""),
            gc.CommitRecord("4444444dddd", "4444444", "fix(render): blend translucent paths once", ""),
            gc.CommitRecord("5555555eeee", "5555555", "perf(slint): use software renderer", ""),
            gc.CommitRecord("6666666ffff", "6666666", "docs: update README", ""),
            gc.CommitRecord("77777770000", "7777777", "refactor(notch): simplify pill", ""),
            gc.CommitRecord("88888881111", "8888888", "Unconventional polish commit", ""),
        ]
        md = gc.build_sections_markdown(records, "pendiego/V-Notch-Next")
        self.assertIn("### Added", md)
        self.assertIn(
            "- **LocalSend:** Drag and drop files ([#8](https://github.com/pendiego/V-Notch-Next/pull/8))",
            md,
        )
        self.assertIn("### Fixed", md)
        self.assertIn(
            "- **Rendering:** Blend translucent paths once ([`4444444`](https://github.com/pendiego/V-Notch-Next/commit/4444444dddd))",
            md,
        )
        self.assertIn("### Performance", md)
        self.assertIn("### Changed", md)
        self.assertIn("- Unconventional polish commit", md)
        self.assertNotIn("### Maintenance", md)
        self.assertNotIn("Merge pull request", md)
        self.assertNotIn("chore(release)", md)

    def test_breaking_change_banner_and_footer(self) -> None:
        records = [
            gc.CommitRecord(
                "aaaa111",
                "aaaa111",
                "feat(settings)!: switch settings schema to v2",
                "",
            ),
            gc.CommitRecord(
                "bbbb222",
                "bbbb222",
                "feat(updater): require signed manifests",
                "Some details.\n\nBREAKING CHANGE: unsigned manifests are rejected",
            ),
        ]
        md = gc.build_sections_markdown(records, "pendiego/V-Notch-Next")
        self.assertTrue(md.startswith("### Breaking Changes"))
        self.assertIn("- **Settings:** Switch settings schema to v2", md)
        self.assertIn("- **Updater:** Unsigned manifests are rejected", md)

    def test_maintenance_fallback_when_no_primary_commits(self) -> None:
        records = [
            gc.CommitRecord("1111111", "1111111", "docs: clarify build instructions", ""),
            gc.CommitRecord("2222222", "2222222", "chore: tidy Cargo.toml", ""),
        ]
        md = gc.build_sections_markdown(records, "pendiego/V-Notch-Next")
        self.assertIn("### Maintenance", md)
        self.assertIn("- Clarify build instructions", md)

    def test_empty_commits_fallback(self) -> None:
        records = [gc.CommitRecord("1111111", "1111111", "chore(release): v0.2.4", "")]
        md = gc.build_sections_markdown(records, "pendiego/V-Notch-Next")
        self.assertEqual(md, "Maintenance release.")

    def test_curated_notes_modes(self) -> None:
        auto = "### Added\n\n- **App:** New thing"
        with tempfile.TemporaryDirectory() as tmp:
            notes_dir = Path(tmp)

            # 1. Intro prepend
            (notes_dir / "v1.0.0.md").write_text("Big milestone!", encoding="utf-8")
            self.assertEqual(
                gc.apply_curated_notes(auto, "1.0.0", notes_dir),
                "Big milestone!\n\n### Added\n\n- **App:** New thing",
            )

            # 2. <!-- AUTO --> interpolation
            (notes_dir / "v1.1.0.md").write_text(
                "Intro paragraph.\n\n<!-- AUTO -->\n\nClosing note.",
                encoding="utf-8",
            )
            self.assertEqual(
                gc.apply_curated_notes(auto, "1.1.0", notes_dir),
                "Intro paragraph.\n\n### Added\n\n- **App:** New thing\n\nClosing note.",
            )

            # 3. <!-- REPLACE --> full override
            (notes_dir / "v1.2.0.md").write_text(
                "\n<!-- REPLACE -->\n### Highlights\n\n- Handcrafted note",
                encoding="utf-8",
            )
            self.assertEqual(
                gc.apply_curated_notes(auto, "1.2.0", notes_dir),
                "### Highlights\n\n- Handcrafted note",
            )


class EndToEndGitRepoTests(unittest.TestCase):
    def _git(self, repo: Path, *args: str) -> str:
        proc = subprocess.run(
            ["git", *args],
            cwd=str(repo),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            check=True,
        )
        return proc.stdout.strip()

    def _commit(self, repo: Path, msg: str, filename: str = "file.txt") -> None:
        path = repo / filename
        prev = path.read_text(encoding="utf-8") if path.exists() else ""
        path.write_text(prev + msg + "\n", encoding="utf-8")
        self._git(repo, "add", filename)
        self._git(repo, "commit", "-m", msg)

    def test_e2e_semver_tag_selection_idempotency_and_modes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            self._git(repo, "init")
            self._git(repo, "config", "user.name", "Test")
            self._git(repo, "config", "user.email", "test@example.com")
            self._git(repo, "remote", "add", "origin", "https://github.com/pendiego/V-Notch-Next.git")

            self._commit(repo, "feat(app): initial shell")
            self._git(repo, "tag", "v0.1.0")

            self._commit(repo, "feat(localsend): beta discovery")
            self._git(repo, "tag", "v0.2.0-beta.1")

            self._commit(repo, "fix(localsend): stabilize pairing")
            self._git(repo, "tag", "v0.2.0")

            self._commit(repo, "feat(agents): add Agents tab (#6)")
            self._commit(repo, "chore(release): v0.2.1")
            self._git(repo, "tag", "v0.2.1")

            self._commit(repo, "perf(render): speed up pill redraw")

            # Stable release 0.2.0 should compare from v0.1.0 (skipping v0.2.0-beta.1)
            self.assertEqual(gc.select_previous_tag("0.2.0", "v0.2.0", cwd=repo), "v0.1.0")
            # Prerelease 0.2.0-beta.2 should see v0.2.0-beta.1
            self.assertEqual(
                gc.select_previous_tag("0.2.0-beta.2", "HEAD", cwd=repo),
                "v0.2.0-beta.1",
            )
            # Idempotent when --version matches existing tag v0.2.1
            notes_existing = gc.generate_release_notes(
                version="0.2.1",
                from_ref=None,
                to_ref="v0.2.1",
                repo="pendiego/V-Notch-Next",
                notes_dir=repo / ".github" / "release-notes",
                cwd=repo,
            )
            self.assertIn("v0.2.0...v0.2.1", notes_existing)
            self.assertIn("- **Agents:** Add Agents tab ([#6]", notes_existing)
            self.assertNotIn("chore(release)", notes_existing)
            self.assertIn("### Downloads", notes_existing)
            self.assertIn("Made with Slint", notes_existing)
            self.assertIn('width="140"', notes_existing)

            # New release 0.2.2 at HEAD
            notes_next = gc.generate_release_notes(
                version="0.2.2",
                from_ref=None,
                to_ref="HEAD",
                repo="pendiego/V-Notch-Next",
                notes_dir=repo / ".github" / "release-notes",
                cwd=repo,
            )
            self.assertIn("v0.2.1...v0.2.2", notes_next)
            self.assertIn("### Performance", notes_next)
            self.assertIn("- **Rendering:** Speed up pill redraw", notes_next)

            # Full changelog mode
            full = gc.generate_full_changelog(
                to_ref="HEAD",
                repo="pendiego/V-Notch-Next",
                notes_dir=repo / ".github" / "release-notes",
                cwd=repo,
            )
            self.assertIn("## Unreleased", full)
            self.assertIn("## [v0.2.1](https://github.com/pendiego/V-Notch-Next/releases/tag/v0.2.1)", full)
            self.assertIn("## [v0.2.0](https://github.com/pendiego/V-Notch-Next/releases/tag/v0.2.0)", full)
            self.assertNotIn("### Downloads", full)

            # Atomic file write
            out_file = repo / "dist" / "release-notes.md"
            gc.write_atomic(out_file, notes_next)
            self.assertEqual(out_file.read_text(encoding="utf-8"), notes_next)
            leftover_temps = [p for p in out_file.parent.iterdir() if p.name.startswith(".changelog-")]
            self.assertEqual(leftover_temps, [])


if __name__ == "__main__":
    unittest.main()
