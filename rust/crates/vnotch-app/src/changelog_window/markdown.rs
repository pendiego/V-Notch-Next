//! Release notes as plain text: Markdown markers and HTML tags are removed, their words kept.

/// Converts Markdown release notes into plain lines. Runs of blank lines collapse to one, and
/// fenced code keeps its text verbatim.
#[must_use]
pub(super) fn plain_text(markdown: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut fenced = false;
    for raw in markdown.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        let line = if fenced {
            raw.trim_end().to_owned()
        } else {
            plain_line(trimmed)
        };
        if line.is_empty() && lines.last().is_none_or(String::is_empty) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines.join("\n")
}

fn plain_line(line: &str) -> String {
    if is_rule(line) {
        return String::new();
    }
    let block = strip_block(line);
    if block.starts_with('|') {
        return table_row(block);
    }
    inline(block).trim().to_owned()
}

/// `---`, `***` or `___` (with optional spaces) on a line of their own.
fn is_rule(line: &str) -> bool {
    let marks: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    let first = marks.chars().next();
    matches!(first, Some('-' | '*' | '_'))
        && marks.len() >= 3
        && marks.chars().all(|c| Some(c) == first)
}

/// Strips heading, blockquote and list markers from the start of a line.
fn strip_block(line: &str) -> &str {
    let mut rest = line;
    if rest.starts_with('#') {
        let text = rest.trim_start_matches('#');
        if text.starts_with(' ') {
            rest = text.trim_start();
        }
    }
    while let Some(after) = rest.strip_prefix('>') {
        rest = after.trim_start();
    }
    strip_list_marker(rest)
}

fn strip_list_marker(line: &str) -> &str {
    let bullet = ["- ", "* ", "+ "]
        .into_iter()
        .find_map(|mark| line.strip_prefix(mark))
        .or_else(|| ordered_marker(line));
    let Some(item) = bullet else {
        return line;
    };
    ["[ ] ", "[x] ", "[X] "]
        .into_iter()
        .find_map(|mark| item.strip_prefix(mark))
        .unwrap_or(item)
        .trim_start()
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

/// A table row's cells joined by two spaces; the `---|---` separator row becomes blank.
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
        .collect::<Vec<String>>()
        .join("  ")
}

/// Removes inline Markdown and HTML markup, keeping link text and emphasized words.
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
        '!' if next == Some('[') => index + 1,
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

/// `[text](target)` becomes its text; a bracket without a target stays as written.
fn link(chars: &[char], open: usize, out: &mut String) -> usize {
    let Some((close, after)) = link_span(chars, open) else {
        out.push('[');
        return open + 1;
    };
    let label: String = chars[open + 1..close].iter().collect();
    out.push_str(&inline(&label));
    after
}

/// Index of the closing `]` and the index just past `)` of a `[text](target)` starting at `open`.
fn link_span(chars: &[char], open: usize) -> Option<(usize, usize)> {
    let close = open + 1 + chars[open + 1..].iter().position(|&c| c == ']')?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = close + 2 + chars[close + 2..].iter().position(|&c| c == ')')?;
    Some((close, end + 1))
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
