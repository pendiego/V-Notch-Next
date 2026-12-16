//! Structured release-notes parser for the in-app What's New window.
//!
//! Converts Markdown release bodies (from GitHub Releases JSON or `html_to_markdown`) into
//! typed heading, bullet, and paragraph blocks with semantic tones, while stripping GitHub-only
//! boilerplate (`Downloads`, `Full Changelog`, and badge images) and trailing PR/commit links.

/// Visual role of a parsed release-note block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteBlockKind {
    /// Section heading rendered as a colored pill chip.
    Heading,
    /// Bulleted or numbered list item.
    Bullet,
    /// Plain paragraph, table row, or fenced code line.
    Paragraph,
}

/// Semantic accent tone for heading chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteTone {
    /// Default neutral pill (`s2` / `ink2`).
    Neutral,
    /// New features / additions (`accent-soft` / `accent-ink`).
    Accent,
    /// Bug fixes / security (`ok-soft` / `ok`).
    Ok,
    /// Changes / performance improvements (`warn-soft` / `warn`).
    Warn,
    /// Breaking changes / removals (`danger-soft` / `danger`).
    Danger,
}

/// One block in a parsed release-notes document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteBlock {
    /// Block role (`Heading`, `Bullet`, or `Paragraph`).
    pub kind: NoteBlockKind,
    /// Semantic tone (`Neutral` for non-headings).
    pub tone: NoteTone,
    /// Clean plain text with inline Markdown and HTML tags removed.
    pub text: String,
}

/// Parses Markdown release notes into structured [`NoteBlock`] items for display.
///
/// Strips GitHub-only boilerplate (the `Downloads` section, `Full Changelog` footer lines, and
/// standalone badge images). If filtering drops every line (such as a minimal initial release that
/// only carries a `Full Changelog` link), falls back to keeping the `Full Changelog` line.
#[must_use]
pub fn parse_release_notes(markdown: &str) -> Vec<NoteBlock> {
    let blocks = parse_with_options(markdown, true);
    if blocks.is_empty() && !markdown.trim().is_empty() {
        return parse_with_options(markdown, false);
    }
    blocks
}

struct ParserState {
    skip_full_changelog: bool,
    fenced: bool,
    skipped_heading_level: Option<usize>,
    blocks: Vec<NoteBlock>,
}

impl ParserState {
    fn new(skip_full_changelog: bool) -> Self {
        Self {
            skip_full_changelog,
            fenced: false,
            skipped_heading_level: None,
            blocks: Vec::new(),
        }
    }

    fn push_line(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            self.fenced = !self.fenced;
            return;
        }
        if self.fenced {
            self.push_fenced(raw);
        } else if let Some((level, raw_title)) = parse_heading(trimmed) {
            self.push_heading(level, raw_title);
        } else if self.skipped_heading_level.is_none() && !trimmed.is_empty() && !is_rule(trimmed)
        {
            self.push_body(trimmed);
        }
    }

    fn push_fenced(&mut self, raw: &str) {
        if self.skipped_heading_level.is_some() {
            return;
        }
        let code_line = raw.trim_end();
        if !code_line.is_empty() {
            self.blocks.push(NoteBlock {
                kind: NoteBlockKind::Paragraph,
                tone: NoteTone::Neutral,
                text: code_line.to_owned(),
            });
        }
    }

    fn push_heading(&mut self, level: usize, raw_title: &str) {
        let title = inline(raw_title).trim().to_owned();
        if let Some(skip_lvl) = self.skipped_heading_level {
            if level > skip_lvl {
                return;
            }
            self.skipped_heading_level = None;
        }
        if is_skipped_section(&title) {
            self.skipped_heading_level = Some(level);
            return;
        }
        if !title.is_empty() {
            self.blocks.push(NoteBlock {
                kind: NoteBlockKind::Heading,
                tone: heading_tone(&title),
                text: title,
            });
        }
    }

    fn push_body(&mut self, trimmed: &str) {
        if let Some(item) = strip_list_marker(trimmed) {
            let text = inline(strip_trailing_git_ref(item)).trim().to_owned();
            if !text.is_empty() {
                self.blocks.push(NoteBlock {
                    kind: NoteBlockKind::Bullet,
                    tone: NoteTone::Neutral,
                    text,
                });
            }
            return;
        }
        let unquoted = strip_blockquotes(trimmed);
        let text = if unquoted.starts_with('|') {
            table_row(unquoted)
        } else {
            inline(unquoted).trim().to_owned()
        };
        if text.is_empty() || (self.skip_full_changelog && is_full_changelog_line(&text)) {
            return;
        }
        self.blocks.push(NoteBlock {
            kind: NoteBlockKind::Paragraph,
            tone: NoteTone::Neutral,
            text,
        });
    }
}

fn parse_with_options(markdown: &str, skip_full_changelog: bool) -> Vec<NoteBlock> {
    let mut state = ParserState::new(skip_full_changelog);
    for raw in markdown.lines() {
        state.push_line(raw);
    }
    state.blocks
}

fn parse_heading(line: &str) -> Option<(usize, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = line.get(hashes..)?;
    if !rest.starts_with(' ') {
        return None;
    }
    Some((hashes, rest.trim()))
}

fn is_skipped_section(title: &str) -> bool {
    let lower = title.trim().to_ascii_lowercase();
    lower == "downloads" || lower == "download"
}

fn is_full_changelog_line(plain_text: &str) -> bool {
    plain_text
        .trim_start()
        .to_ascii_lowercase()
        .starts_with("full changelog")
}

fn heading_tone(title: &str) -> NoteTone {
    match title.trim().to_ascii_lowercase().as_str() {
        "added" | "new" | "features" | "highlights" => NoteTone::Accent,
        "fixed" | "bug fixes" | "fixes" | "security" => NoteTone::Ok,
        "changed" | "performance" | "improved" | "improvements" | "deprecated" => NoteTone::Warn,
        "breaking changes" | "removed" => NoteTone::Danger,
        _ => NoteTone::Neutral,
    }
}

/// `---`, `***` or `___` (with optional spaces) on a line of their own.
fn is_rule(line: &str) -> bool {
    let marks: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    let first = marks.chars().next();
    matches!(first, Some('-' | '*' | '_'))
        && marks.len() >= 3
        && marks.chars().all(|c| Some(c) == first)
}

fn strip_blockquotes(mut line: &str) -> &str {
    while let Some(after) = line.strip_prefix('>') {
        line = after.trim_start();
    }
    line
}

fn strip_list_marker(line: &str) -> Option<&str> {
    let item = ["- ", "* ", "+ "]
        .into_iter()
        .find_map(|mark| line.strip_prefix(mark))
        .or_else(|| ordered_marker(line))?;
    Some(
        ["[ ] ", "[x] ", "[X] "]
            .into_iter()
            .find_map(|mark| item.strip_prefix(mark))
            .unwrap_or(item)
            .trim_start(),
    )
}

/// The text after `1. ` or `1) `.
fn ordered_marker(line: &str) -> Option<&str> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let rest = line.get(digits..)?;
    rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
}

/// Strips a trailing ` ([#123](url))`, `` ([`abc1234`](url)) ``, or ` (abc1234)` / ` (#123)`
/// reference suffix from a bullet line so desktop notes stay concise.
fn strip_trailing_git_ref(line: &str) -> &str {
    let trimmed = line.trim_end();
    let Some(before_close) = trimmed.strip_suffix(')') else {
        return trimmed;
    };
    let Some(open_idx) = before_close.rfind(" (") else {
        return trimmed;
    };
    let inside = &before_close[open_idx + 2..];
    if is_git_ref_content(inside) {
        return before_close[..open_idx].trim_end();
    }
    trimmed
}

fn is_git_ref_content(inside: &str) -> bool {
    if let Some(label) = extract_markdown_link_label(inside) {
        return is_pr_or_sha_token(label);
    }
    is_pr_or_sha_token(inside)
}

fn extract_markdown_link_label(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('[')?;
    let close = rest.find("](")?;
    if !rest[close + 2..].ends_with(')') {
        return None;
    }
    Some(&rest[..close])
}

fn is_pr_or_sha_token(raw: &str) -> bool {
    let token = raw.trim().trim_matches('`');
    if let Some(num) = token.strip_prefix('#') {
        return !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit());
    }
    (7..=40).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A table row's cells joined by two spaces; the `---|---` separator row becomes empty.
fn table_row(row: &str) -> String {
    let cells: Vec<&str> = row
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .filter(|cell| !cell.is_empty())
        .collect();
    if cells
        .iter()
        .all(|cell| cell.chars().all(|c| matches!(c, '-' | ':')))
    {
        return String::new();
    }
    cells
        .into_iter()
        .map(inline)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect::<Vec<String>>()
        .join("  ")
}

/// Removes inline Markdown and HTML markup, keeping link text and emphasized words while dropping
/// embedded image/badge markup (`![alt](url)`).
fn inline(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        index = step(&chars, index, &mut out);
    }
    out
}

/// Emits what `chars[index]` contributes to the plain text and returns the next index.
fn step(chars: &[char], index: usize, out: &mut String) -> usize {
    let current = chars[index];
    let next = chars.get(index + 1).copied();
    match current {
        '!' if next == Some('[') => skip_image(chars, index),
        '[' => link(chars, index, out),
        '<' => angle(chars, index, out),
        '\\' if next.is_some_and(|c| c.is_ascii_punctuation()) => {
            out.extend(next);
            index + 2
        }
        '`' | '*' => index + 1,
        '~' if next == Some('~') => index + 2,
        '_' => {
            let inside_word = index > 0
                && chars[index - 1].is_alphanumeric()
                && next.is_some_and(char::is_alphanumeric);
            if inside_word {
                out.push(current);
            }
            index + 1
        }
        _ => {
            out.push(current);
            index + 1
        }
    }
}

/// Drops `![alt](target)` completely so badge images never leak raw alt/URL text.
fn skip_image(chars: &[char], bang: usize) -> usize {
    if let Some((_, after)) = link_span(chars, bang + 1) {
        return after;
    }
    bang + 1
}

/// `[text](target)` becomes its inner text (recursively stripped); a bracket without a target stays.
fn link(chars: &[char], open: usize, out: &mut String) -> usize {
    let Some((close, after)) = link_span(chars, open) else {
        out.push('[');
        return open + 1;
    };
    let label: String = chars[open + 1..close].iter().collect();
    out.push_str(&inline(&label));
    after
}

/// Index of the matching closing `]` and the index just past `)` of a `[text](target)` starting at
/// `open`, tracking nested square brackets so `[![alt](img)](href)` resolves to the outer link.
fn link_span(chars: &[char], open: usize) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut close = None;
    for (offset, &ch) in chars[open..].iter().enumerate() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close = Some(open + offset);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let mut paren_depth = 0usize;
    for (offset, &ch) in chars[close + 1..].iter().enumerate() {
        match ch {
            '(' => paren_depth += 1,
            ')' => {
                paren_depth = paren_depth.saturating_sub(1);
                if paren_depth == 0 {
                    return Some((close, close + 1 + offset + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// `<https://…>` keeps its address; other tags (`<br>`, `</b>`) are dropped; a bare `<` stays.
fn angle(chars: &[char], open: usize, out: &mut String) -> usize {
    let Some(close) = chars[open + 1..]
        .iter()
        .position(|&c| c == '>')
        .map(|p| open + 1 + p)
    else {
        out.push('<');
        return open + 1;
    };
    let inner = &chars[open + 1..close];
    let autolink = inner.starts_with(&['h', 't', 't', 'p']);
    let tag = inner
        .first()
        .is_some_and(|c| c.is_alphabetic() || *c == '/' || *c == '!');
    if !autolink && !tag {
        out.push('<');
        return open + 1;
    }
    if autolink {
        out.extend(inner);
    }
    close + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updater::feed::html_to_markdown;

    fn h(tone: NoteTone, text: &str) -> NoteBlock {
        NoteBlock {
            kind: NoteBlockKind::Heading,
            tone,
            text: text.to_owned(),
        }
    }

    fn b(text: &str) -> NoteBlock {
        NoteBlock {
            kind: NoteBlockKind::Bullet,
            tone: NoteTone::Neutral,
            text: text.to_owned(),
        }
    }

    fn p(text: &str) -> NoteBlock {
        NoteBlock {
            kind: NoteBlockKind::Paragraph,
            tone: NoteTone::Neutral,
            text: text.to_owned(),
        }
    }

    #[test]
    fn parses_generated_release_notes_and_strips_github_boilerplate() {
        let md = "\
### Added

- **LocalSend:** Drag and drop files onto device tiles ([#8](https://github.com/pendiego/V-Notch-Next/pull/8))
- **Agents:** Show coding-agent CLIs ([`5171fad`](https://github.com/pendiego/V-Notch-Next/commit/5171fad))

### Fixed

- **Rendering:** Blend translucent paths once per pixel (5013da0)

### Performance

- **UI:** Render windows with the software renderer ([`2db0596`](https://github.com/pendiego/V-Notch-Next/commit/2db0596))

---

### Downloads

- **Installer (recommended):** `V-Notch-Setup.exe` — per-user install.

**Full Changelog:** [`v0.2.3...v0.2.4`](https://github.com/pendiego/V-Notch-Next/compare/v0.2.3...v0.2.4)

<a href=\"https://slint.dev\">
  <picture>
    <source media=\"(prefers-color-scheme: dark)\" srcset=\"https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg\">
    <img alt=\"Made with Slint\" src=\"https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg\" width=\"140\">
  </picture>
</a>
";
        assert_eq!(
            parse_release_notes(md),
            vec![
                h(NoteTone::Accent, "Added"),
                b("LocalSend: Drag and drop files onto device tiles"),
                b("Agents: Show coding-agent CLIs"),
                h(NoteTone::Ok, "Fixed"),
                b("Rendering: Blend translucent paths once per pixel"),
                h(NoteTone::Warn, "Performance"),
                b("UI: Render windows with the software renderer"),
            ]
        );
    }

    #[test]
    fn round_trips_through_html_to_markdown_atom_feed() {
        let html = r#"
          <h3>Added</h3>
          <ul><li><strong>LocalSend:</strong> Drag and drop files (<a href="https://github.com/pendiego/V-Notch-Next/pull/8">#8</a>)</li></ul>
          <h3>Breaking Changes</h3>
          <ul><li>New manifest format (Windows 10+) (<a href="https://github.com/pendiego/V-Notch-Next/commit/abcdef1"><code>abcdef1</code></a>)</li></ul>
          <hr />
          <h3>Downloads</h3>
          <ul><li><code>V-Notch-Setup.exe</code></li></ul>
          <p><strong>Full Changelog:</strong> <a href="https://github.com/pendiego/V-Notch-Next/compare/v0.2.3...v0.2.4">v0.2.3...v0.2.4</a></p>
          <p><a href="https://slint.dev"><img src="https://slint.dev/badge.png" alt="Made with Slint" /></a></p>
        "#;
        let md = html_to_markdown(html);
        assert_eq!(
            parse_release_notes(&md),
            vec![
                h(NoteTone::Accent, "Added"),
                b("LocalSend: Drag and drop files"),
                h(NoteTone::Danger, "Breaking Changes"),
                b("New manifest format (Windows 10+)"),
            ]
        );
    }

    #[test]
    fn handles_legacy_releases_and_full_changelog_only_fallback() {
        let v023 = "\
## What's Changed
* v0.2.3: Agents tab, translucent icon fix, motion polish by @pendiego in https://github.com/pendiego/V-Notch-Next/pull/6

**Full Changelog**: https://github.com/pendiego/V-Notch-Next/compare/v0.2.2...v0.2.3

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)
";
        let blocks = parse_release_notes(v023);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0], h(NoteTone::Neutral, "What's Changed"));
        assert_eq!(blocks[1].kind, NoteBlockKind::Bullet);

        let v010 = "**Full Changelog**: https://github.com/pendiego/V-Notch-Next/commits/v0.1.0\n";
        assert_eq!(
            parse_release_notes(v010),
            vec![p(
                "Full Changelog: https://github.com/pendiego/V-Notch-Next/commits/v0.1.0"
            )]
        );
    }

    #[test]
    fn preserves_fenced_code_underscores_and_tables() {
        let md = "\
### Changed

- Keep `foo_bar` identifier and _emphasized_ words.

```
let x = 1;
```

| Col A | Col B |
| --- | --- |
| one | two |
";
        assert_eq!(
            parse_release_notes(md),
            vec![
                h(NoteTone::Warn, "Changed"),
                b("Keep foo_bar identifier and emphasized words."),
                p("let x = 1;"),
                p("Col A  Col B"),
                p("one  two"),
            ]
        );
        assert_eq!(parse_release_notes("   \n\n "), Vec::<NoteBlock>::new());
    }
}
