//! AULA / MCHOSE 2.4 GHz receiver keyboards (`3554:FA09`).
//!
//! Written from `docs/wireless-protocols/aula.md` (sources S1, S2, S4, S5 of `docs/wireless-protocol-sources.md`).
//! The receiver's vendor collection `0xFF02/0x0002` takes one 20-byte output report asking for the battery and
//! answers with a 20-byte input report; unrelated pushed frames are skipped. Read-only: the only command sent is
//! the battery query. The mouse receiver `248D:5B5F` of the note (section 10.1) is not implemented: it needs
//! `SetFeature`, which the HID layer does not offer.

use std::time::{Duration, Instant};

use super::hid_io::{self, HidHandle, HidInfo};
use super::{Claimed, DeviceStatus};

const VENDOR: u16 = 0x3554;
const PRODUCT: u16 = 0xFA09;
const USAGE_PAGE: u16 = 0xFF02;
const USAGE: u16 = 0x0002;
const FRAME_LEN: usize = 20;
const REPORT_ID: u8 = 0x13;
const CMD_BATTERY: u8 = 0x4A;
/// The keyboard dozes for long stretches: keep the last value this long.
const GRACE_SEC: u32 = 1800;
/// A dozing keyboard answers late and unevenly: on the receiver here the first reply came after 1.2 to 5 s of
/// repeated requests, and a single request or a 2.5 s wait often got none.
const ASK_TIMEOUT: Duration = Duration::from_millis(7000);
const SEND_EVERY: Duration = Duration::from_millis(700);
/// Reads are issued in short slices: one long pending read was seen missing a reply that slices caught.
const POLL_SLICE: Duration = Duration::from_millis(50);
const WRITE_TIMEOUT: Duration = Duration::from_millis(500);

/// What a battery reply says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// Running on battery at this level.
    Battery(u8),
    /// Cable plugged in: the reported level is pinned to 100 and says nothing.
    Cable,
    /// A valid reply carrying no usable value.
    Unusable,
}

/// Sum of the first 19 bytes, the checksum of byte 19.
fn checksum(frame: &[u8; FRAME_LEN]) -> u8 {
    frame
        .iter()
        .take(FRAME_LEN - 1)
        .fold(0u8, |sum, b| sum.wrapping_add(*b))
}

/// The battery request: command `0x4A`, bytes 2..3 `00 00`.
fn request() -> [u8; FRAME_LEN] {
    let mut frame = [0u8; FRAME_LEN];
    frame[0] = REPORT_ID;
    frame[1] = CMD_BATTERY;
    frame[FRAME_LEN - 1] = checksum(&frame);
    frame
}

/// Decodes `frame` when it is the battery reply; `None` for anything else (echo, other command, bad checksum).
fn parse_reply(frame: &[u8]) -> Option<Reading> {
    let frame: &[u8; FRAME_LEN] = frame.get(..FRAME_LEN)?.try_into().ok()?;
    if frame[0] != REPORT_ID
        || frame[1] & 0x7F != CMD_BATTERY
        || frame[FRAME_LEN - 1] != checksum(frame)
        || frame[4] != 0x02
    {
        return None;
    }
    let level = frame[5];
    Some(match (frame[6], (1..=100).contains(&level)) {
        (0x01, true) => Reading::Battery(level),
        (s, true) if s & 0xF0 == 0x10 => Reading::Cable,
        _ => Reading::Unusable,
    })
}

/// Result of asking one receiver.
enum Answer {
    /// Could not write: another program holds the collection.
    Busy,
    /// No reply to any attempt.
    Silent,
    Reply(Reading),
}

/// Asks the keyboard, repeating the request until it answers or `ASK_TIMEOUT` passes.
fn ask(hid: &mut HidHandle) -> Answer {
    let req = request();
    let start = Instant::now();
    let mut next_send = Duration::ZERO;
    while start.elapsed() < ASK_TIMEOUT {
        if start.elapsed() >= next_send {
            if !hid.write(&req, WRITE_TIMEOUT) {
                return Answer::Busy;
            }
            next_send += SEND_EVERY;
        }
        if let Some(frame) = hid.read(POLL_SLICE)
            && let Some(reading) = parse_reply(&frame)
        {
            return Answer::Reply(reading);
        }
    }
    Answer::Silent
}

fn is_battery_collection(i: &HidInfo) -> bool {
    i.vendor_id == VENDOR
        && i.product_id == PRODUCT
        && i.usage_page == USAGE_PAGE
        && i.usage == USAGE
        && usize::from(i.input_len) == FRAME_LEN
        && usize::from(i.output_len) == FRAME_LEN
}

fn status(percent: Option<u8>) -> DeviceStatus {
    DeviceStatus {
        key: format!("aula:{VENDOR:04X}:{PRODUCT:04X}"),
        name: "AULA wireless keyboard".to_owned(),
        percent,
        charging: false,
        asleep: false,
        connected: true,
        grace_sec: GRACE_SEC,
    }
}

fn to_status(answer: &Answer) -> Option<DeviceStatus> {
    Some(match answer {
        Answer::Busy => return None,
        Answer::Silent => DeviceStatus {
            asleep: true,
            ..status(None)
        },
        Answer::Reply(Reading::Battery(p)) => status(Some(*p)),
        Answer::Reply(Reading::Cable) => DeviceStatus {
            charging: true,
            ..status(None)
        },
        Answer::Reply(Reading::Unusable) => status(None),
    })
}

/// Devices found behind the AULA receivers.
#[must_use]
pub fn poll(claimed: &mut Claimed) -> Vec<DeviceStatus> {
    // One request per receiver per poll: a second collection of the same id is not asked again.
    let Some(info) = hid_io::enumerate().into_iter().find(is_battery_collection) else {
        return Vec::new();
    };
    let Some(mut hid) = HidHandle::open(&info) else {
        return Vec::new();
    };
    let Some(status) = to_status(&ask(&mut hid)) else {
        return Vec::new();
    };
    claimed.insert((VENDOR, PRODUCT));
    vec![status]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 20-byte frame from the given leading bytes with the right checksum.
    fn frame(head: &[u8]) -> Vec<u8> {
        let mut f = [0u8; FRAME_LEN];
        f[..head.len()].copy_from_slice(head);
        f[FRAME_LEN - 1] = checksum(&f);
        f.to_vec()
    }

    #[test]
    fn request_matches_note() {
        assert_eq!(request()[..2], [0x13, 0x4A]);
        assert_eq!(request()[19], 0x5D);
    }

    #[test]
    fn battery_replies() {
        let t2 = frame(&[0x13, 0x4A, 1, 0, 2, 0x64, 1]);
        assert_eq!(t2[19], 0xC5);
        assert_eq!(parse_reply(&t2), Some(Reading::Battery(100)));
        assert_eq!(
            parse_reply(&frame(&[0x13, 0x4A, 1, 0, 2, 0x61, 1])),
            Some(Reading::Battery(97))
        );
        assert_eq!(
            parse_reply(&frame(&[0x13, 0x4A, 1, 0, 2, 0x37, 1])),
            Some(Reading::Battery(55))
        );
        assert_eq!(
            parse_reply(&frame(&[0x13, 0xCA, 1, 0, 2, 0x61, 1])),
            Some(Reading::Battery(97))
        );
    }

    #[test]
    fn cable_has_no_level() {
        let t4 = frame(&[0x13, 0x4A, 1, 0, 2, 0x64, 0x10]);
        assert_eq!(t4[19], 0xD4);
        assert_eq!(parse_reply(&t4), Some(Reading::Cable));
    }

    #[test]
    fn rejects_other_frames() {
        // pushed status frame
        assert_eq!(
            parse_reply(&frame(&[0x13, 0x0A, 1, 0, 4, 5, 0x64, 1])),
            None
        );
        // echo of the request
        assert_eq!(parse_reply(&request()), None);
        assert_eq!(parse_reply(&frame(&[0x13, 0x4A, 1, 0])), None);
        // bad checksum
        let mut bad = frame(&[0x13, 0x4A, 1, 0, 2, 0x64, 1]);
        bad[19] = 0xC4;
        assert_eq!(parse_reply(&bad), None);
        // too short
        assert_eq!(parse_reply(&bad[..10]), None);
    }

    #[test]
    fn unusable_values() {
        assert_eq!(
            parse_reply(&frame(&[0x13, 0x4A, 1, 0, 2, 0, 1])),
            Some(Reading::Unusable)
        );
        assert_eq!(
            parse_reply(&frame(&[0x13, 0x4A, 1, 0, 2, 101, 1])),
            Some(Reading::Unusable)
        );
        assert_eq!(
            parse_reply(&frame(&[0x13, 0x4A, 1, 0, 2, 0x61, 2])),
            Some(Reading::Unusable)
        );
    }

    #[test]
    fn statuses() {
        assert_eq!(to_status(&Answer::Busy), None);
        let silent = to_status(&Answer::Silent).expect("silent keyboard is reported");
        assert!(silent.asleep && silent.percent.is_none());
        let cable = to_status(&Answer::Reply(Reading::Cable)).expect("cable reading");
        assert!(cable.charging && cable.percent.is_none());
        let ok = to_status(&Answer::Reply(Reading::Battery(97))).expect("battery reading");
        assert_eq!(ok.percent, Some(97));
        assert_eq!(ok.key, "aula:3554:FA09");
    }

    #[test]
    #[ignore = "needs the receiver"]
    #[allow(
        clippy::print_stdout,
        reason = "prints what the receiver returned for a manual check"
    )]
    fn live_receiver() {
        let mut claimed = Claimed::new();
        println!("{:?} claimed={claimed:?}", poll(&mut claimed));
    }
}
