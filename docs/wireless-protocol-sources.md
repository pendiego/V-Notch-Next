
## aula

Date accessed: 2026-12-13 (all rows). Note: `docs/wireless-protocols/aula.md`.

| Id | Source URL | License (verified on repo page) | What was used |
|---|---|---|---|
| S1 | https://github.com/PyFlat/Device-Battery-Info (`src/DeviceBatteryInfo/Sources/Aula/AulaProtocol.cs`; PR https://github.com/PyFlat/Device-Battery-Info/pull/6) | MIT | Collection 0xFF02/0x0002, report 0x13, 20 bytes, command 0x4A, byte-sum checksum, reply match rule (mask 0x7F), level byte 5 (1..100), state byte 6 (0x01 battery / 0x10 cable, level pinned 100), captured frames, wired mode not answering |
| S2 | https://github.com/ushineko/sanshoku (`specs/013-aula-f75.md`, `aula/decode.go`, `aula/driver.go`, `aula/driver_test.go`) | MIT | Hardware measurements on F75 behind 3554:FA09 (Windows 11): latency 8–25 ms, first-question miss, back-to-back miss, 300 ms timeout, 200 ms retry, drain-before-ask, silent = no reading, unrelated 0x0A status frame bytes, collection layout incl. 0xFF04 feature collection, product allow-list approach |
| S3 | https://github.com/ushineko/sanshoku/issues/36 (issue + 2 comments) | MIT (same repo as S2) | Wired 258A:010C does not answer; measured reply `13 4a 01 00 02 64 01 ... c5`; first request after wired->2.4G switch unanswered |
| S4 | https://github.com/sdparklab/Voltide (`src/Providers/MchoseProvider.cs`) | MIT | Same 0x13/0x4A frame as seen from the 3554:FA09 receiver of MCHOSE keyboards; request bytes 2..3 = 01 00; receiver echoes the request before answering (reject frames with b[4]==0); reply validity b[4]==2; state nibbles; 3 attempts/120 ms/450 ms; flush-before-send; 41E4:2004 / 258A:01BB siblings (not used in note) |
| S5 | https://github.com/deepan-alve/womier-l65-linux (`linux/l65battery.py`, `docs/L65-protocol.md`) | MIT for original code/docs (NOTICE excludes vendor firmware and decompiled `re/exports/`, neither used) | Dozing keyboard does not answer; poll in minutes (default 300 s); keep last value stale; conflicting claim that a full unplugged keyboard reports 0x10 |
| S6 | https://github.com/sdparklab/Voltide (`src/Providers/AulaSc580SeProvider.cs`) | MIT | AULA SC580SE receiver (248D:5B5F) feature-report protocol (section 10.1), marked unverified on our hardware |

Read but nothing relied on:

| Source | License | Note |
|---|---|---|
| https://github.com/qu1ncky/BatteryTray (`docs/en/how-it-works.md`) | MIT | Corroborates 0x13/0x4A on FF02:0002 and a 5-min cadence, but credits the excluded GPL project as a reference for its own implementation; nothing taken |

### Provenance flag for Main

S1's source comment cites "battery-hub" (and womier-l65-linux) as the origin of the frame; the 1..100 level-validity rule is attributed to "battery-hub" there. If "battery-hub" is the GPLv3 BatteryHub project, that rule's origin is GPL-derived; the byte layout itself is independently confirmed by S2/S4/S5 measurements, and the rule is trivially justified (a live keyboard never reports 0 %), so the note presents it as a conservative rule. Drop it if the legal review wants no trace.

### Excluded sources (license)

| Source | License | Reason |
|---|---|---|
| https://github.com/krisgfx9/Wireless-Device-Battery-Monitor and every fork (e.g. ekmope/BatteryHub, zainnoori/..., codekk mirrors) | GPLv3 | Forbidden by assignment; not read (only the search-result snippet headline of `aula.cpp` appeared in a search listing; not used) |
| https://github.com/ahizechi/Battery | GPLv3 (fork of BatteryHub) | **Disclosure:** its `docs/devices.md` was opened in full by mistake while searching, before its license/fork status was clear. Nothing from it is used: AULA mouse (X9 Ultra, 320F:22A0), AULA HERO 68 Air (372E:106C), SC580 receiver ids, SONiX `20 01` dongle rows and the MCHOSE model-id command are deliberately left out of the note (Open questions) |
| https://github.com/youmikk/X-Battery | GPLv3 | Only the README opened; nothing used (SC580/SC580X `088D:062E`/`089D:062F` therefore unsourced) |
| https://github.com/wushuai0802/myfinder-device-battery | AGPLv3 | Only repo page opened; nothing used |
| https://github.com/unioneon/Wedgu | GPLv3 | Listed in search results only; not opened |
| Solaar and other GPL tools | GPL | Not consulted |
| https://github.com/HeyOkay/HaloBattery (referenced by others as a protocol source) | not verified | Not opened; licence unknown to us |
| https://github.com/Crucialjun/omarchy-aula-f75, https://github.com/cloudglides/aula-f75-linux-drivers, https://pypi.org/project/open-aula-f75-api | not verified | Surfaced in search; cover wired/lighting (258A:010C), not the receiver battery; not opened |

## hid_io.rs

Microsoft documentation only (learn.microsoft.com: `HidD_*`, `HidP_*`, SetupAPI `SetupDi*`, `CreateFileW`, overlapped I/O, `CancelIoEx`), plus the `windows-sys` 0.61 API signatures (MIT OR Apache-2.0). No GPL/LGPL/AGPL code was read.

## logitech

Date accessed: 2026-12-13 (all rows). Note: `docs/wireless-protocols/logitech.md`. Ids `L1..L5`; marks in the note: DOC = Logitech document, CAP = real captured frames, SRC = permissive source statement.

| Id | Source URL | License (verified) | What was used |
|---|---|---|---|
| L1 | https://github.com/Logitech/cpg-docs (`hidpp20/README.rst`, `hidpp20/features/0x0000-IRoot.rst`) | Logitech's own public documentation repo; **no license file** (GitHub API `license: null`), no usage terms stated in the files | HID++ 2.0 frame layout (report ids 0x10/0x11, 7/20 bytes), device index `0xFF` for corded/receiver, software id rules, IRoot GetFeature/GetProtocolVersion layouts and protocolMajor values, feature id list (0x0003, 0x0004, 0x0005, 0x1000, 0x1001 ...). Facts only, no text copied |
| L2 | Logitech's public Google Drive folder "hidpp20 public" linked from L1: https://drive.google.com/drive/folders/0BxbRzx7vEV7eWmgwazJ3NUFfQ28 (files: `logitech_hidpp_2.0_specification_draft_2012-06-04.pdf`, `Logitech_hidpp10_specification_draft_for_unifying_receivers.docx`, `Unifying_receiver_DJ_collection_specification_draft.docx`, `logitech_hidpp_hid_vendor_collection_usages.pdf`, `x0005_device_type_and_name_v2.pdf`, `x1d4b_wireless_device_status_v0.pdf`, `240 mAh battery - soc conversion table.txt`) | Logitech publication, shared link-public by Logitech (see L1). The documents carry only a warranty disclaimer ("licensed and provided by Logitech AS IS"), no use restriction found. Treat as vendor spec per assignment; flag for legal review if wanted | 2.0 error codes, sw id 0 reserved, 0x0001 count/ID layout, 0x0005 layouts, 0x1000 layouts + level bands, 1.0 register frames and error codes (ERR 0x08/0x09 semantics), receiver registers 0x00/0x02/0xB5 (0x20/0x30/0x40 Unifying), 0x40/0x41 notifications, 1.0 battery notifications 0x07/0x0D, HID collection usages (0xFF00/1,2,4; 0xFF43 modern scheme), DJ interface layout, x1d4b event, official transaction trace (ping/ERR 0x08/0x09), G Pro-class SoC voltage table |
| L3 | https://github.com/libratbag/libratbag (`src/hidpp20.c`, `src/hidpp20.h`, `src/hidpp10.c`, `src/hidpp10.h`, `src/hidpp-generic.h`, `src/hidpp-generic.c`) | MIT (GitHub API `MIT`; MIT text in file headers and `README.md`) | Reply-matching and error-matching rule, sw id choice, retry-on-timeout (10 ms), short->long promotion, 0x1000/0x1001 reply byte layouts, 1.0 battery registers 0x07/0x0D decoding, wired index 0x00, feature-set count excludes root. Its header cites Logitech's Google Drive docs (same as L2) as source. Note: libratbag does not implement 0x1004 or receiver enumeration |
| L4 | https://github.com/lus/logy (`hidpp/src/channel.rs`, `receiver/bolt.rs`, `receiver/mod.rs`, `receiver/unifying.rs`, `protocol/v10.rs`, `feature/unified_battery/mod.rs`) | BSD Zero Clause (`LICENSE` file read; GitHub API `0BSD`; crates.io metadata for the `hidpp` crate says "non-standard", ignored because the repo LICENSE is explicit) | Vendor usage 0xFF00/1 (short) and 0xFF00/2 (long), Bolt registers 0x00/0x02/0xB5(0x5N,0x6N)/0xFB and reply offsets, 0x41 decoding, Bolt device-kind table, Bolt VID/PID `046D:C548`, 0x1004 capability/status layout. Provenance flag: a code comment in `unified_battery/mod.rs` cites the Linux kernel driver (GPL) for the external-power byte; that byte is not used as authoritative in the note |
| L5 | https://github.com/AprilNEA/OpenLogi at commit `6b64b209868fa2aa52d3ecbf0236407bdbd591f2` (docs site https://openlogi.org/hidpp, `https://openlogi.org/llms-full.txt`; crates `openlogi-hidpp`, `openlogi-hid`, `openlogi-device`, `openlogi-device-registry` `receiver.rs`; `fixtures/devices/*/cases/raw-battery.json`, `feature-table.json`) | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`, README "License" section, GitHub API `Apache-2.0`) | Receiver VID/PID table, wire formats for 0x1000/0x1001/0x1004/0x1F20/0x0003/0x0005/0x1D4B, HID++ 2.0 error frame form, HID collection table (0xFF00/2, 0xFF43/0202 long-only, 0602, 1A02), Windows per-collection handles, timeouts (5 s, 700 ms x4, 120 ms, 750 ms, 1.5 s, ...), Unifying name register `0x40+(n-1)` "wire-verified", offline slot behaviour, real captured exchanges (MX Master 3S BLE-direct, MX Anywhere 3S, G502 X, G305, G915, MX Master 2S, Lightspeed receiver info). **Provenance flag for Main:** OpenLogi states that parts of its pages (0x1001, 0x1F20, 0x1004 tail bytes, Bolt registers) were reverse engineered from Logi Options+ (static analysis) and cross-checked against Solaar / the Linux HID++ driver (both GPL). Only byte layouts/values were taken (facts); no code and no wording. Items that rest only on those cross-checks are marked [?] in the note. Its `openlogi-hidpp` crate is a fork of L4 (0BSD) |

### Excluded sources (license)

| Source | License | Reason |
|---|---|---|
| https://github.com/krisgfx9/Wireless-Device-Battery-Monitor and every fork | GPLv3 | Forbidden by assignment; not read |
| C:\Users\diego\Documents\Projetos\Wireless-Device-Battery-Monitor, E:\V-Notch-Next-quarantine\ | GPLv3 | Forbidden by assignment; not read |
| Solaar (https://github.com/pwr-Solaar/Solaar) and its docs site | GPL-2.0 | Only a search-result snippet (a features table headline) was displayed by the search tool; the page was not opened and nothing was used |
| Linux kernel `drivers/hid/hid-logitech-hidpp.c`, `hid-logitech-dj.c` | GPL-2.0 | Not opened (only cited in comments of L4/L5 as their origin for a few values) |
| https://github.com/Vex9th/mouse-control (`docs/LOGITECH_PROTOCOL.md`) | not verified | Only a search-result snippet (about 0x1004 capability bits) was displayed; not opened, nothing used |
| https://crates.io/crates/hidpp metadata `license: non-standard` | n/a | We used the upstream repo (L4, 0BSD LICENSE) instead of the crate metadata |

## generic.rs

Date accessed: 2026-12-13. USB-IF *HID Usage Tables* (https://www.usb.org/hid: Generic Device Controls 0x06 usage 0x20 Battery Strength; Power Device 0x84; Battery System 0x85 usages 0x65/0x66/0x67; Digitizers 0x0D) and Microsoft HID docs (`HidP_GetValueCaps`, `HidP_GetUsageValue`, `HidD_GetFeature`). Facts only (usage ids); the USB-IF publishes the tables for free implementer use, no text copied. No GPL/LGPL/AGPL code was read.
