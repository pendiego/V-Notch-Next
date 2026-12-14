//! Logitech wireless devices behind Unifying, Lightspeed and Bolt receivers, read over HID++.
//!
//! Written from the protocol note `docs/wireless-protocols/logitech.md` and its sources `L1`..`L5` in
//! `docs/wireless-protocol-sources.md` (Logitech's published HID++ 2.0 and 1.0 documents, plus the permissive
//! implementations listed there). Read-only: receiver register reads, `IRoot` pings and feature lookups, battery
//! and name queries; nothing here writes a register or a setting. Directly connected (Bluetooth LE / cable)
//! devices are not handled: Bluetooth is listed by `bluetooth_feed`, and the note has no hardware-verified path
//! for cabled ones.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use super::hid_io::{self, HidHandle, HidInfo};
use super::{Claimed, DeviceStatus};

const VENDOR: u16 = 0x046D;
const BOLT: u16 = 0xC548;
/// Receiver product ids from the note, section 2.1.
const RECEIVERS: [u16; 14] = [
    0xC52B, 0xC532, 0xC534, 0xC537, 0xC51A, 0xC53E, 0xC539, 0xC53A, 0xC53D, 0xC53F, 0xC541, 0xC547,
    0xC54D, BOLT,
];
const VENDOR_PAGE: u16 = 0xFF00;
const SHORT_USAGE: u16 = 0x0001;
const LONG_USAGE: u16 = 0x0002;
/// Software id (low nibble of byte 3) used for every request.
const SW: u8 = 0x0A;
const SLOTS: u8 = 6;
const GRACE_SEC: u32 = 1800;
const RECEIVER_TIMEOUT: Duration = Duration::from_millis(750);
const DEVICE_TIMEOUT: Duration = Duration::from_millis(1500);

const ID_BATTERY_UNIFIED: u16 = 0x1004;
const ID_BATTERY_LEVEL: u16 = 0x1000;
const ID_BATTERY_VOLTAGE: u16 = 0x1001;
const ID_ADC: u16 = 0x1F20;
const ID_NAME: u16 = 0x0005;

// ---- pure protocol parts -------------------------------------------------------------------------------

/// Short (7 byte) request frame: report id, device index, byte 2, byte 3 and three parameter bytes.
fn short(dev: u8, b2: u8, b3: u8, params: [u8; 3]) -> [u8; 7] {
    let [p0, p1, p2] = params;
    [0x10, dev, b2, b3, p0, p1, p2]
}

/// HID++ 2.0 request to `feature_index`, function `func` (0..=15).
fn request20(dev: u8, feature_index: u8, func: u8, params: [u8; 3]) -> [u8; 7] {
    short(dev, feature_index, (func << 4) | SW, params)
}

/// HID++ 1.0 register read (`0x81`, short reply) or long register read (`0x83`, long reply).
fn register_read(dev: u8, long: bool, reg: u8, params: [u8; 3]) -> [u8; 7] {
    short(dev, if long { 0x83 } else { 0x81 }, reg, params)
}

/// What a received frame means for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Reply {
    /// The answering frame, whole.
    Data(Vec<u8>),
    /// HID++ 1.0 or 2.0 error code.
    Error(u8),
}

/// Byte at `i`, 0 past the end.
fn at(frame: &[u8], i: usize) -> u8 {
    frame.get(i).copied().unwrap_or(0)
}

/// The bytes after the 4-byte frame header.
fn params(frame: &[u8]) -> &[u8] {
    frame.get(4..).unwrap_or(&[])
}

/// Decides whether `frame` answers `req`: same device index and the request's bytes 2 and 3 echoed (plus the
/// register number for long register reads), or an error frame (`0x8F` or `0xFF` in byte 2) echoing them.
/// Anything else, such as pushed notifications or other software's replies, is `None`.
fn parse_reply(req: [u8; 7], frame: &[u8]) -> Option<Reply> {
    if !matches!(at(frame, 0), 0x10 | 0x11) || at(frame, 1) != req[1] {
        return None;
    }
    if matches!(at(frame, 2), 0x8F | 0xFF) && at(frame, 3) == req[2] && at(frame, 4) == req[3] {
        return Some(Reply::Error(at(frame, 5)));
    }
    let echoed = at(frame, 2) == req[2]
        && at(frame, 3) == req[3]
        && (req[2] != 0x83 || at(frame, 4) == req[4]);
    echoed.then(|| Reply::Data(frame.to_vec()))
}

/// Charge result of one battery read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Level {
    percent: Option<u8>,
    charging: bool,
}

/// 0x1000 / 0x1004 charging status values that mean "taking charge".
fn is_charging(code: u8) -> bool {
    matches!(code, 1 | 2 | 4)
}

/// Representative percent of a coarse level bit set (0x1004 level enum).
fn level_band(level: u8) -> Option<u8> {
    match level {
        l if l & 0x08 != 0 => Some(90),
        l if l & 0x04 != 0 => Some(50),
        l if l & 0x02 != 0 => Some(20),
        l if l & 0x01 != 0 => Some(5),
        _ => None,
    }
}

/// 0x1004: capabilities (function 0) and status (function 1) parameters.
fn decode_unified(caps: &[u8], status: &[u8]) -> Level {
    let charging = is_charging(at(status, 2));
    let percent = if at(caps, 1) & 0x02 != 0 {
        let v = at(status, 0);
        (v != 0 || !charging).then_some(v.min(100))
    } else {
        level_band(at(status, 1))
    };
    Level { percent, charging }
}

/// 0x1000: function 0 parameters. `None` for an invalid status.
fn decode_level_status(status: &[u8]) -> Option<Level> {
    let code = at(status, 2);
    if code >= 8 {
        return None;
    }
    let v = at(status, 0);
    let percent = match (v, code) {
        (0, 0) => Some(0),
        (0, 3) => Some(100),
        (0, _) => None,
        (v, _) => Some(v.min(100)),
    };
    Some(Level {
        percent,
        charging: is_charging(code),
    })
}

/// Discharge curve of a single Li-Po cell as `(millivolt, percent)`, ascending; the 5 % rows of Logitech's table.
const CURVE: [(u16, u8); 22] = [
    (3500, 0),
    (3537, 1),
    (3646, 5),
    (3671, 10),
    (3697, 15),
    (3717, 20),
    (3734, 25),
    (3751, 30),
    (3764, 35),
    (3778, 40),
    (3793, 45),
    (3811, 50),
    (3833, 55),
    (3859, 60),
    (3890, 65),
    (3922, 70),
    (3955, 75),
    (3989, 80),
    (4027, 85),
    (4067, 90),
    (4113, 95),
    (4186, 100),
];

/// Percent for a cell voltage, linear between [`CURVE`] rows.
fn voltage_percent(mv: u16) -> u8 {
    let mut prev = (3500u16, 0u8);
    for &(row_mv, row_pct) in &CURVE {
        if mv <= row_mv {
            let span = u32::from(row_mv.saturating_sub(prev.0)).max(1);
            let gain = u32::from(row_pct - prev.1) * u32::from(mv.saturating_sub(prev.0)) / span;
            return u8::try_from(u32::from(prev.1) + gain).unwrap_or(100);
        }
        prev = (row_mv, row_pct);
    }
    100
}

/// 0x1001: function 0 parameters. Charging only when external power is present and the status field says so.
fn decode_voltage(status: &[u8]) -> Level {
    let mv = u16::from_be_bytes([at(status, 0), at(status, 1)]);
    let flags = at(status, 2);
    Level {
        percent: Some(voltage_percent(mv)),
        charging: flags & 0x80 != 0 && flags.trailing_zeros() >= 3,
    }
}

/// 0x1F20: function 0 parameters. `None` while the headset is not linked.
fn decode_adc(status: &[u8]) -> Option<Level> {
    let flags = at(status, 2);
    if flags & 0x01 == 0 {
        return None;
    }
    let mv = u16::from_be_bytes([at(status, 0), at(status, 1)]);
    Some(Level {
        percent: Some(if flags & 0x04 != 0 {
            100
        } else {
            voltage_percent(mv)
        }),
        charging: flags & 0x02 != 0,
    })
}

/// HID++ 1.0 register 0x07 parameters (level step and charge state).
fn decode_reg07(data: &[u8]) -> Level {
    let percent = match at(data, 0) {
        1 | 2 => Some(5),
        3 | 4 => Some(20),
        5 | 6 => Some(50),
        7 => Some(100),
        _ => None,
    };
    Level {
        percent,
        charging: matches!(at(data, 1), 0x21 | 0x24..=0x26),
    }
}

/// HID++ 1.0 register 0x0D (mileage) parameters.
fn decode_reg0d(data: &[u8]) -> Level {
    let pct = at(data, 0) & 0x7F;
    Level {
        percent: (pct != 0x7F).then_some(pct.min(100)),
        charging: at(data, 2) >> 6 == 1,
    }
}

/// Text of a name reply: `len` bytes starting at `start`, cut at the first NUL.
fn name_text(frame: &[u8], start: usize, len: usize) -> String {
    let bytes = frame.get(start..).unwrap_or(&[]);
    let bytes = bytes.get(..len).unwrap_or(bytes);
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(bytes.get(..end).unwrap_or(&[])).into_owned()
}

/// Marketing names read "Signature M650" on the device; show the maker too.
fn display_name(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        "Logitech device".into()
    } else if name.to_ascii_lowercase().starts_with("logi") {
        name.into()
    } else {
        format!("Logitech {name}")
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Identity of the USB interface behind a collection path: the hardware id without its `&colNN` suffix plus the
/// parent instance id. The per-collection instance suffix that follows differs between collections.
fn base_path(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    let mut parts = lower.split('#').skip(1);
    let hardware = parts.next().unwrap_or("");
    let hardware = hardware.split("&col").next().unwrap_or(hardware);
    let instance = parts.next().unwrap_or("");
    let parent: Vec<&str> = instance.split('&').take(2).collect();
    format!("{hardware}#{}", parent.join("&"))
}

// ---- IO ------------------------------------------------------------------------------------------------

/// The short and long HID++ collections of one receiver.
struct Link {
    short: HidHandle,
    long: HidHandle,
}

impl Link {
    /// Sends `req` on the short collection and waits for the frame that answers it, reading both collections.
    fn call_once(&mut self, req: [u8; 7], timeout: Duration) -> Option<Reply> {
        self.short.drain();
        self.long.drain();
        if !self.short.write(&req, Duration::from_millis(500)) {
            return None;
        }
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            for h in [&mut self.long, &mut self.short] {
                if let Some(reply) = h
                    .read(Duration::from_millis(15))
                    .and_then(|f| parse_reply(req, &f))
                {
                    return Some(reply);
                }
            }
        }
        None
    }

    /// `call_once`, tried twice when nothing answers.
    fn call(&mut self, req: [u8; 7], timeout: Duration) -> Option<Reply> {
        self.call_once(req, timeout)
            .or_else(|| self.call_once(req, timeout))
    }

    /// Whole answering frame of a request, `None` on error or silence.
    fn data(&mut self, req: [u8; 7]) -> Option<Vec<u8>> {
        match self.call(req, RECEIVER_TIMEOUT)? {
            Reply::Data(f) => Some(f),
            Reply::Error(_) => None,
        }
    }

    /// Resolves a feature id to its index on device `dev`; `None` when the device lacks it.
    fn feature(&mut self, dev: u8, id: u16) -> Option<u8> {
        let [hi, lo] = id.to_be_bytes();
        let f = self.data(request20(dev, 0, 0, [hi, lo, 0]))?;
        Some(at(&f, 4)).filter(|&i| i != 0)
    }

    /// Parameters of the answer to function `func` of the feature at `index`.
    fn function(&mut self, req: [u8; 7]) -> Option<Vec<u8>> {
        let f = self.data(req)?;
        Some(params(&f).to_vec())
    }

    /// Full device name through feature 0x0005.
    fn device_name(&mut self, dev: u8) -> Option<String> {
        let index = self.feature(dev, ID_NAME)?;
        let total = usize::from(at(&self.function(request20(dev, index, 0, [0; 3]))?, 0));
        let mut name = String::new();
        while name.len() < total {
            let chunk = self.function(request20(
                dev,
                index,
                1,
                [u8::try_from(name.len()).ok()?, 0, 0],
            ))?;
            let take = (total - name.len()).min(chunk.len());
            let text = name_text(&chunk, 0, take);
            if text.is_empty() {
                break;
            }
            name.push_str(&text);
            if text.len() < take {
                break;
            }
        }
        (!name.is_empty()).then_some(name)
    }

    /// Battery through the first of the four 2.0 features the device has. `None` when the device is not
    /// answering (error reply or silence) or reports itself unavailable.
    fn battery20(&mut self, dev: u8) -> Option<Level> {
        if let Some(i) = self.feature(dev, ID_BATTERY_UNIFIED) {
            let caps = self.function(request20(dev, i, 0, [0; 3]))?;
            let status = self.function(request20(dev, i, 1, [0; 3]))?;
            return Some(decode_unified(&caps, &status));
        }
        if let Some(i) = self.feature(dev, ID_BATTERY_LEVEL) {
            return decode_level_status(&self.function(request20(dev, i, 0, [0; 3]))?);
        }
        if let Some(i) = self.feature(dev, ID_BATTERY_VOLTAGE) {
            return Some(decode_voltage(
                &self.function(request20(dev, i, 0, [0; 3]))?,
            ));
        }
        let i = self.feature(dev, ID_ADC)?;
        decode_adc(&self.function(request20(dev, i, 0, [0; 3]))?)
    }

    /// Battery of an old HID++ 1.0 device: register 0x07, else 0x0D.
    fn battery10(&mut self, slot: u8) -> Option<Level> {
        if let Some(f) = self.data(register_read(slot, false, 0x07, [0; 3])) {
            return Some(decode_reg07(params(&f)));
        }
        let f = self.data(register_read(slot, false, 0x0D, [0; 3]))?;
        Some(decode_reg0d(params(&f)))
    }

    /// Name the receiver itself stores for `slot`, readable while the device sleeps.
    fn receiver_name(&mut self, bolt: bool, slot: u8) -> Option<String> {
        let (reg, p, start, len_at) = if bolt {
            (0x60 + slot, [1, 0, 0], 7, 6)
        } else {
            (0x40 + slot - 1, [0; 3], 6, 5)
        };
        let f = self.data(register_read(0xFF, true, 0xB5, [reg, p[0], p[1]]))?;
        Some(name_text(&f, start, usize::from(at(&f, len_at)))).filter(|n| !n.is_empty())
    }
}

/// Result of probing one slot.
struct Slot {
    /// `None`: the device did not answer (asleep, off or out of range).
    level: Option<Level>,
    /// Name from the device itself.
    name: Option<String>,
}

fn read_slot(link: &mut Link, slot: u8) -> Slot {
    let asleep = Slot {
        level: None,
        name: None,
    };
    // The echo byte tells our reply from a stale one.
    let echo = u8::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() & 0xFF),
    )
    .unwrap_or(0);
    let ping = request20(slot, 0, 1, [0, 0, echo]);
    match link.call(ping, DEVICE_TIMEOUT) {
        Some(Reply::Data(f)) if at(&f, 6) == echo => Slot {
            level: link.battery20(slot),
            name: link.device_name(slot),
        },
        // Device without HID++ 2.0.
        Some(Reply::Error(0x01)) => Slot {
            level: link.battery10(slot),
            name: None,
        },
        _ => asleep,
    }
}

fn open_link(long: &HidInfo, all: &[HidInfo]) -> Option<Link> {
    let base = base_path(&long.path);
    let short = all.iter().find(|i| {
        i.vendor_id == VENDOR
            && i.product_id == long.product_id
            && i.usage_page == VENDOR_PAGE
            && i.usage == SHORT_USAGE
            && base_path(&i.path) == base
    })?;
    Some(Link {
        short: HidHandle::open(short)?,
        long: HidHandle::open(long)?,
    })
}

/// One paired slot as a status; `None` when the slot is empty.
fn read_paired(link: &mut Link, pid: u16, slot: u8) -> Option<DeviceStatus> {
    let bolt = pid == BOLT;
    let info_reg = if bolt { 0x50 + slot } else { 0x20 + slot - 1 };
    let info = link.data(register_read(0xFF, true, 0xB5, [info_reg, 0, 0]))?;
    let key = if bolt {
        format!("logi:{}", hex(info.get(8..12)?))
    } else {
        // shortcut: two receivers of one product share keys, split by receiver serial if that happens.
        format!("logi:{pid:04x}-{slot}")
    };
    let read = read_slot(link, slot);
    let name = read
        .name
        .or_else(|| link.receiver_name(bolt, slot))
        .map_or_else(|| display_name(""), |n| display_name(&n));
    let level = read.level;
    Some(DeviceStatus {
        key,
        name,
        percent: level.and_then(|l| l.percent),
        charging: level.is_some_and(|l| l.charging),
        asleep: level.is_none(),
        grace_sec: GRACE_SEC,
        ..DeviceStatus::default()
    })
}

fn read_receiver(link: &mut Link, pid: u16) -> Vec<DeviceStatus> {
    (1..=SLOTS)
        .filter_map(|slot| read_paired(link, pid, slot))
        .collect()
}

/// Devices found behind the Logitech receivers.
#[must_use]
pub fn poll(claimed: &mut Claimed) -> Vec<DeviceStatus> {
    let all = hid_io::enumerate();
    let mut out = Vec::new();
    let mut done = Vec::new();
    for long in all.iter().filter(|i| {
        i.vendor_id == VENDOR
            && RECEIVERS.contains(&i.product_id)
            && i.usage_page == VENDOR_PAGE
            && i.usage == LONG_USAGE
    }) {
        claimed.insert((VENDOR, long.product_id));
        let base = base_path(&long.path);
        if done.contains(&base) {
            continue;
        }
        done.push(base);
        if let Some(mut link) = open_link(long, &all) {
            out.extend(read_receiver(&mut link, long.product_id));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 20 byte long frame from a hex prefix.
    fn long(prefix: &[u8]) -> Vec<u8> {
        let mut v = prefix.to_vec();
        v.resize(20, 0);
        v
    }

    #[test]
    fn ping_reply_matches_and_echoes() {
        let req = request20(2, 0, 1, [0, 0, 0xAA]);
        let f = long(&[0x11, 0x02, 0x00, 0x1A, 0x02, 0x00, 0xAA]);
        assert_eq!(parse_reply(req, &f), Some(Reply::Data(f.clone())));
    }

    #[test]
    fn receiver_errors_are_codes() {
        let req = request20(8, 0, 1, [0, 0, 0xAA]);
        let unknown = [0x10, 0x08, 0x8F, 0x00, 0x1A, 0x08, 0x00];
        assert_eq!(parse_reply(req, &unknown), Some(Reply::Error(8)));
        let req = request20(1, 0, 1, [0, 0, 0xAA]);
        let resource = [0x10, 0x01, 0x8F, 0x00, 0x1A, 0x09, 0x00];
        assert_eq!(parse_reply(req, &resource), Some(Reply::Error(9)));
        let two = long(&[0x11, 0x01, 0xFF, 0x00, 0x1A, 0x05]);
        assert_eq!(parse_reply(req, &two), Some(Reply::Error(5)));
    }

    #[test]
    fn unrelated_frames_are_ignored() {
        let req = request20(1, 0, 1, [0, 0, 0xAA]);
        // Notification (sw id 0), other device, other software id, wrong report id, truncated.
        assert_eq!(
            parse_reply(req, &[0x10, 0x01, 0x41, 0x04, 0x10, 0x1B, 0x40]),
            None
        );
        assert_eq!(
            parse_reply(req, &long(&[0x11, 0x02, 0x00, 0x1A, 0x04])),
            None
        );
        assert_eq!(
            parse_reply(req, &long(&[0x11, 0x01, 0x00, 0x1B, 0x04])),
            None
        );
        assert_eq!(
            parse_reply(req, &long(&[0x20, 0x01, 0x00, 0x1A, 0x04])),
            None
        );
        assert_eq!(parse_reply(req, &[0x11]), None);
    }

    #[test]
    fn long_register_reply_needs_the_sub_register() {
        let req = register_read(0xFF, true, 0xB5, [0x51, 0, 0]);
        assert!(parse_reply(req, &long(&[0x11, 0xFF, 0x83, 0xB5, 0x51, 0x02])).is_some());
        assert_eq!(
            parse_reply(req, &long(&[0x11, 0xFF, 0x83, 0xB5, 0x52, 0x02])),
            None
        );
        let err = [0x10, 0xFF, 0x8F, 0x83, 0xB5, 0x02, 0x00];
        assert_eq!(parse_reply(req, &err), Some(Reply::Error(2)));
    }

    #[test]
    fn unified_battery_vectors() {
        let soc = [0x0F, 0x02];
        assert_eq!(
            decode_unified(&soc, &[0x2D, 0x04, 0x00]),
            Level {
                percent: Some(45),
                charging: false
            }
        );
        // Level enum is not a function of the percentage: 75 % reported as "full".
        assert_eq!(decode_unified(&soc, &[0x4B, 0x08, 0x00]).percent, Some(75));
        assert_eq!(decode_unified(&soc, &[0x45, 0x04, 0x00]).percent, Some(69));
        // 0 while charging is unknown; without a gauge the level band is used.
        assert_eq!(decode_unified(&soc, &[0x00, 0x04, 0x01]).percent, None);
        let coarse = [0x0F, 0x00];
        assert_eq!(
            decode_unified(&coarse, &[0x00, 0x02, 0x01]).percent,
            Some(20)
        );
        assert!(decode_unified(&coarse, &[0x00, 0x02, 0x01]).charging);
    }

    #[test]
    fn level_status_vectors() {
        assert_eq!(
            decode_level_status(&[0x5A, 0x32, 0x00]),
            Some(Level {
                percent: Some(90),
                charging: false
            })
        );
        assert_eq!(
            decode_level_status(&[0x32, 0x14, 0x00]).and_then(|l| l.percent),
            Some(50)
        );
        assert_eq!(
            decode_level_status(&[0x00, 0x00, 0x01]).and_then(|l| l.percent),
            None
        );
        assert_eq!(
            decode_level_status(&[0x00, 0x00, 0x03]).and_then(|l| l.percent),
            Some(100)
        );
        assert_eq!(decode_level_status(&[0x50, 0x00, 0x09]), None);
    }

    #[test]
    fn voltage_vector_and_clamps() {
        // 4088 mV: between the 90 % (4067) and 95 % (4113) rows.
        let l = decode_voltage(&[0x0F, 0xF8, 0x00]);
        assert_eq!(
            l,
            Level {
                percent: Some(92),
                charging: false
            }
        );
        assert_eq!(voltage_percent(3000), 0);
        assert_eq!(voltage_percent(4300), 100);
        assert_eq!(voltage_percent(3811), 50);
        assert!(decode_voltage(&[0x10, 0x00, 0x80]).charging);
        assert!(!decode_voltage(&[0x10, 0x00, 0x81]).charging);
    }

    #[test]
    fn headset_needs_a_link() {
        assert_eq!(decode_adc(&[0x0F, 0xA0, 0x00]), None);
        assert_eq!(
            decode_adc(&[0x0F, 0xA0, 0x03]).map(|l| l.charging),
            Some(true)
        );
        assert_eq!(
            decode_adc(&[0x0F, 0xA0, 0x07]).and_then(|l| l.percent),
            Some(100)
        );
    }

    #[test]
    fn legacy_registers() {
        assert_eq!(decode_reg07(&[0x07, 0x00, 0x03]).percent, Some(100));
        assert!(decode_reg07(&[0x03, 0x21, 0x00]).charging);
        assert_eq!(decode_reg0d(&[0x7F, 0x00, 0x00]).percent, None);
        assert_eq!(
            decode_reg0d(&[0x37, 0x00, 0x40]),
            Level {
                percent: Some(55),
                charging: true
            }
        );
    }

    #[test]
    fn names() {
        let f = long(&[
            0x11, 0xFF, 0x83, 0xB5, 0x61, 0x01, 0x03, b'M', b'6', b'5', b'0',
        ]);
        assert_eq!(name_text(&f, 7, 3), "M65");
        assert_eq!(display_name("Signature M650"), "Logitech Signature M650");
        assert_eq!(display_name("Logitech G305"), "Logitech G305");
        assert_eq!(display_name(""), "Logitech device");
    }

    #[test]
    fn collections_of_one_interface_share_a_base_path() {
        let a = r"\\?\HID#VID_046D&PID_C548&MI_02&Col01#9&3936687&0&0000#{guid}";
        let b = r"\\?\HID#VID_046D&PID_C548&MI_02&Col02#9&3936687&0&0001#{guid}";
        assert_eq!(base_path(a), base_path(b));
        assert_ne!(base_path(a), base_path(&b.replace("MI_02", "MI_01")));
    }

    #[test]
    #[ignore = "needs the receiver"]
    #[allow(
        clippy::print_stdout,
        reason = "prints what the receiver returned for a manual check"
    )]
    fn hardware_poll() {
        let mut claimed = Claimed::new();
        for d in poll(&mut claimed) {
            println!("{d:?}");
        }
        println!("claimed {claimed:x?}");
    }
}
