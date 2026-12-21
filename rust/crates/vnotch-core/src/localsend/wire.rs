//! The HTTP/1.1 subset LocalSend devices send: one request per connection, a body sized by `Content-Length` or sent
//! `chunked`, and an answer that closes the connection. Also what keeps one sender from tying the server up: absolute
//! read deadlines and a cap on connections per address.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, TcpStream};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Largest request head read, in bytes.
const MAX_HEAD: usize = 16 * 1024;
/// Longest chunk-size or trailer line of a chunked body.
const MAX_LINE: usize = 4096;
/// Chunk extensions and trailers one body may carry in all, in bytes.
const MAX_FRAMING: usize = 64 * 1024;
/// Hex digits of the largest chunk size (`u64`).
const MAX_SIZE_DIGITS: usize = 16;
/// How much of a body is read at once.
const READ_SIZE: usize = 64 * 1024;
/// How long one read may wait outside a [`Deadline`].
pub const IDLE: Duration = Duration::from_secs(5);
/// The shortest read timeout set: a zero one means none.
const MIN_WAIT: Duration = Duration::from_millis(1);

/// A connection the server answers on.
pub trait Conn: Read + Write {
    /// Lets a read wait up to `timeout` for data, for a long body after a short head.
    fn idle(&mut self, timeout: Duration);

    /// Whether the sender is gone, checked without blocking and without taking any request byte. An end of stream
    /// counts as gone, also from a sender that only shut down its side after its request: LocalSend's own server
    /// (hyper without half-close) drops such a request too, and stock senders stop a waiting offer by closing it.
    /// Bytes waiting past the request keep it open.
    fn closed(&mut self) -> bool;
}

impl Conn for TcpStream {
    fn idle(&mut self, timeout: Duration) {
        let _ = self.set_read_timeout(Some(timeout));
    }

    fn closed(&mut self) -> bool {
        peer_gone(self)
    }
}

/// [`Conn::closed`] on a socket: peeks one byte without blocking.
fn peer_gone(socket: &TcpStream) -> bool {
    if socket.set_nonblocking(true).is_err() {
        return false;
    }
    let mut one = [0u8; 1];
    let gone = match socket.peek(&mut one) {
        Ok(n) => n == 0,
        Err(e) => !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
    };
    let _ = socket.set_nonblocking(false);
    gone
}

/// `conn` read against a clock: every read ends by a fixed time, however the bytes trickle in. Once dropped, a read
/// waits [`IDLE`] again.
pub struct Deadline<'a, S: Conn> {
    conn: &'a mut S,
    until: Instant,
}

impl<'a, S: Conn> Deadline<'a, S> {
    /// Reads of `conn` that all end within `within` from now.
    pub fn new(conn: &'a mut S, within: Duration) -> Self {
        Self {
            conn,
            until: Instant::now() + within,
        }
    }
}

impl<S: Conn> Read for Deadline<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.conn.idle(left.max(MIN_WAIT));
        self.conn.read(buf)
    }
}

impl<S: Conn> Drop for Deadline<'_, S> {
    fn drop(&mut self) {
        self.conn.idle(IDLE);
    }
}

/// Why [`Gate::enter`] turned a connection away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The server serves as many connections as it takes.
    Full,
    /// The address already holds as many connections as one may.
    PeerFull,
}

/// The connections being served: at most `total` in all and `per_peer` from one address, so one sender cannot take
/// every worker.
pub struct Gate {
    open: Mutex<Vec<(IpAddr, usize)>>,
    total: usize,
    per_peer: usize,
}

/// One connection let in by a [`Gate`]; it counts while it lives.
pub struct Pass<'a> {
    gate: &'a Gate,
    ip: IpAddr,
}

impl Gate {
    /// A gate for `total` connections, `per_peer` of them from one address.
    #[must_use]
    pub const fn new(total: usize, per_peer: usize) -> Self {
        Self {
            open: Mutex::new(Vec::new()),
            total,
            per_peer,
        }
    }

    /// Lets a connection from `ip` in.
    ///
    /// # Errors
    /// Why it is turned away.
    pub fn enter(&self, ip: IpAddr) -> Result<Pass<'_>, Refused> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if open.iter().map(|(_, n)| n).sum::<usize>() >= self.total {
            return Err(Refused::Full);
        }
        match open.iter_mut().find(|(at, _)| *at == ip) {
            Some((_, n)) if *n >= self.per_peer => return Err(Refused::PeerFull),
            Some((_, n)) => *n += 1,
            None => open.push((ip, 1)),
        }
        Ok(Pass { gate: self, ip })
    }
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        let mut open = self
            .gate
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = open.iter().position(|(ip, _)| *ip == self.ip) {
            open[at].1 -= 1;
            if open[at].1 == 0 {
                open.swap_remove(at);
            }
        }
    }
}

/// How a request's body is delimited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Length {
    /// `Content-Length` bytes (0 without a body).
    Fixed(u64),
    /// `Transfer-Encoding: chunked`.
    Chunked,
}

/// A request head and the body bytes read along with it.
#[derive(Debug)]
pub struct Request {
    /// The method, as sent.
    pub method: String,
    /// The path without its query.
    pub path: String,
    /// The decoded query pairs, in order.
    pub query: Vec<(String, String)>,
    /// How the body is delimited.
    pub length: Length,
    rest: Vec<u8>,
}

impl Request {
    /// The first query value named `name`.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The body, read from `conn` as it is consumed.
    pub fn body<'a, S: Read>(&'a mut self, conn: &'a mut S) -> Body<'a, S> {
        Body {
            conn,
            buf: std::mem::take(&mut self.rest),
            pos: 0,
            framing: 0,
            state: match self.length {
                Length::Fixed(len) => State::Fixed(len),
                Length::Chunked => State::Size,
            },
        }
    }
}

/// Reads a request head from `conn`.
///
/// # Errors
/// The status to answer with: 400 for a malformed head or a closed connection, 413 for an oversized head, 501 for a
/// transfer coding other than `chunked`.
pub fn read_request<S: Read>(conn: &mut S) -> Result<Request, u16> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    let end = loop {
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n");
        if let Some(end) = end.filter(|end| end + 4 <= MAX_HEAD) {
            break end;
        }
        // Also when the last read carried the head's end past the limit along with body bytes.
        if buf.len() > MAX_HEAD {
            return Err(413);
        }
        let n = conn.read(&mut chunk).map_err(|_| 400_u16)?;
        if n == 0 {
            return Err(400);
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let rest = buf.split_off(end + 4);
    let head = std::str::from_utf8(&buf[..end]).map_err(|_| 400_u16)?;
    let mut request = parse_head(head)?;
    request.rest = rest;
    Ok(request)
}

fn parse_head(head: &str) -> Result<Request, u16> {
    let mut lines = head.split("\r\n");
    let mut parts = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(400);
    };
    if method.is_empty() || !target.starts_with('/') || !version.starts_with("HTTP/1.") {
        return Err(400);
    }
    let length = framing(lines)?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    Ok(Request {
        method: method.to_owned(),
        path: path.to_owned(),
        query: parse_query(query),
        length,
        rest: Vec::new(),
    })
}

/// How the body of a request with these header `lines` is delimited. 400 for a second framing header or both kinds
/// at once (how requests get smuggled), 501 for a transfer coding other than `chunked`.
fn framing<'a>(lines: impl Iterator<Item = &'a str>) -> Result<Length, u16> {
    let (mut fixed, mut chunked) = (None, false);
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(400_u16)?;
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" if fixed.is_none() => {
                fixed = Some(value.parse::<u64>().map_err(|_| 400_u16)?);
            }
            "transfer-encoding" if !chunked && value.eq_ignore_ascii_case("chunked") => {
                chunked = true;
            }
            "transfer-encoding" if !chunked => return Err(501),
            "content-length" | "transfer-encoding" => return Err(400),
            _ => {}
        }
    }
    match (fixed, chunked) {
        (Some(_), true) => Err(400),
        (_, true) => Ok(Length::Chunked),
        (len, false) => Ok(Length::Fixed(len.unwrap_or(0))),
    }
}

fn parse_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(key), decode(value))
        })
        .collect()
}

/// Percent-decodes a query component, `+` as a space.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
                continue;
            }
            (b'+', _) => out.push(b' '),
            (byte, _) => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A complete response that closes the connection: JSON `body`, or nothing for 204.
#[must_use]
pub fn response(code: u16, body: &str) -> Vec<u8> {
    let reason = match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        501 => "Not Implemented",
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

#[derive(Debug, Clone, Copy)]
enum State {
    /// Bytes left of a `Content-Length` body or of the current chunk.
    Fixed(u64),
    /// Expecting a chunk-size line.
    Size,
    /// Inside a chunk, with this many bytes left before its CRLF.
    Chunk(u64),
    Done,
}

/// A request body as a reader; it ends at the body's end and fails on a short or malformed one.
pub struct Body<'a, S> {
    conn: &'a mut S,
    buf: Vec<u8>,
    pos: usize,
    state: State,
    /// Chunk-extension and trailer bytes read so far, against [`MAX_FRAMING`].
    framing: usize,
}

impl<S: Read> Body<'_, S> {
    /// Reads and drops up to `max` bytes of the body, so an answer sent before it is read is not lost to a reset.
    pub fn skip(mut self, max: u64) {
        let _ = io::copy(&mut (&mut self).take(max), &mut io::sink());
    }

    /// The whole body, at most `limit` bytes.
    ///
    /// # Errors
    /// 413 past `limit`, 400 for a short or malformed body.
    pub fn read_all(mut self, limit: usize) -> Result<Vec<u8>, u16> {
        if let State::Fixed(len) = self.state
            && usize::try_from(len).map_or(true, |len| len > limit)
        {
            return Err(413);
        }
        let mut out = Vec::new();
        let mut chunk = vec![0u8; READ_SIZE];
        loop {
            let n = self.read(&mut chunk).map_err(|_| 400_u16)?;
            if n == 0 {
                return Ok(out);
            }
            if out.len() + n > limit {
                return Err(413);
            }
            out.extend_from_slice(&chunk[..n]);
        }
    }

    /// Reads into `out` from the buffered bytes first, then from the connection; 0 only at the connection's end.
    fn raw(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos < self.buf.len() {
            let n = out.len().min(self.buf.len() - self.pos);
            out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
            self.pos += n;
            return Ok(n);
        }
        self.conn.read(out)
    }

    fn byte(&mut self) -> io::Result<u8> {
        let mut one = [0u8; 1];
        match self.raw(&mut one)? {
            0 => Err(ErrorKind::UnexpectedEof.into()),
            _ => Ok(one[0]),
        }
    }

    /// One CRLF-ended line, without the CRLF.
    fn line(&mut self) -> io::Result<String> {
        let mut line = Vec::new();
        loop {
            match self.byte()? {
                b'\n' if line.last() == Some(&b'\r') => {
                    line.pop();
                    return String::from_utf8(line).map_err(|_| ErrorKind::InvalidData.into());
                }
                _ if line.len() >= MAX_LINE => return Err(ErrorKind::InvalidData.into()),
                byte => line.push(byte),
            }
        }
    }

    /// Counts `n` bytes of chunk extensions or trailers; fails once the body carried more than [`MAX_FRAMING`].
    fn framed(&mut self, n: usize) -> io::Result<()> {
        self.framing += n;
        if self.framing > MAX_FRAMING {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    /// Reads a chunk-size line; at the last chunk, skips the trailers.
    fn next_chunk(&mut self) -> io::Result<State> {
        let line = self.line()?;
        let (size, extension) = line.split_once(';').unwrap_or((&line, ""));
        self.framed(extension.len())?;
        let size = size.trim();
        if size.len() > MAX_SIZE_DIGITS {
            return Err(ErrorKind::InvalidData.into());
        }
        let size =
            u64::from_str_radix(size, 16).map_err(|_| io::Error::from(ErrorKind::InvalidData))?;
        if size > 0 {
            return Ok(State::Chunk(size));
        }
        loop {
            let trailer = self.line()?;
            if trailer.is_empty() {
                return Ok(State::Done);
            }
            self.framed(trailer.len() + 2)?;
        }
    }

    /// Up to `left` bytes of data into `out`.
    fn data(&mut self, out: &mut [u8], left: u64) -> io::Result<usize> {
        let want = usize::try_from(left).map_or(out.len(), |left| left.min(out.len()));
        match self.raw(&mut out[..want])? {
            0 => Err(ErrorKind::UnexpectedEof.into()),
            n => Ok(n),
        }
    }
}

impl<S: Read> Read for Body<'_, S> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        loop {
            match self.state {
                State::Done | State::Fixed(0) => return Ok(0),
                State::Fixed(left) => {
                    let n = self.data(out, left)?;
                    self.state = State::Fixed(left - n as u64);
                    return Ok(n);
                }
                State::Size => self.state = self.next_chunk()?,
                State::Chunk(left) => {
                    let n = self.data(out, left)?;
                    self.state = State::Chunk(left - n as u64);
                    if left == n as u64 {
                        if !self.line()?.is_empty() {
                            return Err(ErrorKind::InvalidData.into());
                        }
                        self.state = State::Size;
                    }
                    return Ok(n);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn request(raw: &[u8]) -> (Request, Cursor<Vec<u8>>) {
        let mut conn = Cursor::new(raw.to_vec());
        (read_request(&mut conn).expect("head"), conn)
    }

    #[test]
    fn a_head_gives_path_query_and_length() {
        let (req, _) = request(
            b"POST /api/x?sessionId=a%20b&pin=1+2&flag HTTP/1.1\r\nContent-Length: 3\r\n\r\n",
        );
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/api/x");
        assert_eq!(req.param("sessionId"), Some("a b"));
        assert_eq!(req.param("pin"), Some("1 2"));
        assert_eq!(req.param("flag"), Some(""));
        assert_eq!(req.param("token"), None);
        assert_eq!(req.length, Length::Fixed(3));
    }

    #[test]
    fn bad_heads_are_refused() {
        let code = |raw: &[u8]| {
            read_request(&mut Cursor::new(raw.to_vec()))
                .map(|_| ())
                .unwrap_err()
        };
        assert_eq!(code(b"GET\r\n\r\n"), 400);
        assert_eq!(code(b"GET / HTTP/1.1\r\nno colon\r\n\r\n"), 400);
        assert_eq!(
            code(b"GET / HTTP/1.1\r\nTransfer-Encoding: gzip\r\n\r\n"),
            501
        );
        assert_eq!(
            code(b"POST / HTTP/1.1\r\nContent-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n"),
            400
        );
        assert_eq!(code(b"GET / HTTP/1.1\r\n"), 400);
        assert_eq!(code(&vec![b'a'; MAX_HEAD + 4096]), 413);
    }

    #[test]
    fn a_sized_body_stops_at_its_length_and_fails_short() {
        let (mut req, mut conn) =
            request(b"POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\nhelloEXTRA");
        assert_eq!(req.body(&mut conn).read_all(10), Ok(b"hello".to_vec()));
        let (mut req, mut conn) = request(b"POST / HTTP/1.1\r\nContent-Length: 9\r\n\r\nhello");
        assert_eq!(req.body(&mut conn).read_all(10), Err(400));
        let (mut req, mut conn) = request(b"POST / HTTP/1.1\r\nContent-Length: 11\r\n\r\nhello");
        assert_eq!(req.body(&mut conn).read_all(10), Err(413));
    }

    #[test]
    fn a_chunked_body_is_decoded_and_bounded() {
        let raw = b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n5;ext=1\r\nhello\r\n6\r\n world\r\n0\r\nX-T: 1\r\n\r\n";
        let (mut req, mut conn) = request(raw);
        assert_eq!(
            req.body(&mut conn).read_all(100),
            Ok(b"hello world".to_vec())
        );
        let (mut req, mut conn) = request(raw);
        assert_eq!(req.body(&mut conn).read_all(4), Err(413));
        let (mut req, mut conn) =
            request(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhelloXX");
        assert_eq!(req.body(&mut conn).read_all(100), Err(400));
        let (mut req, mut conn) =
            request(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n");
        assert_eq!(req.body(&mut conn).read_all(100), Err(400));
    }

    #[test]
    fn responses_close_and_size_their_body() {
        let ok = String::from_utf8(response(429, "{}")).expect("utf8");
        assert!(ok.starts_with("HTTP/1.1 429 Too Many Requests\r\n"), "{ok}");
        assert!(
            ok.ends_with("Content-Length: 2\r\nConnection: close\r\n\r\n{}"),
            "{ok}"
        );
        let none = String::from_utf8(response(204, "x")).expect("utf8");
        assert_eq!(none, "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
    }

    #[test]
    fn a_second_framing_header_and_a_head_ending_past_the_limit_are_refused() {
        let code = |raw: &[u8]| {
            read_request(&mut Cursor::new(raw.to_vec()))
                .map(|_| ())
                .unwrap_err()
        };
        assert_eq!(
            code(b"POST / HTTP/1.1\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n"),
            400
        );
        assert_eq!(
            code(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n"),
            400
        );
        // A head that ends just past the limit, read in one go with its body.
        let mut raw = b"GET / HTTP/1.1\r\nX: ".to_vec();
        raw.resize(MAX_HEAD - 2, b'a');
        raw.extend_from_slice(b"\r\n\r\nbody");
        assert_eq!(code(&raw), 413);
    }

    #[test]
    fn chunk_extensions_and_trailers_share_one_budget() {
        let mut raw = b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        let ext = format!(";{}", "e".repeat(MAX_LINE - 8));
        for _ in 0..=MAX_FRAMING / (MAX_LINE - 8) {
            raw.extend_from_slice(format!("1{ext}\r\nx\r\n").as_bytes());
        }
        raw.extend_from_slice(b"0\r\n\r\n");
        let (mut req, mut conn) = request(&raw);
        assert_eq!(req.body(&mut conn).read_all(1 << 20), Err(400));

        let mut raw = b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n".to_vec();
        for _ in 0..=MAX_FRAMING / 100 {
            raw.extend_from_slice(format!("X-T: {}\r\n", "t".repeat(95)).as_bytes());
        }
        raw.extend_from_slice(b"\r\n");
        let (mut req, mut conn) = request(&raw);
        assert_eq!(req.body(&mut conn).read_all(100), Err(400));

        let (mut req, mut conn) = request(
            b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n00000000000000001\r\nx\r\n0\r\n\r\n",
        );
        assert_eq!(
            req.body(&mut conn).read_all(100),
            Err(400),
            "17 size digits"
        );
    }

    /// A loopback server like the app's: a gate of `total` connections, `per_peer` from one address, and a head that
    /// must arrive within `head`. Its port.
    fn gated(total: usize, per_peer: usize, head: Duration) -> u16 {
        use std::net::TcpListener;
        use std::sync::Arc;

        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let gate = Arc::new(Gate::new(total, per_peer));
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let ip = stream.peer_addr().expect("peer").ip();
                let gate = Arc::clone(&gate);
                std::thread::spawn(move || {
                    let Ok(_pass) = gate.enter(ip) else {
                        return;
                    };
                    let code = read_request(&mut Deadline::new(&mut stream, head))
                        .map_or_else(|c| c, |_| 200);
                    let _ = stream.write_all(&response(code, "{}"));
                });
            }
        });
        port
    }

    #[test]
    fn a_stalled_sender_holds_no_more_than_its_share_and_not_for_long() {
        use std::net::{Ipv4Addr, Shutdown};

        let port = gated(32, 8, Duration::from_millis(600));
        let connect = || TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        let mut stalled: Vec<TcpStream> = (0..8).map(|_| connect()).collect();
        std::thread::sleep(Duration::from_millis(100));
        let mut ninth = connect();
        ninth
            .set_read_timeout(Some(Duration::from_millis(400)))
            .expect("timeout");
        let mut out = Vec::new();
        assert!(
            matches!(ninth.read_to_end(&mut out), Ok(0)),
            "turned away at once, without an answer: {out:?}"
        );
        // A byte every 100 ms (the read's wait) does not stretch the deadline.
        let mut slow = stalled.remove(0);
        slow.set_read_timeout(Some(Duration::from_millis(100)))
            .expect("timeout");
        let (started, mut buf) = (std::time::Instant::now(), [0u8; 64]);
        let n = (0..20)
            .find_map(|_| {
                let _ = slow.write_all(b"G");
                slow.read(&mut buf).ok().filter(|n| *n > 0)
            })
            .expect("answered");
        assert!(buf[..n].starts_with(b"HTTP/1.1 400"), "{:?}", &buf[..n]);
        assert!(started.elapsed() < Duration::from_secs(2));
        let _ = slow.shutdown(Shutdown::Both);
        // The other seven are still open but past their deadline: their places are free again.
        std::thread::sleep(Duration::from_millis(700));
        let mut fresh = connect();
        fresh.write_all(b"GET / HTTP/1.1\r\n\r\n").expect("write");
        let mut reply = String::new();
        fresh.read_to_string(&mut reply).expect("read");
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        drop(stalled);
    }

    #[test]
    fn the_gate_counts_per_address_and_in_all() {
        let gate = Gate::new(3, 2);
        let (a, b) = (IpAddr::from([10, 0, 0, 1]), IpAddr::from([10, 0, 0, 2]));
        let one = gate.enter(a).expect("first");
        let _two = gate.enter(a).expect("second");
        assert_eq!(gate.enter(a).err(), Some(Refused::PeerFull));
        let _three = gate.enter(b).expect("another address");
        assert_eq!(gate.enter(b).err(), Some(Refused::Full));
        drop(one);
        assert!(gate.enter(a).is_ok());
    }
}
