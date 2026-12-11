//! The request head and response format of the loopback protocol: a deliberately small subset of HTTP/1.1, parsed
//! without a dependency. Bodies are read by the caller using the length this module checks against [`MAX_BODY`].

use std::io::Read;

/// Largest request head the server reads, in bytes.
pub const MAX_HEAD: usize = 8 * 1024;
/// Largest request body the server accepts, in bytes.
pub const MAX_BODY: usize = 256 * 1024;
/// Header that carries the per-run token.
pub const TOKEN_HEADER: &str = "x-vnotch-token";

/// A parsed request head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// Request method, as sent.
    pub method: String,
    /// Request path, as sent.
    pub path: String,
    /// Body length in bytes; 0 when the request has no body.
    pub content_length: usize,
    /// The token header, when present.
    pub token: Option<String>,
}

/// Why a request head is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadError {
    /// Not an HTTP/1.x request head, or a header this protocol does not accept.
    Malformed,
    /// A body is sent without a `Content-Length`.
    LengthRequired,
    /// The declared body or the head is larger than the limit.
    TooLarge,
}

/// Index just past the blank line that ends a head, when `buf` holds a complete head.
#[must_use]
pub fn find_head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

/// Parses the head `raw` (up to the blank line, the blank line excluded).
///
/// # Errors
/// Returns [`HeadError`] for a malformed head, a missing or oversized length, or chunked transfer encoding.
pub fn parse_head(raw: &[u8]) -> Result<Head, HeadError> {
    if raw.len() > MAX_HEAD {
        return Err(HeadError::TooLarge);
    }
    let text = std::str::from_utf8(raw).map_err(|_| HeadError::Malformed)?;
    let mut lines = text.split("\r\n");
    let (method, path) = parse_request_line(lines.next().ok_or(HeadError::Malformed)?)?;
    let mut content_length = None;
    let mut token = None;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(HeadError::Malformed)?;
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => content_length = Some(parse_length(value)?),
            TOKEN_HEADER => token = Some(value.to_owned()),
            "transfer-encoding" => return Err(HeadError::Malformed),
            _ => {}
        }
    }
    Ok(Head {
        method: method.to_owned(),
        path: path.to_owned(),
        content_length: content_length.unwrap_or(0),
        token,
    })
}

/// The method and path of a request line `METHOD /path HTTP/1.x`.
fn parse_request_line(line: &str) -> Result<(&str, &str), HeadError> {
    let mut parts = line.split(' ');
    let (Some(method), Some(path), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(HeadError::Malformed);
    };
    if !version.starts_with("HTTP/1.") || method.is_empty() || !path.starts_with('/') {
        return Err(HeadError::Malformed);
    }
    Ok((method, path))
}

fn parse_length(value: &str) -> Result<usize, HeadError> {
    let len = value.parse::<usize>().map_err(|_| HeadError::Malformed)?;
    if len > MAX_BODY {
        return Err(HeadError::TooLarge);
    }
    Ok(len)
}

/// Whether `given` is the expected token. Compares every byte, so timing does not reveal a prefix.
#[must_use]
pub fn token_matches(given: Option<&str>, expected: &str) -> bool {
    let Some(given) = given else {
        return false;
    };
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A complete HTTP/1.1 response that closes the connection. A 204 carries no body or length.
#[must_use]
pub fn response(code: u16, body: &str) -> Vec<u8> {
    let reason = match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Payload Too Large",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    if code == 204 {
        return format!("HTTP/1.1 204 {reason}\r\nConnection: close\r\n\r\n").into_bytes();
    }
    format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// Reads up to the end of the head. Returns the head (without the blank line) and any body bytes already read.
///
/// # Errors
/// The HTTP status to answer with: 413 for an oversized head, 400 for a read error or an early close.
pub fn read_head<R: Read>(stream: &mut R) -> Result<(Vec<u8>, Vec<u8>), u16> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(end) = find_head_end(&buf) {
            let rest = buf.split_off(end);
            buf.truncate(end - 4);
            return Ok((buf, rest));
        }
        if buf.len() > MAX_HEAD {
            return Err(413);
        }
        let n = stream.read(&mut chunk).map_err(|_| 400_u16)?;
        if n == 0 {
            return Err(400);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// Reads the body until it holds `len` bytes, then keeps exactly those.
///
/// # Errors
/// 400 for a read error or a connection closed before `len` bytes.
pub fn read_body<R: Read>(stream: &mut R, body: &mut Vec<u8>, len: usize) -> Result<(), u16> {
    let mut chunk = [0u8; 4096];
    while body.len() < len {
        let n = stream.read(&mut chunk).map_err(|_| 400_u16)?;
        if n == 0 {
            return Err(400);
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str =
        "POST /v1/ask HTTP/1.1\r\nHost: 127.0.0.1\r\nX-VNotch-Token: abc\r\nContent-Length: 12";

    #[test]
    fn parses_method_path_length_and_token() {
        let head = parse_head(HEAD.as_bytes()).expect("valid head");
        assert_eq!(head.method, "POST");
        assert_eq!(head.path, "/v1/ask");
        assert_eq!(head.content_length, 12);
        assert_eq!(head.token.as_deref(), Some("abc"));
    }

    #[test]
    fn rejects_malformed_heads() {
        assert_eq!(parse_head(b"POST\r\n"), Err(HeadError::Malformed));
        assert_eq!(parse_head(b"POST / SPDY/3\r\n"), Err(HeadError::Malformed));
        assert_eq!(
            parse_head(b"POST x HTTP/1.1\r\n"),
            Err(HeadError::Malformed)
        );
        assert_eq!(
            parse_head(b"POST / HTTP/1.1\r\nno-colon-here"),
            Err(HeadError::Malformed)
        );
        assert_eq!(
            parse_head(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked"),
            Err(HeadError::Malformed)
        );
    }

    #[test]
    fn refuses_oversized_body_and_head() {
        let big = format!("POST / HTTP/1.1\r\nContent-Length: {}", MAX_BODY + 1);
        assert_eq!(parse_head(big.as_bytes()), Err(HeadError::TooLarge));
        let long = vec![b'a'; MAX_HEAD + 1];
        assert_eq!(parse_head(&long), Err(HeadError::TooLarge));
    }

    #[test]
    fn token_must_match_exactly() {
        assert!(token_matches(Some("secret"), "secret"));
        assert!(!token_matches(Some("secre"), "secret"));
        assert!(!token_matches(Some("secreX"), "secret"));
        assert!(!token_matches(None, "secret"));
    }

    #[test]
    fn finds_the_end_of_the_head() {
        let buf = b"POST / HTTP/1.1\r\nA: b\r\n\r\nbody";
        assert_eq!(find_head_end(buf), Some(buf.len() - 4));
        assert_eq!(find_head_end(b"POST / HTTP/1.1\r\n"), None);
    }

    #[test]
    fn response_is_well_formed() {
        let body = String::from_utf8(response(200, "{}")).expect("utf8");
        assert!(body.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(body.contains("Content-Length: 2\r\n"));
        assert!(body.ends_with("\r\n\r\n{}"));
        let none = String::from_utf8(response(204, "ignored")).expect("utf8");
        assert_eq!(none, "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
    }
}
