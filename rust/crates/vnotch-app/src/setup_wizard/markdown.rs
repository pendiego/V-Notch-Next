//! The Markdown the terms of service use, reduced to blocks: headings, paragraphs and bullets.
//! Inline emphasis, code spans and links are flattened to plain text.

/// What a block is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A heading of level 1 to 3.
    Heading(u8),
    /// A paragraph (a run of lines, or a block quote).
    Paragraph,
    /// A bulleted list item.
    Bullet,
}

/// One block of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// How the block is drawn.
    pub kind: Kind,
    /// The text with inline markup removed.
    pub text: String,
}

/// Parses `source` into blocks in reading order.
#[must_use]
pub fn parse(source: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    for raw in source.lines() {
        let line = raw.trim();
        if line.is_empty() {
            flush(&mut paragraph, &mut blocks);
        } else if let Some((level, text)) = heading(line) {
            flush(&mut paragraph, &mut blocks);
            blocks.push(Block {
                kind: Kind::Heading(level),
                text: plain(text),
            });
        } else if let Some(item) = bullet(line) {
            flush(&mut paragraph, &mut blocks);
            blocks.push(Block {
                kind: Kind::Bullet,
                text: plain(item),
            });
        } else {
            paragraph.push(line.strip_prefix('>').unwrap_or(line).trim());
        }
    }
    flush(&mut paragraph, &mut blocks);
    blocks
}

fn flush(lines: &mut Vec<&str>, blocks: &mut Vec<Block>) {
    if lines.is_empty() {
        return;
    }
    let text = plain(&lines.join(" "));
    lines.clear();
    if !text.is_empty() {
        blocks.push(Block {
            kind: Kind::Paragraph,
            text,
        });
    }
}

/// The level (capped at 3) and text of an ATX heading such as `## Title`.
fn heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&byte| byte == b'#').count();
    let rest = line.get(hashes..)?;
    if hashes == 0 || hashes > 6 || !rest.starts_with(' ') {
        return None;
    }
    let level = u8::try_from(hashes.min(3)).unwrap_or(3);
    Some((level, rest.trim()))
}

/// The text of a bulleted line introduced by `-`, `*` or `+`.
fn bullet(line: &str) -> Option<&str> {
    ["- ", "* ", "+ "]
        .iter()
        .find_map(|marker| line.strip_prefix(marker))
        .map(str::trim)
}

/// Removes emphasis markers and code ticks, and keeps the label of each `[label](target)` link.
#[must_use]
pub fn plain(text: &str) -> String {
    let unmarked = text.replace("**", "").replace(['`', '*'], "");
    strip_links(&unmarked)
}

fn strip_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find(']') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let label = &after[..close];
        let target = after[close + 1..]
            .strip_prefix('(')
            .and_then(|tail| tail.find(')').map(|end| &tail[end + 1..]));
        if let Some(remaining) = target {
            out.push_str(label);
            rest = remaining;
        } else {
            out.push('[');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}
