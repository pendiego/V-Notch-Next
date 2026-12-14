# Logitech HID++ battery read (protocol note)

Scope: read-only battery level of Logitech wireless mice / keyboards / headsets over HID++ (1.0 and 2.0), reached through a Unifying, Lightspeed or Bolt USB receiver, or directly (Bluetooth LE / cable). Test hardware: Signature M650 on a Bolt receiver `046D:C548`, reading about 95 %.
Everything below is protocol facts restated in our own words. Provenance per claim is in `[L#]`, defined in `docs/wireless-protocol-sources.md` (section `logitech`). Marks: **[DOC]** = Logitech's own published document; **[CAP]** = frame captured from a real device and published in a permissive repo's fixtures; **[SRC]** = stated by a permissive implementation or its docs, not seen by us on hardware; **[?]** = see Open questions. No checksum or CRC exists in HID++ 1.0 / 2.0 frames (the CRC helper in libratbag belongs to onboard-profile storage, not to anything used here) [L3].

## 1. Report formats

| Report id | Name | Total length (incl. id byte) | Parameter bytes | Use |
|---|---|---|---|---|
| `0x10` | short | 7 | 3 | requests, 1.0 register frames, notifications, 1.0 errors [DOC L1 L2] |
| `0x11` | long | 20 | 16 | requests with more params, most 2.0 replies, 1.0 long-register replies [DOC L1 L2] |
| `0x12` | very long | 64 | 60 | only in the "modern" vendor scheme (direct devices); not needed for battery [DOC L2] |

Direction: host -> device = HID output report; device -> host = HID input report. On Windows, report id is the first byte, buffer length = the collection's own report length (7 / 20); each top-level collection is a separate handle, so short frames go to the short handle and long frames to the long handle (section 7) [L5].
A reply's length does **not** follow the request's length: a short request can get a long reply and vice versa [DOC L2 "HID++2.0 Device transaction example"; CAP].

### 1.1 HID++ 2.0 frame

| Byte | Field | Notes |
|---|---|---|
| 0 | report id | `0x10` / `0x11` |
| 1 | device index | see 1.3 |
| 2 | feature index | per-device runtime index of a feature; `0x00` = IRoot (always) [DOC L1] |
| 3 | `(function << 4) \| software id` | function 0..15 high nibble; software id 1..15 low nibble; **0 is reserved for device-initiated notifications** [DOC L1 L2] |
| 4.. | parameters | big-endian unless stated [DOC L2] |

The device copies bytes 1..3 unchanged into its reply; match replies on (device index, feature index, byte 3). A report whose low nibble of byte 3 is 0 is an event, never your reply [DOC L2 L5]. Pick a software id in 1..15 and keep it for the session; other Logitech software on the same receiver uses its own ids, so also ignore any frame whose byte 3 you did not send [L3 L5]. (libratbag uses `0x8` [L3]; the OpenLogi channel can rotate 1..15 [L5].) Keep only one request with the same (device, feature, byte 3) in flight, because a receiver can reorder replies [L5].

### 1.2 HID++ 1.0 frame (register access; receivers and old devices)

| Byte | Field | Notes |
|---|---|---|
| 0 | report id | `0x10` for 3 data bytes; `0x11` for 16 |
| 1 | device index | |
| 2 | sub id | `0x80` SET_REGISTER (short), `0x81` GET_REGISTER (short), `0x82` SET_LONG_REGISTER, `0x83` GET_LONG_REGISTER, `0x8F` error [DOC L2] |
| 3 | register address | |
| 4.. | data | register data are LSB-first in the 1.0 docs [DOC L2]; wireless PID is sent LSB first in notifications and Bolt registers [DOC L2][SRC L4] |

Requests to **read**: `10 <dev> 81 <reg> 00 00 00` (3-byte register) or `10 <dev> 83 <reg> <p0> <p1> <p2>` (16-byte register; the request is **short**, the reply is **long** `11 <dev> 83 <reg> ...`) [DOC L2][CAP L5]. Only 0x81 and 0x83 are used by this note. Never send 0x80 / 0x82 (writes).
Sub ids `0x00..0x7F` = notifications from the receiver/device (see 2.3) [DOC L2].

### 1.3 Device index

| Value | Meaning |
|---|---|
| `0xFF` | the receiver itself (1.0 registers), **and** the device itself when it is directly connected (Bluetooth LE, cable) [DOC L2 "0xFF for the receiver/corded or bluetooth"][DOC L1][CAP L5: BLE-direct MX Master 3S uses `0xFF`] |
| `0x01..0x06` | paired-device slot on a Unifying / Lightspeed / Bolt receiver (Unifying and Bolt: up to 6 slots; other Lightspeed / Nano receivers can have fewer, e.g. Nano `C534` limited to 2 per OpenLogi's comments) [DOC L2][SRC L4 L5] |
| `0x00` | libratbag uses `0` for a wired device [L3]; official 2.0 doc says `0xFF` for corded [DOC L1] -> probe `0xFF` first, `0x00` as fallback [?] |

### 1.4 Errors

* **HID++ 1.0 error** (always short): `10 <dev> 8F <req sub id> <req register> <err> 00` [DOC L2].
* **HID++ 2.0 error**: `1x <dev> FF <req feature idx> <req byte 3> <err> ..` (byte 2 = `0xFF`, byte 3 = request's feature index, byte 4 = request's function/sw byte, byte 5 = code) [L3 L5 DOC L2 "Responses"/error table]. libratbag accepts either `0x8F` or `0xFF` in byte 2 with the same echo rule [L3].
* **A receiver answering for a 2.0 request** uses the 1.0 form, with the request's feature index in the "sub id" position and the request's byte 3 in the "register" position, e.g. `10 08 8F 00 10 08 00` for a ping `10 08 00 10 00 00 AA` [DOC L2 trace].

| 1.0 code | Name | Meaning relevant to battery reading |
|---|---|---|
| `0x01` | ERR_INVALID_SUBID | device does not speak 2.0 (a 2.0 ping gets this; see 4.1) [DOC L2] |
| `0x02` / `0x03` | INVALID_ADDRESS / INVALID_VALUE | register unsupported / bad value [DOC L2] |
| `0x07` | BUSY | receiver is handling another downstream message; retry later [DOC L2] |
| `0x08` | UNKNOWN_DEVICE | no device paired at that index (index 0 and 7 in the trace) [DOC L2] |
| `0x09` | RESOURCE_ERROR | **the target device is in disconnected mode** (asleep/out of range); it cannot take commands until the user touches it [DOC L2] |
| `0x0A` / `0x0B` | REQUEST_UNAVAILABLE / INVALID_PARAM_VALUE | [DOC L2] |
| others `0x04..0x06, 0x0C` | pairing-related | not met when reading [DOC L2] |

| 2.0 code | Name |
|---|---|
| 0 NoError, 1 Unknown, 2 InvalidArgument, 3 OutOfRange, 4 HWError, 5 LogitechInternal, 6 INVALID_FEATURE_INDEX, 7 INVALID_FUNCTION_ID, 8 Busy ("cannot answer immediately": already processing, pipe full), 9 Unsupported | [DOC L2 L1][L3] |

Code 5 LogitechInternal is also what some headset dongles return while the headset is switched off (G733 / feature 0x1F20) [SRC L5].

## 2. Receivers: ids, interfaces, enumeration

### 2.1 USB ids (vendor `0x046D`)

| Product id | Family | Register protocol | Source |
|---|---|---|---|
| `C52B`, `C532` | Unifying | Unifying (1.0 official spec) | [DOC L2 for C52B][SRC L4 L5] |
| `C534`, `C537`, `C51A`, `C53E` | Nano (C51A MX Revolution, C534 MK270-class 2 slots, C537 G602, C53E Spotlight) | treated as Unifying-compatible | [SRC L5] |
| `C539`, `C53A`, `C53D`, `C53F`, `C541`, `C547`, `C54D` | Lightspeed (C53A = POWERPLAY base) | Unifying-compatible | [SRC L5] |
| `C548` | **Logi Bolt** | Bolt (differs; section 2.3) | [SRC L4 L5] |
| `C545` | listed in the assignment, **not found in any allowed source** | [?] | |

### 2.2 HID interfaces / collections of a receiver

Receiver USB interface 0 = keyboard, interface 1 = mouse, **interface 2 = HID++ (+ "DJ")** [DOC L2 DJ spec, written for Unifying]. Interface 2 collections ("legacy scheme", vendor page `0xFF00`):

| Usage page | Collection usage | Report id | Length (incl. id) | Purpose |
|---|---|---|---|---|
| `0xFF00` | `0x0001` | `0x10` | 7 | short HID++ in+out [DOC L2] |
| `0xFF00` | `0x0002` | `0x11` | 20 | long HID++ in+out [DOC L2] |
| `0xFF00` | `0x0004` | `0x20` / `0x21` | 15 / 32 | DJ reports (Unifying only; ignore) [DOC L2] |

Treat the `0xFF00/0x0002` collection as the identifying one (OpenLogi's filter for USB, Bolt and Unifying receivers) and find its `0xFF00/0x0001` sibling on the same interface (same device path minus the `ColNN` part on Windows) for short writes [SRC L5]. Whether Bolt (`C548`) and Lightspeed use exactly this layout is stated only by OpenLogi's filter, not by Logitech [?] -> enumerate and record (probe P0).

Direct (Bluetooth LE / cable) devices use the "modern scheme": usage page **`0xFF43`**, collection usage `0xNN01` / `0xNN02` / `0xNN04` where `NN` is a bitmask of supported types (bit0 short `0x10`, bit1 long `0x11`, bit2 very long `0x12`); e.g. `0x0301` + `0x0302` = short+long, `0x0202` = long only [DOC L2]. OpenLogi lists `0xFF43/0x0202` as BLE-direct, **long-only** (Lift / Signature mice) and `0xFF43/0x0602`, `0x1A02` as wired G-series / keypad collections; on a long-only device every request must be sent as a long frame (pad params to 16 with zeros) [SRC L5]; libratbag likewise promotes short to long when the device lacks short [L3].

### 2.3 Enumerating paired devices (read-only path)

All register frames below use device index `0xFF`. Data offsets are **report byte offsets**.

| Step | Request | Reply |
|---|---|---|
| Count paired | `10 FF 81 02 00 00 00` | `10 FF 81 02 00 <count> <remaining>`; byte 5 = connected/paired devices, byte 6 = remaining pairing slots (255 = none left, 0 = unlimited) [DOC L2 (Unifying)][SRC L4 (Bolt uses byte 5 as the count)] |
| Pairing info, slot N (Bolt) | `10 FF 83 B5 5N 00 00` (N = 1..6) | `11 FF 83 B5 5N <info> <wpid_lo> <wpid_hi> <unit0> <unit1> <unit2> <unit3> ..` -> byte 5 `info`: bits 0-3 device kind, bit 5 = link encrypted, bit 6 = **link NOT established (offline)**, bit 4 / 7 ignore; bytes 6-7 wireless PID little-endian; bytes 8-11 unit id [SRC L4 L5] |
| Name, slot N (Bolt) | `10 FF 83 B5 6N 01 00` | `11 FF 83 B5 6N 01 <len> <name bytes..>`: byte 6 length, name UTF-8 from byte 7, at most 13 bytes in one reply; longer names unsolved [SRC L4 L5] [?] |
| Pairing info, slot N (Unifying / Lightspeed) | sub-register `0x20 + (N-1)`: `10 FF 83 B5 20 00 00` = slot 1 | `11 FF 83 B5 <nn> <dest id> <report interval ms> <wpid_hi> <wpid_lo> r5 r6 <type> ...`: **PID is big-endian here**, device type at byte 11 [DOC L2] |
| Name, slot N (Unifying / Lightspeed) | `10 FF 83 B5 40 00 00` = slot 1 (sub-register `0x40 + slot-1`) | `11 FF 83 B5 <nn> <seg len> <name up to 14 bytes UTF-8>` (name lives in the receiver, readable while the device is offline) [DOC L2][SRC L5 "wire-verified"] |
| Receiver serial / slot count (Unifying-compatible only) | `10 FF 83 B5 03 00 00` | `11 FF 83 B5 03 <s0> <s1> <s2> <s3> <?> <slots> ..`: bytes 5-8 serial, byte 10 slot count [SRC L4 L5][CAP L5, Lightspeed G305 receiver: `11 FF 83 B5 03 4F 4C 52 01 01 01 07 00 ..` -> serial 4F4C5201, byte 10 = 01] |
| Bolt unique id | `10 FF 83 FB 00 00 00` | long reply, bytes 4.. read as text; not the Bolt serial [SRC L4 L5] |

The OpenLogi/logy-derived pages claim Unifying also answers `B5 5N`; Logitech's Unifying spec says `B5 20+N-1` (pairing) and `B5 40+N-1` (name). Follow Logitech's spec for Unifying/Lightspeed and OpenLogi/logy for Bolt; the discrepancy is unverified on hardware [?].

Device kind nibble: Unifying (official, up to 9): 0 unknown, 1 keyboard, 2 mouse, 3 numpad, 4 presenter, 8 trackball, 9 touchpad [DOC L2]; Bolt table adds 7 remote, 0x0A tablet, 0x0B gamepad, 0x0C joystick, 0x0D headset [SRC L4].

**Alternative / complement: notifications.** Sub id `0x41` (device connection) is `10 <slot> 41 <r0> <info> <wpid_lo> <wpid_hi>`: byte 3 = protocol (`0x04` Unifying; `0x10` seen as the Bolt encrypted sentinel [SRC L4 L5]), byte 4 = same `info` bits as above (bit 6 set = link lost), bytes 5-6 WPID LE [DOC L2][SRC L4]. `0x40` = disconnected (`10 <slot> 40 02 00 00 00`) [DOC L2]. These are only emitted after register 0x00 bit "wireless notifications" is enabled (WRITE: register `0x00`, byte 5 bit 0; bit 3 = "software present"), and a register 0x02 **write** with byte 4 = `0x02` ("fake device arrival") re-emits `0x41` for every paired slot [DOC L2]. Those are writes to receiver state, so the read-only path above (count + `B5 5N` for N = 1..6) is preferred; use notifications only if that path fails [?].

## 3. HID++ 2.0 over a slot / directly

### 3.1 Protocol check: IRoot (feature index 0)

| Function | Request (byte 3 = `fn<<4 \| sw`) | Reply params |
|---|---|---|
| 0 GetFeature(id) | `10 <dev> 00 0S <id_hi> <id_lo> 00` | p0 feature index (**0 = not supported**), p1 type byte (bit7 obsolete, bit6 hidden, bit5 engineering; later versions add more bits), p2 feature version [DOC L1 L2][SRC L5] |
| 1 Ping / GetProtocolVersion | `10 <dev> 00 1S 00 00 <pingdata>` | p0 major, p1 minor, p2 = pingdata echoed. major `0x04` = HID++ 2.0 (current), `0x02` legacy 2.0 [DOC L1]. A HID++ 1.0 target answers `10 <dev> 8F 00 1S 01 00` (ERR_INVALID_SUBID) [DOC L2] |

Use a fresh random `pingdata` per ping and check the echo; it distinguishes your reply from stale ones [DOC L2]. The reply to a short ping from a Unifying device was a long frame (`11 02 00 10 02 00 AA ...`) [DOC L2 trace]. Real BLE-direct MX Master 3S: request `11 FF 00 10 00 00 00 ..` -> reply `11 FF 00 10 04 05 00 ..` (protocol 4.5) [CAP L5].

### 3.2 Feature table: IFeatureSet (id `0x0001`)

1. `GetFeature(0x0001)` -> index of IFeatureSet (3S: `11 FF 00 00 01 00 02 ..` = index 1, version 2) [CAP].
2. fn 0 `GetCount()`: reply p0 = number of features **excluding IRoot** (3S: `0x23` = 35) [DOC L2][CAP].
3. fn 1 `GetFeatureID(index)` for index 1..count: reply p0-p1 = feature id (big-endian), p2 = type byte, p3 = feature version [DOC L2][SRC L5 for p3]. Index 0 is IRoot and not queried. libratbag stores count+1 entries [L3].

Faster alternative: `GetFeature(id)` per wanted feature (only the battery ids + 0x0003 + 0x0005), 4-10 requests instead of ~35 [L3 uses the full list; OpenLogi walks the full table with 4 retries/entry [L5]].

### 3.3 Battery features (probe in this order; use the first present)

OpenLogi's inventory order: `0x1004`, then `0x1000`, then `0x1001`, then `0x1F20` [SRC L5]. For a fresh 2021-era BLE/Bolt mouse (M650), `0x1004` is expected [?].

#### 0x1004 UNIFIED_BATTERY (functions: 0 = getCapabilities, 1 = getStatus; event 0 = status broadcast)

| Fn | Request | Reply params |
|---|---|---|
| 0 getCapabilities | no params | p0 bit0 critical / bit1 low / bit2 good / bit3 full = levels the device can report; p1 bit0 rechargeable, **bit1 = state-of-charge (percentage) available** [SRC L4 L5] |
| 1 getStatus | no params | p0 = state of charge in % (valid **only if** capabilities p1 bit1 is set; otherwise 0), p1 = level enum (`01` critical, `02` low, `04` good, `08` full), p2 = charging status, p3 = external power status, p4 (feature v>=4) fast-charge, p5 (v>=5) removable battery [SRC L4 L5; p3..p5 from Options+ static analysis via L5 [?]] |

Charging status (p2): 0 discharging, 1 charging, 2 charging in final stage ("nearly full"), 3 charge complete, 4 charging slow / below optimal speed, 5 invalid battery type, 6 thermal error, 7 charging error [SRC L5 L4]. Names of 2 and 4 differ between sources; values agree [?].
An unsolicited fn 0 report (low nibble sw id = 0) carries the same layout as getStatus when the battery changes [SRC L4 L5]; do not rely on it.

**Percent**: if capabilities p1 bit1 set -> `p0` as 0..100 (0 is legal only while discharging-empty; while charging a 0 means unknown [SRC L5 for 0x1000 analogue]). Else map level via the coarse bands in the 0x1000 section.
Real data: the firmware level is not a function of the percentage: MX Anywhere 3S reported 75 % with level `08` (full) [CAP L5], so never derive percent from level when a percentage exists.

#### 0x1000 BATTERY_UNIFIED_LEVEL_STATUS (functions: 0 = getBatteryLevelStatus, 1 = getBatteryCapability; event 0 = broadcast)

| Fn | Reply params |
|---|---|
| 0 | p0 current discharge level **in %** (0 = unknown), p1 next level that will be reported as discharge continues (0 if lowest or charging), p2 status: 0 discharging, 1 recharging, 2 charge in final stage, 3 charge complete, 4 recharging below optimal speed, 5 invalid battery type, 6 thermal error, 7 other charging error; 8..255 invalid [DOC L2][L3] |
| 1 | p0 number of levels the device reports (min 2, max 100), p1 flags (bit0 disable battery OSD, bit1 mileage calc., bit2 rechargeable), p2-p3 nominal battery life (BE), p4 critical level % [DOC L2][SRC L5] |

If NumberOfLevels < 10 or mileage is disabled, the percentage is one of four representatives for bands 0-10 critical, 11-30 low, 31-80 good, 81-100 full (firmware sends e.g. 25 for low, 50 for good) [DOC L2]. So `p0` is always a percent, possibly coarse. Treat `p0 == 0` while status != 0 (not discharging) as unknown; when status 3 with 0, OpenLogi shows 100 % [SRC L5]. Vectors (L5 captures): G305 via Lightspeed slot 1: `11 01 05 00 5A 32 00` -> 90 %, next 50, discharging; MX Master 2S via Unifying: `11 01 07 00 32 14 00` -> 50 %, next 20, discharging [CAP].

#### 0x1001 BATTERY_VOLTAGE (fn 0; fn 1 `showBatteryStatus` has unknown effect: **never call**)

Reply fn 0: p0-p1 voltage in mV (big-endian); p2 flags: bit7 external power present (clear = discharging whatever the other bits); when bit7 set: bits 0-2 charge status (0 charging, 1 full, 2 not charging, others unknown), bit3 fast-charge, bit4 slow-charge, bit5 critical marker [SRC L5; static-analysis origin [?]]. No percentage in the feature. Percent from voltage: Logitech published a discharge table for the 240 mAh G Pro Wireless-class cell (G Pro Wireless, G502 Lightspeed, G703 Lightspeed); other batteries "may vary" [DOC L2]:

| % | 100 | 95 | 90 | 85 | 80 | 75 | 70 | 65 | 60 | 55 | 50 | 45 | 40 | 35 | 30 | 25 | 20 | 15 | 10 | 5 | 1 | 0 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| mV | 4186 | 4113 | 4067 | 4027 | 3989 | 3955 | 3922 | 3890 | 3859 | 3833 | 3811 | 3793 | 3778 | 3764 | 3751 | 3734 | 3717 | 3697 | 3671 | 3646 | 3537 | 3500 |

(Official full table has 1 % steps; interpolate linearly between these rows, clamp at 3500 -> 0 and 4186 -> 100.) Vector [CAP L5]: G915 `11 01 07 00 0F F8 00` -> 0x0FF8 = 4088 mV, flags 0 -> discharging, about 92 % by the table (G915's cell differs, so approximate) [?].

#### 0x1F20 ADC_MEASUREMENT (headsets such as G733; no percent)

fn 0 reply: p0-p1 mV (BE), p2 flags: bit0 linked (clear = headset not linked/unavailable), bit1 charging, bit2 charge complete; known linked values `01` discharging, `03` charging, `07` full [SRC L5]. Error 5 LogitechInternal = headset off. Percent: use a single-cell Li-Po curve (e.g. the table above) [?]; OpenLogi notes a different Linux headset curve (about 3.4-4.03 V) exists, calibration unverified [SRC L5] [?].

#### Legacy HID++ 1.0 battery (old devices behind Unifying; ping answered with ERR_INVALID_SUBID)

Read register with the **device's slot** as index (not `0xFF`): `10 <slot> 81 07 00 00 00` -> `10 <slot> 81 07 <level> <charge> <thr>`: level 1/2 critical, 3/4 low, 5/6 good, 7 full, 0 unknown; charge 0 not charging, 0x20 unknown, 0x21 charging, 0x22 complete, 0x23 error (0x24 fast, 0x25 slow, 0x26 topping-charge in libratbag); thr = low-battery threshold in 5 % steps (0 n/a, 1..6) [DOC L2][L3]. Or register `0x0D` (mileage): `10 <slot> 81 0D ..` -> byte 4 bits 0-6 = percent (0x7F unknown), byte 5 + byte 6 low nibble = 12-bit initial-condition value, byte 6 bits 4-5 unit (s/min/h/day), byte 6 bits 6-7 charging (0 no, 1 charging, 2 complete, 3 error) [DOC L2][L3]. A device supports 0x07 **or** 0x0D, not both [DOC L2]. Try 0x07 then 0x0D.

### 3.4 Device name, type, ids

* **0x0005** (v2): fn 0 `getDeviceNameCount()` -> p0 length (no terminator); fn 1 `getDeviceName(charIndex)` -> chunk starting at charIndex (3 chars in a short reply, 16 in a long reply; repeat with `charIndex += chunk` until `count` chars read; strip NULs); fn 2 `getDeviceType()` -> p0: 0 keyboard, 1 remote, 2 numpad, 3 **mouse**, 4 trackpad, 5 trackball, 6 presenter, 7 receiver, 8 headset, 9 webcam, 10 steering wheel, 11 joystick, 12 gamepad, 13 dock, 14 speaker, 15 microphone, 16 illumination light, 17 programmable controller, 18 pedals, 19 adapter [DOC L2 L1 for 0-7, name/type semantics][SRC L5 for the rest]. The name is the marketing name on the box [DOC L2].
* **0x0003** deviceInformation fn 0 reply: p0 entity count, p1-p4 **unit id**, p5 reserved, p6 transport bits (bit0 BT, bit1 BLE, bit2 eQuad, bit3 USB), p7-p8 / p9-p10 / p11-p12 model ids (BE, up to 3 PIDs in transport order BT, BLE, eQuad, USB), p13 extended model id, p14 capabilities (bit0 = serial number via fn 2) [SRC L5][DOC L1 only names the feature]. Use it (or Bolt `B5 5N` bytes 8-11) as stable identity. Feature `0x0004` "Unit ID" exists in Logitech's list but no clean layout was found [?].
* **0x1D4B** wirelessDeviceStatus: device-sent event 0 after power-on reset: p0 status (1 reconnection), p1 request (1 = software must reconfigure), p2 reason (1 = power switch); always enabled; useful as a "device just woke/reconnected" marker [DOC L2].

## 4. Sleeping, off, out-of-range devices; timing

| Situation | What the host sees |
|---|---|
| Slot empty, or paired but disconnected | `ERR_UNKNOWN_DEVICE 0x08` is documented as "no device paired at that index"; in the official Unifying trace, indexes 0 and 7 returned `0x08` and indexes 1, 3-6 returned `0x09` (only index 2 answered), so `0x09` can also mean empty/unreachable slot: treat `0x08` and `0x09` both as "no reading now" and use pairing-info `info` bit 6 / the `B5` register to tell them apart [DOC L2 trace][?] |
| Device asleep / powered off / out of range, behind a receiver | `10 <slot> 8F <feat idx> <byte3> 09 00` (RESOURCE_ERROR) [DOC L2]; pairing-info `info` bit 6 set (offline) [SRC L4]; a `0x40` notification when it leaves [DOC L2] |
| Bolt device idle | exact behaviour for Bolt (BLE-based) not documented by Logitech [?] -> probe P8 |
| Directly connected BLE device asleep/off | no HID node, or writes fail / no reply; no HID++ error exists for this [?] |
| Wake | first request can wake the device and the reply may be late; the device "reconnects when the user interacts"; devices drop link after minutes idle [DOC L2][SRC L5] |

Timing numbers from the sources (not from Logitech): OpenLogi default per-request budget **5 s** ("suits requests to a device that may be asleep"), per-attempt **700 ms** with up to **4 attempts**, **120 ms** pause between attempts for feature-table reads, receiver register ops **750 ms**, receiver unique-id read **500 ms**, arrival-notification drain **1.5 s**, per-slot probe budget 6 s (Unifying), whole receiver probe 13 s, BLE-direct probe 25 s [SRC L5]. libratbag: on a read timeout wait **10 ms** and read once more; error replies end the wait [L3]. Official trace prints wait values 150 and 1000 (ms) next to read results [DOC L2][?].

Recommended policy (battery polling): (1) register reads to the receiver: 750 ms, one retry; (2) first HID++ 2.0 request to a slot after idle: 1500 ms, up to 2 retries 120 ms apart; (3) on `0x09` do not retry for the current cycle, keep the last value marked stale, try again next cycle (and when a `0x41` online notification or a 0x1D4B event is seen); (4) poll every few minutes (battery changes slowly and every request may wake a sleeping mouse and cost its battery) [SRC L5; L3]; (5) read a socket-style loop that discards every report not matching the pending request (mouse/keyboard events, `0x41`, other apps' replies).

## 5. Worked frames (unit-test vectors)

SW id used in examples = `0xA`. "CAP" = real captured exchange (sw id was 0 in the capture; replies shown with `A` for illustration, the other bytes are as captured).

| # | Exchange | Decode |
|---|---|---|
| 1 | BLE-direct, long-only, index `FF`: `11 FF 00 1A 00 00 5C 00 .. (20 B)` -> `11 FF 00 1A 04 05 5C 00 ..` | ping echoes `5C`; HID++ 4.5 [CAP L5] |
| 2 | `11 FF 00 0A 10 04 00 ..` -> `11 FF 00 0A 08 00 03 00 ..` | 0x1004 at feature index 8, type 0, version 3 (MX Master 3S) [CAP] |
| 3 | `11 FF 08 1A 00 00 00 ..` -> `11 FF 08 1A 2D 04 00 ..` | 45 %, level good (4), discharging [CAP] |
| 4 | MX Anywhere 3S: `11 FF 09 1A ..` -> `11 FF 09 1A 4B 08 00 ..` | 75 %, level full (8), discharging [CAP] |
| 5 | G502 X via Lightspeed slot 1 (short req): `10 01 06 1A 00 00 00` -> `11 01 06 1A 45 04 00 ..` | 0x1004 at index 6: 69 %, good, discharging [CAP] |
| 6 | G305 via Lightspeed: `10 01 05 0A 00 00 00` -> `11 01 05 0A 5A 32 00 ..` | 0x1000 at index 5: 90 %, next 50, discharging [CAP] |
| 7 | MX Master 2S via Unifying: `10 01 07 0A ..` -> `11 01 07 0A 32 14 00 ..` | 0x1000 at index 7: 50 %, next 20 [CAP] |
| 8 | G915 via Lightspeed: `10 01 07 0A ..` -> `11 01 07 0A 0F F8 00 ..` | 0x1001 at index 7: 4088 mV, discharging [CAP] |
| 9 | Official Unifying trace: ping idx 2 `10 02 00 10 00 00 AA` -> `11 02 00 10 02 00 AA ..`; same ping idx 8 -> `10 08 8F 00 10 08 00`; idx 1 (no device) -> `10 01 8F 00 10 09 00` | protocol 2.0; ERR 0x08; ERR 0x09 [DOC L2] |
| 10 | Receiver registers: `10 FF 81 02 00 00 00` -> `10 FF 81 02 00 01 05` (shape: 1 paired, 5 slots left) | shape only, bytes illustrative [DOC L2] |

## 6. Decoding rules (summary for the implementer)

1. Open receiver short + long collections (or the single long-only collection of a direct device); build frames per 1.1.
2. Receiver enumeration per 2.3. For each slot not offline: ping -> if error 1.0 `0x01`, use legacy registers; if `0x09`, mark asleep.
3. Resolve `0x1004` -> `0x1000` -> `0x1001` -> `0x1F20` through IRoot.GetFeature (cache the index for the connection only; indexes can change after reconnect or firmware change) [DOC L1 "feature table"].
4. Convert to percent + charging state per 3.3. Result states: percent known; level-only (bucket); asleep (stale); error.
5. Name via 0x0005, identity via unit id (3.4). Match user-visible device by name/kind, not only the slot (slots are reassigned when devices are re-paired).

## 7. Windows handle notes

Each top-level collection opens as its own device path; request on the short handle for `0x10` frames and on the long handle for `0x11`. Read replies from **both** handles (a short reply can come on the short handle, a long reply on the long one; replies do not follow request width) [SRC L5]. Allow shared read/write access; the Logitech vendor software may be open on the same collection and will see (and be seen by) your traffic, which is why the sw id and echo checks matter [?].

## 8. Probes to run on the M650 (Bolt `046D:C548`), read-only

Frames in hex; `S` = your sw id (e.g. `0A`/`1A` style as in section 5), `rr` = random ping byte, `N` = slot 1..6, `I` = feature index from the previous step, expected shape in `->`. **Never send** any frame with byte 2 = `80` or `82`, any `B2`/`C0`/`C1` register, or 0x1001 function 1.

| # | Probe | Expected (shape) |
|---|---|---|
| P0 | Enumerate HID collections of `046D:C548`; log usage page / usage / input and output report lengths per path | interface with `0xFF00/0x0001` (7 B) and `0xFF00/0x0002` (20 B); maybe more; confirms section 2.2 for Bolt |
| P1 | `10 FF 81 02 00 00 00` | `10 FF 81 02 00 <count> <rem>`; count >= 1 if the M650 is paired (do not treat byte 6 as meaningful on Bolt [?]) |
| P2 | For N = 1..6: `10 FF 83 B5 5N 00 00` | `11 FF 83 B5 5N <info> <lo> <hi> <u0..u3> ..` for the M650 slot: kind = 2 (mouse), bit 6 clear if awake; other slots: `10 FF 8F 83 B5 <err> 00` |
| P3 | `10 FF 83 B5 6N 01 00` for the M650 slot | `11 FF 83 B5 6N 01 <len> <ASCII>` codename; compare with the full name from P7 |
| P4 | Ping `10 N 00 1S 00 00 rr` | `11 N 00 1S 04 xx rr ..` (xx = minor) when awake; `10 N 8F 00 1S 09 00` when asleep; measure latency |
| P5 | `10 N 00 0S 00 01 00` (GetFeature 0x0001) then `10 N I 0S 00 00 00` (count) then `10 N I 1S k 00 00` for k = 1..count | table of (id, type, version); record which of 0x0003, 0x0005, 0x1000, 0x1001, 0x1004, 0x1D4B, 0x1F20 exist |
| P6 | GetFeature(0x1004): `10 N 00 0S 10 04 00`; if index != 0: capabilities `10 N I 0S 00 00 00`, status `10 N I 1S 00 00 00` | caps: p0 level bits, p1 with bit 1 set (SoC); status: p0 ~ `5F` (95 %), p1 `04` or `08`, p2 `00` (discharging); compare with the Logi Options+ value and the user's observed ~95 % |
| P6b | If 0x1004 absent: GetFeature(0x1000) -> fn 0 `10 N I 0S 00 00 00`, fn 1 `10 N I 1S 00 00 00`; then 0x1001 fn 0 only | p0 % + p1 next level + p2 status; or mV |
| P7 | 0x0005: fn 0, fn 1 with charIndex 0, 16 (long reply), fn 2; 0x0003 fn 0 | name "Signature M650"-like string; type 3 (mouse); unit id; transport bits (expect BLE bit1 set behind Bolt [?]); model ids |
| P8 | Leave the mouse idle (no motion) several minutes; resend P4 every 30 s, logging reply / error / latency; then move the mouse and repeat | whether Bolt returns `ERR 0x09`, a timeout, or still answers; the wake latency of the first reply; whether `info` bit 6 in P2 flips |
| P9 | Passive: listen 60 s with no requests while using the mouse | which unsolicited frames appear (`10 N 41 ..`, `11 N I 00..` = 0x1004 event with sw id 0, 0x1D4B) |
| P10 | (optional) pair the mouse over Bluetooth LE directly; enumerate collections; use index `0xFF` then `0x00` for P4/P6 | expect `0xFF43/0x0202` long-only; long frames only; confirms 1.3 |

## 9. Open questions (no clean source)

* `C545` as a receiver id; any Lightspeed/Nano slot count beyond the two quoted in OpenLogi's code comments.
* Whether Bolt and Lightspeed receivers expose exactly the `0xFF00/0x0001`, `0xFF00/0x0002` (and `0xFF00/0x0004`?) collections; Logitech's spec covers Unifying only. Bolt register layout (`B5 5N`, `B5 6N`, `FB`) is documented only by logy/OpenLogi (reverse engineered, hardware-tested by them), not by Logitech.
* Whether Unifying/Lightspeed answer `B5 5N`/`6N` too (OpenLogi claims yes; Logitech's spec says `B5 20..`/`40..`).
* How a Bolt receiver reports a sleeping device (error code vs timeout); Logitech documents `0x09` for Unifying only.
* Device index for a directly connected device on Windows: `0xFF` per Logitech docs and OpenLogi captures; libratbag uses `0x00` for wired.
* Meaning of 0x1004 getStatus p3..p5 (external power / fast charge / removable) and the exact value set; they come from static analysis of vendor software via OpenLogi.
* Percent bands for 0x1004 devices without a SoC gauge, and for HID++ 1.0 level registers: the 4 bands (0-10 / 11-30 / 31-80 / 81-100) are Logitech's documented bands for 0x1000 only; reuse is an assumption.
* Voltage-to-percent for batteries other than the 240 mAh G Pro-class cell; headset (0x1F20) calibration.
* Bolt codename longer than 13 bytes (multi-part read); use 0x0005 for full names.
* Layout of feature 0x0004 Unit ID.
* Exact timeouts recommended by Logitech (none published); the numbers in section 4 are OpenLogi's.
* Which battery feature the M650 exposes (expected 0x1004, unverified; probes P5/P6).
