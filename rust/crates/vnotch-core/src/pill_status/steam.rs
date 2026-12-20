//! Steam's text files: the Valve `KeyValues` format of `libraryfolders.vdf` and `appmanifest_<id>.acf`, and the
//! download progress an app manifest reports.
//!
//! Only the reading side is here. The files are found and read by the app; nothing is written.

/// Steam `StateFlags` bit: an update (and so a download) is running.
pub const STATE_UPDATE_RUNNING: u32 = 0x100;
/// Steam `StateFlags` bit: the running update is paused.
pub const STATE_UPDATE_PAUSED: u32 = 0x200;
/// Steam `StateFlags` bit: an update has started.
pub const STATE_UPDATE_STARTED: u32 = 0x400;

/// A value in a `KeyValues` document: a string, or a block of named children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kv {
    /// A quoted or bare string.
    Text(String),
    /// A `{ ... }` block.
    Block(Vec<(String, Kv)>),
}

/// One app manifest, as far as the notch needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppManifest {
    /// Steam app id.
    pub app_id: u32,
    /// The game's name.
    pub name: String,
    /// The `StateFlags` bit set.
    pub state_flags: u32,
    /// Bytes of the current update already on disk.
    pub bytes_downloaded: u64,
    /// Bytes the current update needs in total.
    pub bytes_to_download: u64,
    /// Bytes of the current update already written to the staging folder.
    pub bytes_staged: u64,
    /// Bytes the current update writes to the staging folder in total.
    pub bytes_to_stage: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Text(String),
    Open,
    Close,
}

fn tokenize(text: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '{' => tokens.push(Token::Open),
            '}' => tokens.push(Token::Close),
            '/' if chars.peek() == Some(&'/') => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        break;
                    }
                }
            }
            '"' => tokens.push(Token::Text(quoted(&mut chars)?)),
            other => {
                let mut bare = String::from(other);
                while let Some(&next) = chars.peek() {
                    if next.is_whitespace() || next == '{' || next == '}' || next == '"' {
                        break;
                    }
                    bare.push(next);
                    chars.next();
                }
                tokens.push(Token::Text(bare));
            }
        }
    }
    Some(tokens)
}

/// The body of a quoted string after its opening quote, with `\"`, `\\`, `\n` and `\t` unescaped.
fn quoted(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    let mut out = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
}

fn parse_pairs(tokens: &[Token], pos: &mut usize, nested: bool) -> Option<Vec<(String, Kv)>> {
    let mut pairs = Vec::new();
    loop {
        match tokens.get(*pos) {
            None => return (!nested).then_some(pairs),
            Some(Token::Close) => {
                *pos += 1;
                return nested.then_some(pairs);
            }
            Some(Token::Open) => return None,
            Some(Token::Text(key)) => {
                let key = key.clone();
                *pos += 1;
                let value = match tokens.get(*pos)? {
                    Token::Text(text) => {
                        *pos += 1;
                        Kv::Text(text.clone())
                    }
                    Token::Open => {
                        *pos += 1;
                        Kv::Block(parse_pairs(tokens, pos, true)?)
                    }
                    Token::Close => return None,
                };
                pairs.push((key, value));
            }
        }
    }
}

/// Parses a `KeyValues` document into its top-level pairs. `None` when the text is not well formed.
#[must_use]
pub fn parse(text: &str) -> Option<Vec<(String, Kv)>> {
    let tokens = tokenize(text)?;
    let mut pos = 0;
    parse_pairs(&tokens, &mut pos, false)
}

/// The child named `key` (ignoring case) of a block.
#[must_use]
pub fn child<'a>(pairs: &'a [(String, Kv)], key: &str) -> Option<&'a Kv> {
    pairs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

fn text_of<'a>(pairs: &'a [(String, Kv)], key: &str) -> Option<&'a str> {
    match child(pairs, key)? {
        Kv::Text(text) => Some(text),
        Kv::Block(_) => None,
    }
}

/// Library folder paths listed in `libraryfolders.vdf`, in file order. Both the current layout (a block per library
/// with a `path` key) and the older one (a plain path per numbered key) are read.
#[must_use]
pub fn library_paths(vdf: &str) -> Vec<String> {
    let Some(top) = parse(vdf) else {
        return Vec::new();
    };
    let Some(Kv::Block(libraries)) = child(&top, "libraryfolders") else {
        return Vec::new();
    };
    libraries
        .iter()
        .filter_map(|(key, value)| match value {
            Kv::Text(path) if key.chars().all(|c| c.is_ascii_digit()) => Some(path.clone()),
            Kv::Block(fields) => text_of(fields, "path").map(str::to_owned),
            Kv::Text(_) => None,
        })
        .collect()
}

/// The app manifest in an `appmanifest_<id>.acf` file. `None` when the file has no `AppState` block.
#[must_use]
pub fn manifest(acf: &str) -> Option<AppManifest> {
    let top = parse(acf)?;
    let Kv::Block(fields) = child(&top, "AppState")? else {
        return None;
    };
    let number = |key: &str| text_of(fields, key).and_then(|t| t.parse::<u64>().ok());
    Some(AppManifest {
        app_id: u32::try_from(number("appid")?).ok()?,
        name: text_of(fields, "name").unwrap_or_default().to_owned(),
        state_flags: u32::try_from(number("StateFlags").unwrap_or(0)).unwrap_or(0),
        bytes_downloaded: number("BytesDownloaded").unwrap_or(0),
        bytes_to_download: number("BytesToDownload").unwrap_or(0),
        bytes_staged: number("BytesStaged").unwrap_or(0),
        bytes_to_stage: number("BytesToStage").unwrap_or(0),
    })
}

/// Whether the manifest's update is running and not paused, whatever the byte counters say.
#[must_use]
pub fn is_downloading(app: &AppManifest) -> bool {
    app.state_flags & (STATE_UPDATE_RUNNING | STATE_UPDATE_STARTED) != 0
        && app.state_flags & STATE_UPDATE_PAUSED == 0
}

/// Download progress in whole percent (`0..=100`) when the manifest is downloading and bytes remain. `None` otherwise.
#[must_use]
pub fn download_percent(app: &AppManifest) -> Option<u8> {
    if !is_downloading(app) || app.bytes_to_download == 0 {
        return None;
    }
    let percent = (app.bytes_downloaded.saturating_mul(100) / app.bytes_to_download).min(100);
    u8::try_from(percent).ok()
}

/// Downloaded bytes, from the manifest or from `written`, the bytes Steam wrote to disk since the update started.
/// Steam rewrites the manifest's counters only every so often, but it writes each staged byte once, so the write
/// count, scaled from staged to downloaded bytes, tracks the download live. Capped at the update's total when known.
#[must_use]
pub fn downloaded_bytes(app: &AppManifest, written: u64) -> u64 {
    let staged = written.max(app.bytes_staged);
    let from_writes = if app.bytes_to_stage == 0 {
        staged
    } else {
        let scaled = u128::from(staged.min(app.bytes_to_stage)) * u128::from(app.bytes_to_download)
            / u128::from(app.bytes_to_stage);
        u64::try_from(scaled).unwrap_or(u64::MAX)
    };
    let done = app.bytes_downloaded.max(from_writes);
    if app.bytes_to_download == 0 {
        done
    } else {
        done.min(app.bytes_to_download)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIBRARY: &str = r#""libraryfolders"
{
	"contentstatsid"		"123456"
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"apps"
		{
			"228980"		"1234"
		}
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
	}
}
"#;

    const OLD_LIBRARY: &str = r#""LibraryFolders"
{
	"TimeNextStatsReport"		"1"
	"1"		"E:\\Games\\Steam"
}"#;

    const ACF: &str = r#""AppState"
{
	"appid"		"1091500"
	"Universe"		"1"
	"name"		"Cyberpunk 2077"
	"StateFlags"		"1026"
	"installdir"		"Cyberpunk 2077"
	"BytesToDownload"		"4000000000"
	"BytesDownloaded"		"1000000000"
	"SizeOnDisk"		"0"
}"#;

    #[test]
    fn library_paths_read_both_layouts_and_unescape_backslashes() {
        assert_eq!(
            library_paths(LIBRARY),
            vec![
                r"C:\Program Files (x86)\Steam".to_owned(),
                r"D:\SteamLibrary".to_owned()
            ]
        );
        assert_eq!(
            library_paths(OLD_LIBRARY),
            vec![r"E:\Games\Steam".to_owned()]
        );
        assert_eq!(library_paths("not a vdf {"), Vec::<String>::new());
    }

    #[test]
    fn manifest_reads_the_download_counters() {
        let app = manifest(ACF).unwrap();
        assert_eq!(app.app_id, 1_091_500);
        assert_eq!(app.name, "Cyberpunk 2077");
        assert_eq!(app.state_flags, 1026);
        assert_eq!(app.bytes_downloaded, 1_000_000_000);
        assert_eq!(app.bytes_to_download, 4_000_000_000);
    }

    #[test]
    fn percent_only_while_an_update_runs_and_is_not_paused() {
        let mut app = manifest(ACF).unwrap();
        assert_eq!(download_percent(&app), Some(25));
        app.state_flags = 4;
        assert_eq!(
            download_percent(&app),
            None,
            "a fully installed app is not downloading"
        );
        app.state_flags = STATE_UPDATE_RUNNING | STATE_UPDATE_PAUSED;
        assert_eq!(
            download_percent(&app),
            None,
            "a paused update is not downloading"
        );
        app.state_flags = STATE_UPDATE_RUNNING;
        app.bytes_downloaded = 9_000_000_000;
        assert_eq!(
            download_percent(&app),
            Some(100),
            "percent is capped at 100"
        );
        app.bytes_to_download = 0;
        assert_eq!(download_percent(&app), None);
        assert!(
            is_downloading(&app),
            "a running update with no total yet is still a download"
        );
    }

    #[test]
    fn a_manifest_without_app_state_is_ignored() {
        assert!(manifest(r#""Other" { "appid" "1" }"#).is_none());
        assert!(manifest("\"AppState\" {").is_none(), "unclosed block");
    }

    #[test]
    fn writes_scale_from_staged_to_downloaded_bytes_and_stop_at_the_total() {
        let mut app = manifest(ACF).unwrap();
        app.bytes_downloaded = 0;
        app.bytes_to_stage = 8_000_000_000;
        assert_eq!(downloaded_bytes(&app, 2_000_000_000), 1_000_000_000);
        assert_eq!(
            downloaded_bytes(&app, 20_000_000_000),
            4_000_000_000,
            "stray writes never pass the total"
        );
        app.bytes_downloaded = 3_000_000_000;
        assert_eq!(
            downloaded_bytes(&app, 0),
            3_000_000_000,
            "the manifest wins when it is ahead"
        );
    }

    #[test]
    fn comments_escapes_and_bare_words_parse() {
        let pairs = parse("// header\n\"a\" \"x\\\"y\\\\z\"\nb c // trailing\n").unwrap();
        assert_eq!(child(&pairs, "a"), Some(&Kv::Text("x\"y\\z".to_owned())));
        assert_eq!(child(&pairs, "b"), Some(&Kv::Text("c".to_owned())));
    }
}
