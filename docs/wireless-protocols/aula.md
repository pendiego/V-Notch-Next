# AULA 2.4 GHz receiver battery read (protocol note)

Scope: read-only battery level of AULA F75 / F87 Pro / F99-class keyboards through the Compx 2.4G USB receiver, `3554:FA09`. Test hardware: that receiver, F75-class keyboard reading 100 %, not charging.
Everything below is protocol facts restated in our own words. Provenance per claim is in `[S#]`, defined in `docs/wireless-protocol-sources.md` (section `aula`). Marks: **[HW]** = a source measured it on a real F75 behind `3554:FA09`; **[SRC]** = stated by a permissive source, not independently measured by us; **[?]** = see Open questions.

## 1. Identify the device and the HID collection

| Item | Value | Mark |
|---|---|---|
| Receiver USB id | vendor `0x3554`, product `0xFA09`, product string "2.4G Wireless Receiver" (Compx). Shared by other brands (MCHOSE K99 v2, G75 Pro, Redragon, ...); product id alone does not say which keyboard is paired | [S1][S2][S4] HW |
| Wired keyboard (cable) | different device: `258A:010C` (Sino Wealth). Does **not** answer battery queries; never match/open it for battery | [S1][S3] HW |
| Battery interface | USB interface 1 (Windows path contains `MI_01`, first top-level collection `Col01`) | [S2] HW |
| Collection | usage page `0xFF02`, usage `0x0002`, vendor-defined | [S1][S2] HW |
| Report id | `0x13` for both input and output | [S1] HW |
| Report length | 20 bytes, **including** the report id byte (HID caps `InputReportByteLength == OutputReportByteLength == 20`); no feature report on this collection | [S1][S4] |
| Discovery filter (robust) | vendor `0x3554` AND usage page `0xFF02` AND input length 20 AND output length 20; then allow-list by product id before writing | [S2][S4] |
| Do not touch | a feature-only vendor collection on usage page `0xFF04` (8 bytes) on the same interface: that is the configuration channel; nothing is sent to it | [S2] HW |

The same interface also carries keyboard/consumer/system/mouse collections; open only the `0xFF02/0x0002` one. Open it with normal read+write sharing; the receiver stays usable by the OS keyboard stack.

## 2. Frame format (all reports on this collection)

20 bytes:

| Offset | Meaning |
|---|---|
| 0 | report id `0x13` |
| 1 | command (reply may set bit 7: compare `b[1] & 0x7F`) |
| 2..3 | request: `00 00` [S1][S2] or `01 00` [S4] (both documented working; see Open questions); reply: `01 00` |
| 4 | reply payload length (`02` in the battery reply); `0x00` in requests / in an echo of the request |
| 5..18 | payload (battery reply uses bytes 5 and 6; rest zero) |
| 19 | checksum = (sum of bytes 0..18) mod 256 (report id included) |

## 3. Request (battery)

Command `0x4A`, otherwise zero body. Send as an HID **output report** (Windows `WriteFile` on the collection or `HidD_SetOutputReport`; Linux hidraw write), exactly 20 bytes starting with `0x13` (no extra leading byte on Windows beyond the 20 because the report id is the first byte).

```
13 4A 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 5D   checksum 0x13+0x4A = 0x5D   [S1][S2]
13 4A 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 5E   variant used by [S4]
```

Send only this one command. Never send any other command to the receiver (it understands lighting/config commands on the same report; they are out of scope and some change keyboard state).

## 4. Reply recognition

The receiver pushes unrelated `0x13` frames unasked (e.g. a status frame with command `0x0A`) and, per [S4], may also echo the request before answering. A reply is accepted only if ALL hold:

1. length >= 20 and `b[0] == 0x13`
2. `(b[1] & 0x7F) == 0x4A`
3. checksum valid: `b[19] == sum(b[0..18]) & 0xFF`
4. not an echo/empty: `b[4] != 0` (echo of our request has `b[4] == 0`); [S4] additionally requires `b[2]==0x01, b[3]==0x00, b[4]==0x02`. Requiring `b[4]==0x02` is the conservative rule.

Discard everything else and keep reading until the deadline. Drain stale queued input reports before sending (a stale reply otherwise answers the wrong question).

## 5. Reply payload

| Byte | Meaning |
|---|---|
| 5 | battery level percent, valid 1..100. 0 or >100 = **no reading** (not an empty battery) |
| 6 | power state: `0x01` = running on battery (level is real). `0x10` = cable plugged in: level is **pinned to 100** regardless of true charge (a 97 % keyboard reads 100), so report "charging, level unknown" and do not display the 100. Other values: no reading [S1][S2] HW |

State byte layout per [S4]: low nibble = "full" flag, high nibble = "charging" flag, only values 0/1 confirmed [SRC]. Observed on hardware: `0x01` (low nibble 1) while discharging at 100 %, and `0x10` with cable. So treat `byte6 & 0xF0 == 0x10` as cable/charging and `byte6 == 0x01` as on battery; do **not** treat `0x01` as "full/charging". Conflict about `0x10` meaning: see Open questions.

Level resolution: 1 % steps observed (97 %, 100 %, 55 %) [S1][S4].

## 6. Timing, retry, polling cadence

| Behaviour | Value | Source |
|---|---|---|
| Reply latency with link up | 8–25 ms | [S2] HW |
| Per-question timeout | 300 ms [S2]; 450 ms [S4] |  |
| Retry | ask a second time after ~200 ms [S2]; [S4] up to 3 attempts, 120 ms apart, draining input before the first. Treat 2 unanswered questions as "silent"; return no reading, **not an error**. |  |
| Tight loops | 3 questions back to back: first two answered, third not at all [S2] HW. Never loop; space questions. |  |
| First question after keyboard switched to 2.4G (physical wired->2.4G switch) | unanswered once, answered on retry [S2][S3] HW |  |
| Keyboard dozing | does not answer; misses are normal, keep last good value and mark it stale [S5] | |
| Poll interval | minutes (5 min default in [S5]); a poller querying every few seconds wakes the radio and drains the battery [S5]. Suggest >= 60 s, ideally 5 min, with an immediate query on app start / resume | [S5] |

## 7. How absent / off devices look

| Situation | Observable |
|---|---|
| Receiver not plugged | no `3554:FA09` HID collection `0xFF02/0x0002` enumerates -> device absent |
| Receiver present, keyboard off / asleep / on its cable with 2.4G radio down | write succeeds, no reply within timeout (both attempts) -> "silent": no reading, last value stale [S2][S4][S5] |
| Receiver present, keyboard just switched to 2.4G | first query silent, retry answered |
| Keyboard on cable and 2.4G still linked | reply with `b[6]==0x10`, level 100 (pinned) [S1] |
| Another program has the collection open exclusively | write fails; report as busy, not as silent keyboard [S4] |
| Keyboard in wired mode with only wired device present | no receiver; wired `258A:010C` gives nothing for battery [S3] |
| Bluetooth mode | not covered by this receiver; out of scope |

## 8. Worked frames for unit tests

All 20 bytes, hex. Checksums verified by hand (sum mod 256).

| # | Frame | Expect |
|---|---|---|
| T1 request | `13 4A 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 5D` | built request, checksum 0x5D |
| T2 100 % on battery (measured, user's case) | `13 4A 01 00 02 64 01 00 00 00 00 00 00 00 00 00 00 00 00 C5` | accepted; level 100; discharging (not charging) |
| T3 97 % on battery (captured) | `13 4A 01 00 02 61 01 00 00 00 00 00 00 00 00 00 00 00 00 C2` | accepted; level 97; discharging |
| T4 cable in (captured) | `13 4A 01 00 02 64 10 00 00 00 00 00 00 00 00 00 00 00 00 D4` | accepted; charging, **no level** (100 is pinned) |
| T5 55 % (constructed from a captured `0x37` sample [S4]; byte 6 assumed `01`) | `13 4A 01 00 02 37 01 00 00 00 00 00 00 00 00 00 00 00 00 98` | accepted; level 55 |
| T6 high bit on command (constructed) | `13 CA 01 00 02 61 01 00 00 00 00 00 00 00 00 00 00 00 00 42` | accepted as battery reply (mask 0x7F), level 97 |
| T7 unrelated status push (captured) | `13 0A 01 00 04 05 64 01 00 00 00 00 00 00 00 00 00 00 00 8C` | rejected (command 0x0A); keep waiting |
| T8 echo of request | T1 or `13 4A 01 00 00 00 ... 5E` | rejected (`b[4]==0`, no payload) |
| T9 bad checksum (constructed) | T2 with last byte `C4` | rejected |
| T10 level 0 (constructed) | `13 4A 01 00 02 00 01 00 00 00 00 00 00 00 00 00 00 00 00 61` | valid frame but **no reading** (level out of 1..100) |
| T11 unknown state (constructed) | `13 4A 01 00 02 61 02 00 00 00 00 00 00 00 00 00 00 00 00 C3` | valid frame, **no reading** (unseen state) |

Checks: T2 = 0x13+0x4A+0x01+0x02+0x64+0x01 = 0xC5; T3 = ...+0x61+0x01 = 0xC2; T4 = ...+0x64+0x10 = 0xD4; T7 = 0x13+0x0A+0x01+0x04+0x05+0x64+0x01 = 0x8C; T5 = 0x98; T6 = 0x42; T10 = 0x61; T11 = 0xC3.

Fake-device tests worth having (all behaviours observed on hardware): silent-then-answer (retry), always silent (no reading/no error), status frame arriving before the reply, stale reply drained before asking, unknown product id refused without opening.

## 9. Read-only probes an implementer should run on the real receiver (we did not run any hardware)

1. Enumerate HID; confirm `3554:FA09` has a collection with usage page `0xFF02`, usage `0x0002`, input/output report length 20, and a feature-only `0xFF04` length 8 (do not write to it).
2. Send T1, log every inbound report for 500 ms: expect possibly an echo/status push, then a T2-shaped reply with the keyboard on. Repeat with `01 00` bytes 2..3 variant (checksum 0x5E) to learn if the receiver cares.
3. Query 5 times spaced 1 s, then 3 back-to-back, to confirm the back-to-back miss.
4. Leave the keyboard idle for the sleep timeout (minutes) and query: record silent vs answered, and time to wake.
5. Plug the keyboard's USB cable with 2.4G link up: record `b[5]`, `b[6]` (expect 0x10, level 100), and byte values once fully charged.
6. Switch the keyboard off: confirm silence on both attempts; switch on: record time until answered.

## 10. Other AULA devices (**unverified on hardware**: only `3554:FA09` available)

Only one permissive source documents another AULA device.

### 10.1 AULA SC580SE mouse receiver (`248D:5B5F`) [S6, MIT]

| Item | Value |
|---|---|
| Collection | usage page `0xFF00`, usage `0x0001`, 33-byte **feature** report (report id `0x0C`) |
| Request | `SetFeature`: `0C 01 20 00 SS 00 ...` (33 bytes), `SS` = sequence counter 1..255 (wraps to 1) |
| Read | wait ~10 ms, `GetFeature` with `b[0]=0x0C`; poll up to 5 times, ~10 ms apart; up to 3 request attempts (30 ms between failed sets) |
| Accept reply when | `b[0]==0x0C`, `b[2]==0x20`, `b[3]==0x00`, bytes 8..11 == `4D 30 35 37` ("M057"), `b[0x0F]==0x25` (sensor id of SC580SE), `b[0x12] <= 100`, `b[0x13] <= 2` |
| Level | `b[0x12]` percent |
| Charge state | `b[0x13]`: 0 discharging, 1 charging, 2 full (full => show 100) |
| Mouse awake | `b[0x15] != 0` |
| Absent / asleep | no valid reply after all attempts, or `b[0x15]==0` => asleep/offline |
Source states the format was recovered from the official AULA driver; only status commands are used. Whether other SC580 variants use the same sensor id is unknown. SC580/SC580X on other USB ids (`088D:062E`, `089D:062F`) appear only in excluded GPL material: no permissive source.

### 10.2 Everything else: no clean source

The AULA 8K receiver (`320F:22A0`, X9 Ultra / V9 mice), AULA HERO 68 Air (`372E:106C`), AULA F108 Pro / F87 Pro V2 / F99 MAX on SONiX dongles (`05AC:024F`, `0C45:FEFE`), and the F75 Max / MCHOSE-model identification command (`13 05 ...`) are documented only in GPL or unlicensed material: **not specified here**. See Open questions.

## Open questions (no clean source)

1. Request bytes 2..3: `00 00` [S1/S2 measured working, checksum 5D] vs `01 00` [S4, checksum 5E]. Both reportedly answered; unknown whether the receiver ignores them. Probe 2 settles it. Default recommendation: `00 00`.
2. Meaning of byte 6 value `0x10`: [S1][S2] measured "cable in, level pinned 100"; [S5] says a full, **unplugged** keyboard reports `0x10` (claims plain `bool(byte6)` looks like charging while discharging). The two cannot both hold for "cable only". Until probe 5 resolves it, map `0x10` to "plugged/charging-or-full, level unknown" and never show a percent for it.
3. Is there a state byte value for "full on cable" distinct from `0x10`? Not documented (S2 risk note).
4. Level validity rule 1..100 is stated by [S1][S2]; [S1] cites another project as origin for the rule (see sources file, provenance flag). Independent justification: 0 % is never a legitimate reply from a live keyboard (observed echo/empty frames read 0), so rejecting 0 is conservative.
5. What the pushed `0x0A` status frame carries (`...04 05 64 01...`), and exact semantics of its fields: unknown, ignore it.
6. How to tell which keyboard is behind `3554:FA09` (AULA F75 vs MCHOSE/Redragon models): a model query exists but no permissive byte-level source. Do not rely on it; label by the receiver or by user config.
7. Sleep timer / wake behaviour of the keyboard (how long it dozes; whether a query wakes it): only qualitative statements in [S2][S5].
8. Whether the first query after a link-up always needs the retry: [S3] says a silent first answer is not the normal case; keep the retry anyway.
9. Linux hidraw behaviour (reply without extra leading byte) is expected but untested on hardware [S2].
10. AULA devices listed in 10.2.

## Measured on hardware: reply latency
On 3554:FA09 a cold (dozing) keyboard answered after 1.2 to 5 s of requests repeated every 700 ms, and 9 requests in 6 s
once got no reply; a single request with a 2.5 s wait often got none. The driver therefore repeats the request every
700 ms for up to 7 s per poll and returns on the first valid reply. Sibling HID collections held open made no difference.
