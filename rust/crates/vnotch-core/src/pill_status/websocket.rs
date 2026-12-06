//! The WebSocket wire format (RFC 6455) a client needs: the opening handshake and frames, both ways.
//!
//! Only what the OBS client uses is handled: text and binary messages, fragmented messages, ping, pong and close.
//! Extensions (compression) are never negotiated, so frames with reserved bits are rejected. The socket itself is
//! the app's business; this module turns bytes into messages and back.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha1::{Digest, Sha1};

/// The GUID the server folds into its `Sec-WebSocket-Accept` answer (RFC 6455 section 1.3).
const ACCEPT_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// Largest message accepted, in bytes. OBS messages are a few hundred bytes; this only bounds a broken peer.
const MAX_MESSAGE_BYTES: u64 = 16 * 1024 * 1024;

/// Why bytes from the peer cannot be a valid WebSocket stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolError {
    /// A reserved bit is set or the opcode is unknown.
    Unsupported,
    /// A control frame is fragmented or longer than 125 bytes.
    BadControlFrame,
    /// A continuation frame arrived with no message to continue, or a new message began mid-message.
    BadSequence,
    /// The message is larger than the accepted maximum.
    TooLarge,
    /// The text message is not valid UTF-8.
    BadUtf8,
}

/// A complete message from the peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// A text message.
    Text(String),
    /// A binary message.
    Binary(Vec<u8>),
    /// A ping; the answer is a pong with the same payload.
    Ping(Vec<u8>),
    /// A pong.
    Pong(Vec<u8>),
    /// A close frame.
    Close,
}

/// The `Sec-WebSocket-Key` for a handshake, from 16 random bytes the caller supplies.
#[must_use]
pub fn client_key(random: [u8; 16]) -> String {
    STANDARD.encode(random)
}

/// The `Sec-WebSocket-Accept` value the server must answer `key` with.
#[must_use]
pub fn accept_key(key: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(key.as_bytes());
    hasher.update(ACCEPT_GUID.as_bytes());
    STANDARD.encode(hasher.finalize())
}

/// The HTTP upgrade request for `host` (`127.0.0.1:4455`) using `key` and the `obswebsocket.json` subprotocol.
#[must_use]
pub fn handshake_request(host: &str, key: &str) -> String {
    format!(
        "GET / HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Protocol: obswebsocket.json\r\n\r\n"
    )
}

/// Whether the server's response head is a `101 Switching Protocols` answer to a request made with `key`.
#[must_use]
pub fn handshake_accepted(head: &str, key: &str) -> bool {
    let mut lines = head.split("\r\n");
    let status_ok = lines
        .next()
        .is_some_and(|line| line.split_whitespace().nth(1) == Some("101"));
    let expected = accept_key(key);
    status_ok
        && lines.any(|line| {
            line.split_once(':').is_some_and(|(name, value)| {
                name.trim().eq_ignore_ascii_case("sec-websocket-accept") && value.trim() == expected
            })
        })
}

/// Encodes one unfragmented client frame. Client frames are masked with `mask` (RFC 6455 section 5.3).
#[must_use]
pub fn encode_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x80 | (opcode & 0x0F));
    let len = payload.len();
    match (u8::try_from(len), u16::try_from(len)) {
        (Ok(short), _) if short < 126 => frame.push(0x80 | short),
        (_, Ok(len16)) => {
            frame.push(0x80 | 0x7E);
            frame.extend_from_slice(&len16.to_be_bytes());
        }
        _ => {
            frame.push(0x80 | 0x7F);
            frame.extend_from_slice(&u64::try_from(len).unwrap_or(u64::MAX).to_be_bytes());
        }
    }
    frame.extend_from_slice(&mask);
    frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    frame
}

/// Reassembles messages from the bytes a socket delivers in any chunking.
#[derive(Debug, Default)]
pub struct Reader {
    buffer: Vec<u8>,
    partial: Option<(u8, Vec<u8>)>,
}

impl Reader {
    /// Adds bytes received from the socket.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next complete message, or `None` when more bytes are needed.
    ///
    /// # Errors
    /// Returns a [`ProtocolError`] when the stream is not valid WebSocket; the connection must then be dropped.
    pub fn next_message(&mut self) -> Result<Option<Message>, ProtocolError> {
        loop {
            let Some(frame) = parse_frame(&self.buffer)? else {
                return Ok(None);
            };
            self.buffer.drain(..frame.used);
            if frame.opcode >= 0x8 {
                if !frame.fin || frame.payload.len() > 125 {
                    return Err(ProtocolError::BadControlFrame);
                }
                return Ok(Some(control(frame.opcode, frame.payload)));
            }
            if let Some(message) = self.absorb(frame.fin, frame.opcode, &frame.payload)? {
                return Ok(Some(message));
            }
        }
    }

    fn absorb(
        &mut self,
        fin: bool,
        opcode: u8,
        payload: &[u8],
    ) -> Result<Option<Message>, ProtocolError> {
        let (kind, mut data) = match (opcode, self.partial.take()) {
            (0x0, Some(partial)) => partial,
            (0x0, None) | (0x1 | 0x2, Some(_)) => return Err(ProtocolError::BadSequence),
            (0x1 | 0x2, None) => (opcode, Vec::new()),
            _ => return Err(ProtocolError::Unsupported),
        };
        if data.len() as u64 + payload.len() as u64 > MAX_MESSAGE_BYTES {
            return Err(ProtocolError::TooLarge);
        }
        data.extend_from_slice(payload);
        if !fin {
            self.partial = Some((kind, data));
            return Ok(None);
        }
        if kind == 0x1 {
            let text = String::from_utf8(data).map_err(|_| ProtocolError::BadUtf8)?;
            Ok(Some(Message::Text(text)))
        } else {
            Ok(Some(Message::Binary(data)))
        }
    }
}

fn control(opcode: u8, payload: Vec<u8>) -> Message {
    match opcode {
        0x8 => Message::Close,
        0x9 => Message::Ping(payload),
        _ => Message::Pong(payload),
    }
}

/// One complete frame: whether it ends its message, its opcode, its unmasked payload and the bytes it took.
struct Frame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
    used: usize,
}

/// A frame header: its flags and opcode, the payload length, the mask and the header's size in bytes.
struct Header {
    fin: bool,
    opcode: u8,
    len: u64,
    mask: Option<[u8; 4]>,
    size: usize,
}

/// The payload length and the header bytes it took, from the 7-bit `code` and the bytes after the first two; `None`
/// when those have not all arrived.
fn payload_len(buf: &[u8], code: u8) -> Option<(u64, usize)> {
    match code {
        126 => buf
            .get(2..4)
            .map(|bytes| (u64::from(u16::from_be_bytes([bytes[0], bytes[1]])), 4)),
        127 => buf.get(2..10).map(|bytes| {
            let mut eight = [0u8; 8];
            eight.copy_from_slice(bytes);
            (u64::from_be_bytes(eight), 10)
        }),
        short => Some((u64::from(short), 2)),
    }
}

/// Reads the header at the start of `buf`, or `None` when it is incomplete.
fn parse_header(buf: &[u8]) -> Result<Option<Header>, ProtocolError> {
    let (Some(&b0), Some(&b1)) = (buf.first(), buf.get(1)) else {
        return Ok(None);
    };
    if b0 & 0x70 != 0 {
        return Err(ProtocolError::Unsupported);
    }
    let Some((len, mut size)) = payload_len(buf, b1 & 0x7F) else {
        return Ok(None);
    };
    let mask = if b1 & 0x80 != 0 {
        let Some(key) = buf.get(size..size + 4) else {
            return Ok(None);
        };
        size += 4;
        Some([key[0], key[1], key[2], key[3]])
    } else {
        None
    };
    Ok(Some(Header {
        fin: b0 & 0x80 != 0,
        opcode: b0 & 0x0F,
        len,
        mask,
        size,
    }))
}

/// Parses one frame at the start of `buf`, or `None` when it is incomplete.
fn parse_frame(buf: &[u8]) -> Result<Option<Frame>, ProtocolError> {
    let Some(header) = parse_header(buf)? else {
        return Ok(None);
    };
    if header.len > MAX_MESSAGE_BYTES {
        return Err(ProtocolError::TooLarge);
    }
    let len = usize::try_from(header.len).map_err(|_| ProtocolError::TooLarge)?;
    let end = header.size + len;
    let Some(body) = buf.get(header.size..end) else {
        return Ok(None);
    };
    let payload = match header.mask {
        Some(key) => body
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ key[i % 4])
            .collect(),
        None => body.to_vec(),
    };
    Ok(Some(Frame {
        fin: header.fin,
        opcode: header.opcode,
        payload,
        used: end,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_key_matches_the_rfc_example() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn handshake_is_checked_against_the_key() {
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        let good = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\
                    Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n";
        assert!(handshake_accepted(good, key));
        assert!(!handshake_accepted(good, "AAAAAAAAAAAAAAAAAAAAAA=="));
        let refused = good.replacen("101", "403", 1);
        assert!(!handshake_accepted(&refused, key));
    }

    #[test]
    fn client_key_is_base64_of_sixteen_bytes() {
        assert_eq!(client_key([0; 16]), "AAAAAAAAAAAAAAAAAAAAAA==");
    }

    #[test]
    fn masked_client_frame_matches_the_rfc_example() {
        let frame = encode_frame(0x1, b"Hello", [0x37, 0xfa, 0x21, 0x3d]);
        assert_eq!(
            frame,
            [
                0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58
            ]
        );
    }

    #[test]
    fn unmasked_server_frame_decodes() {
        let mut reader = Reader::default();
        reader.push(&[0x81, 0x05, b'H', b'e', b'l', b'l', b'o']);
        assert_eq!(
            reader.next_message(),
            Ok(Some(Message::Text("Hello".to_owned())))
        );
        assert_eq!(reader.next_message(), Ok(None));
    }

    #[test]
    fn masked_frame_decodes_to_the_rfc_text() {
        let mut reader = Reader::default();
        reader.push(&[
            0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58,
        ]);
        assert_eq!(
            reader.next_message(),
            Ok(Some(Message::Text("Hello".to_owned())))
        );
    }

    #[test]
    fn sixteen_bit_length_frames_decode() {
        let body = "x".repeat(300);
        let mut wire = vec![0x81, 126, 0x01, 0x2C];
        wire.extend_from_slice(body.as_bytes());
        let mut reader = Reader::default();
        reader.push(&wire);
        assert_eq!(reader.next_message(), Ok(Some(Message::Text(body))));
    }

    #[test]
    fn fragments_join_and_bytes_may_arrive_one_at_a_time() {
        let mut wire = vec![0x01, 0x03, b'H', b'e', b'l'];
        wire.extend_from_slice(&[0x80, 0x02, b'l', b'o']);
        let mut reader = Reader::default();
        let mut message = None;
        for byte in wire {
            reader.push(&[byte]);
            if let Some(m) = reader.next_message().unwrap() {
                message = Some(m);
            }
        }
        assert_eq!(message, Some(Message::Text("Hello".to_owned())));
    }

    #[test]
    fn control_frames_are_reported_and_invalid_ones_rejected() {
        let mut reader = Reader::default();
        reader.push(&[0x89, 0x02, b'o', b'k', 0x88, 0x00]);
        assert_eq!(
            reader.next_message(),
            Ok(Some(Message::Ping(b"ok".to_vec())))
        );
        assert_eq!(reader.next_message(), Ok(Some(Message::Close)));

        let mut bad = Reader::default();
        bad.push(&[0x09, 0x00]);
        assert_eq!(bad.next_message(), Err(ProtocolError::BadControlFrame));
        let mut reserved = Reader::default();
        reserved.push(&[0xC1, 0x00]);
        assert_eq!(reserved.next_message(), Err(ProtocolError::Unsupported));
        let mut orphan = Reader::default();
        orphan.push(&[0x80, 0x00]);
        assert_eq!(orphan.next_message(), Err(ProtocolError::BadSequence));
    }

    #[test]
    fn invalid_utf8_text_is_rejected() {
        let mut reader = Reader::default();
        reader.push(&[0x81, 0x01, 0xFF]);
        assert_eq!(reader.next_message(), Err(ProtocolError::BadUtf8));
    }
}
