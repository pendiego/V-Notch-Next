//! The "Search in browser" entry of Spotlight: the user's search template with the query percent-encoded into it.

/// Search template used until the user changes `SearchUrl`; `%s` marks where the query goes.
pub const DEFAULT_SEARCH_URL: &str = "https://www.google.com/search?q=%s";

/// Target of the built-in "Search in browser" action. The query travels with it, so the target itself is fixed.
pub const WEB_SEARCH_TARGET: &str = "vnotch-action:webSearch";

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Whether `url` starts with `http://` or `https://` (case-insensitive). Only these may be opened by Spotlight.
#[must_use]
pub fn is_web_url(url: &str) -> bool {
    url.get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        || url
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
}

/// Builds the browser search URL for `query` from `template`.
///
/// Returns `None` when the query is blank, or when the template is not an `http`/`https` URL with a `%s` slot
/// or contains control characters. The query is percent-encoded (RFC 3986 unreserved bytes kept, the rest as
/// `%XX` over its UTF-8 bytes), so a space becomes `%20`.
#[must_use]
pub fn build_search_url(template: &str, query: &str) -> Option<String> {
    let template = template.trim();
    let query = query.trim();
    if query.is_empty() || !is_web_url(template) || !template.contains("%s") {
        return None;
    }
    if template.chars().any(char::is_control) {
        return None;
    }
    Some(template.replacen("%s", &percent_encode(query), 1))
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0F)]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_the_query_into_the_template() {
        assert_eq!(
            build_search_url(DEFAULT_SEARCH_URL, "rust lang").as_deref(),
            Some("https://www.google.com/search?q=rust%20lang")
        );
        assert_eq!(
            build_search_url(DEFAULT_SEARCH_URL, "a&b=c/d?e#f").as_deref(),
            Some("https://www.google.com/search?q=a%26b%3Dc%2Fd%3Fe%23f")
        );
        // Non-ASCII is encoded per UTF-8 byte; the unreserved set is kept as is.
        assert_eq!(
            build_search_url("https://x.test/?q=%s", "é-_.~9").as_deref(),
            Some("https://x.test/?q=%C3%A9-_.~9")
        );
    }

    #[test]
    fn trims_and_rejects_blank_queries() {
        assert_eq!(
            build_search_url(DEFAULT_SEARCH_URL, "  go  ").as_deref(),
            Some("https://www.google.com/search?q=go")
        );
        assert_eq!(build_search_url(DEFAULT_SEARCH_URL, "   "), None);
        assert_eq!(build_search_url(DEFAULT_SEARCH_URL, ""), None);
    }

    #[test]
    fn rejects_templates_that_are_not_web_urls_with_a_slot() {
        assert_eq!(build_search_url("https://x.test/?q=", "a"), None);
        assert_eq!(build_search_url("javascript:alert(%s)", "a"), None);
        assert_eq!(build_search_url("file:///C:/%s", "a"), None);
        assert_eq!(
            build_search_url("https://x.test/?q=%s\r\nHost: evil", "a"),
            None
        );
        assert_eq!(
            build_search_url("HTTP://x.test/?q=%s", "a").as_deref(),
            Some("HTTP://x.test/?q=a")
        );
    }

    #[test]
    fn only_the_first_slot_is_replaced() {
        assert_eq!(
            build_search_url("https://x.test/%s/%s", "a").as_deref(),
            Some("https://x.test/a/%s")
        );
    }

    #[test]
    fn web_url_check_is_scheme_only() {
        assert!(is_web_url("https://a.test"));
        assert!(is_web_url("HttP://a.test"));
        assert!(!is_web_url("ftp://a.test"));
        assert!(!is_web_url("https:"));
        assert!(!is_web_url(""));
    }
}
