//! Hydra Launcher downloads from its local LevelDB database (`%APPDATA%\hydralauncher-native\hydra-db`).
//!
//! The database is read without opening it: the running Hydra holds its LevelDB lock, so V-Notch parses the
//! immutable `.ldb` tables and the append-only `.log` records straight from the files. Only the download records and
//! game titles are kept; the rest of the database is skipped as it is scanned.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

/// An active Hydra download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HydraDownload {
    /// The record id (`shop:objectId`).
    pub id: String,
    /// The game's name, from its downloaded folder or its library record.
    pub name: String,
    /// Bytes downloaded so far.
    pub done_bytes: u64,
    /// The total size, when Hydra knows it.
    pub total_bytes: Option<u64>,
}

#[derive(Clone)]
struct DbEntry {
    seq: u64,
    val: Option<Vec<u8>>,
}

/// Returns the active Hydra download in the database folder `dir`, choosing the newest one when several exist.
pub fn active_download(dir: &Path) -> Option<HydraDownload> {
    let records = read_database(dir);
    select_active(&records)
}

/// The active download among the records read from the database.
fn select_active(records: &HashMap<String, DbEntry>) -> Option<HydraDownload> {
    let mut best: Option<(f64, HydraDownload)> = None;
    for (key, entry) in records {
        let Some(suffix) = key.strip_prefix("!downloads!") else {
            continue;
        };
        let Some(value) = entry.val.as_deref() else {
            continue;
        };
        let Ok(json) = serde_json::from_slice::<Value>(value) else {
            continue;
        };
        if !is_active(&json) {
            continue;
        }
        let shop = json.get("shop").and_then(Value::as_str).unwrap_or_default();
        let object_id = json
            .get("objectId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let folder = json
            .get("folderName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let title = records
            .get(&format!("!games!{shop}:{object_id}"))
            .and_then(|game| game.val.as_deref())
            .and_then(|value| serde_json::from_slice::<Value>(value).ok())
            .and_then(|game| {
                game.get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
            });
        let name = folder
            .map(str::to_owned)
            .or(title)
            .unwrap_or_else(|| object_id.to_owned());
        let done_bytes = number(&json, "bytesDownloaded").map_or(0, bytes);
        let total_bytes = number(&json, "fileSize")
            .filter(|size| *size > 0.0)
            .map(bytes);
        let timestamp = number(&json, "timestamp").unwrap_or(0.0);
        let download = HydraDownload {
            id: suffix.to_owned(),
            name,
            done_bytes,
            total_bytes,
        };
        if best.as_ref().is_none_or(|(latest, _)| timestamp >= *latest) {
            best = Some((timestamp, download));
        }
    }
    best.map(|(_, download)| download)
}

fn is_active(record: &Value) -> bool {
    let status = record
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let extracting = record
        .get("extracting")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    status == "active" || status == "extracting" || extracting
}

fn number(record: &Value, key: &str) -> Option<f64> {
    record
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "byte counts are non-negative and fit a u64 for any real download"
)]
fn bytes(value: f64) -> u64 {
    value.max(0.0) as u64
}

/// Reads the current values of the download and game keys from the `.ldb` tables and `.log` records in `dir`.
fn read_database(dir: &Path) -> HashMap<String, DbEntry> {
    let mut out = HashMap::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(data) = fs::read(&path) else {
            continue;
        };
        if name.ends_with(".ldb") || name.ends_with(".sst") {
            let _ = read_table(&data, &mut out);
        } else if name.ends_with(".log") {
            read_log(&data, &mut out);
        }
    }
    out
}

fn varint(data: &[u8], pos: &mut usize) -> Option<u64> {
    let mut out = 0u64;
    let mut shift = 0u32;
    while *pos < data.len() && shift < 64 {
        let byte = data[*pos];
        *pos += 1;
        out |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(out);
        }
        shift += 7;
    }
    None
}

fn handle(data: &[u8], pos: &mut usize) -> Option<(usize, usize)> {
    let offset = usize::try_from(varint(data, pos)?).ok()?;
    let size = usize::try_from(varint(data, pos)?).ok()?;
    Some((offset, size))
}

/// Calls `f` for every key and value in a LevelDB block.
fn block_entries(block: &[u8], mut f: impl FnMut(&[u8], &[u8])) -> Option<()> {
    if block.len() < 4 {
        return None;
    }
    let count = u32::from_le_bytes(block[block.len() - 4..].try_into().ok()?) as usize;
    let restarts = count.checked_add(1)?.checked_mul(4)?;
    let end = block.len().checked_sub(restarts)?;
    let mut pos = 0usize;
    let mut prev: Vec<u8> = Vec::new();
    while pos < end {
        let shared = usize::try_from(varint(block, &mut pos)?).ok()?;
        let non_shared = usize::try_from(varint(block, &mut pos)?).ok()?;
        let value_len = usize::try_from(varint(block, &mut pos)?).ok()?;
        if shared > prev.len() || pos.checked_add(non_shared)?.checked_add(value_len)? > end {
            return None;
        }
        let mut key = Vec::with_capacity(shared + non_shared);
        key.extend_from_slice(&prev[..shared]);
        key.extend_from_slice(&block[pos..pos + non_shared]);
        pos += non_shared;
        let value = &block[pos..pos + value_len];
        pos += value_len;
        f(&key, value);
        prev = key;
    }
    Some(())
}

fn read_block(file: &[u8], (offset, size): (usize, usize)) -> Option<Vec<u8>> {
    let end = offset.checked_add(size)?;
    if end + 5 > file.len() {
        return None;
    }
    let data = &file[offset..end];
    match file[end] {
        0 => Some(data.to_vec()),
        1 => snap::raw::Decoder::new().decompress_vec(data).ok(),
        _ => None,
    }
}

fn relevant(key: &str) -> bool {
    key.starts_with("!downloads!") || key.starts_with("!games!")
}

fn apply(out: &mut HashMap<String, DbEntry>, key: &str, seq: u64, val: Option<Vec<u8>>) {
    if relevant(key) && out.get(key).is_none_or(|entry| seq >= entry.seq) {
        out.insert(key.to_owned(), DbEntry { seq, val });
    }
}

/// Reads one `.ldb`/`.sst` table's download and game keys into `out`.
fn read_table(file: &[u8], out: &mut HashMap<String, DbEntry>) -> Option<()> {
    if file.len() < 48 {
        return None;
    }
    let footer = &file[file.len() - 48..];
    if footer[40..48] != [0x57, 0xfb, 0x80, 0x8b, 0x24, 0x75, 0x47, 0xdb] {
        return None;
    }
    let mut footer_pos = 0usize;
    let _meta = handle(footer, &mut footer_pos)?;
    let index = handle(footer, &mut footer_pos)?;
    let index_block = read_block(file, index)?;
    let mut blocks = Vec::new();
    block_entries(&index_block, |_key, value| {
        let mut pos = 0usize;
        if let Some(block) = handle(value, &mut pos) {
            blocks.push(block);
        }
    })?;
    for block in blocks {
        let Some(block) = read_block(file, block) else {
            continue;
        };
        let _ = block_entries(&block, |key, value| {
            if key.len() < 8 {
                return;
            }
            let Ok(tag_bytes) = key[key.len() - 8..].try_into() else {
                return;
            };
            let tag = u64::from_le_bytes(tag_bytes);
            let kind = (tag & 0xff) as u8;
            let seq = tag >> 8;
            let Ok(user_key) = std::str::from_utf8(&key[..key.len() - 8]) else {
                return;
            };
            if kind == 1 {
                apply(out, user_key, seq, Some(value.to_vec()));
            } else if kind == 0 {
                apply(out, user_key, seq, None);
            }
        });
    }
    Some(())
}

fn process_batch(batch: &[u8], out: &mut HashMap<String, DbEntry>) {
    if batch.len() < 12 {
        return;
    }
    let seq = u64::from_le_bytes(batch[0..8].try_into().unwrap_or_default());
    let count = u32::from_le_bytes(batch[8..12].try_into().unwrap_or_default());
    let mut pos = 12usize;
    for index in 0..count {
        if pos >= batch.len() {
            break;
        }
        let kind = batch[pos];
        pos += 1;
        let Some(key_len) = varint(batch, &mut pos).and_then(|value| usize::try_from(value).ok())
        else {
            break;
        };
        if pos + key_len > batch.len() {
            break;
        }
        let key = String::from_utf8_lossy(&batch[pos..pos + key_len]).into_owned();
        pos += key_len;
        if kind == 1 {
            let Some(value_len) =
                varint(batch, &mut pos).and_then(|value| usize::try_from(value).ok())
            else {
                break;
            };
            if pos + value_len > batch.len() {
                break;
            }
            let value = batch[pos..pos + value_len].to_vec();
            pos += value_len;
            apply(out, &key, seq + u64::from(index), Some(value));
        } else if kind == 0 {
            apply(out, &key, seq + u64::from(index), None);
        }
    }
}

/// Reads a LevelDB write-ahead log's records into `out`; a partial tail record is ignored.
fn read_log(data: &[u8], out: &mut HashMap<String, DbEntry>) {
    let mut accumulated: Vec<u8> = Vec::new();
    let mut in_fragment = false;
    for block in data.chunks(32_768) {
        let mut pos = 0usize;
        while pos + 7 <= block.len() {
            let len = u16::from_le_bytes([block[pos + 4], block[pos + 5]]) as usize;
            let kind = block[pos + 6];
            if kind == 0 || pos + 7 + len > block.len() {
                break;
            }
            let payload = &block[pos + 7..pos + 7 + len];
            match kind {
                1 => {
                    process_batch(payload, out);
                    accumulated.clear();
                    in_fragment = false;
                }
                2 => {
                    accumulated.clear();
                    accumulated.extend_from_slice(payload);
                    in_fragment = true;
                }
                3 => {
                    if in_fragment {
                        accumulated.extend_from_slice(payload);
                    }
                }
                4 => {
                    if in_fragment {
                        accumulated.extend_from_slice(payload);
                        process_batch(&accumulated, out);
                    }
                    accumulated.clear();
                    in_fragment = false;
                }
                _ => {
                    accumulated.clear();
                    in_fragment = false;
                }
            }
            pos += 7 + len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_varint(out: &mut Vec<u8>, mut value: u64) {
        while value >= 0x80 {
            out.push((value as u8) | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }

    fn block(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (key, value) in entries {
            out.push(0);
            push_varint(&mut out, key.len() as u64);
            push_varint(&mut out, value.len() as u64);
            out.extend_from_slice(key);
            out.extend_from_slice(value);
        }
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out
    }

    fn block_with_trailer(mut block: Vec<u8>) -> Vec<u8> {
        block.extend_from_slice(&[0, 0, 0, 0, 0]);
        block
    }

    fn internal(user_key: &str, seq: u64, kind: u8) -> Vec<u8> {
        let mut key = user_key.as_bytes().to_vec();
        key.extend_from_slice(&((seq << 8) | u64::from(kind)).to_le_bytes());
        key
    }

    fn table(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
        let mut file = block_with_trailer(block(entries));
        let data_handle = {
            let mut out = Vec::new();
            push_varint(&mut out, 0);
            push_varint(&mut out, (file.len() - 5) as u64);
            out
        };
        let index_block = block(&[(b"sep", &data_handle)]);
        let index_offset = file.len();
        let index_size = index_block.len();
        file.extend_from_slice(&block_with_trailer(index_block));
        let mut footer = Vec::new();
        push_varint(&mut footer, 0);
        push_varint(&mut footer, 0);
        push_varint(&mut footer, index_offset as u64);
        push_varint(&mut footer, index_size as u64);
        footer.resize(40, 0);
        footer.extend_from_slice(&[0x57, 0xfb, 0x80, 0x8b, 0x24, 0x75, 0x47, 0xdb]);
        file.extend_from_slice(&footer);
        file
    }

    fn log_record(payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        out.push(1);
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn reads_download_keys_from_a_table_and_ignores_the_rest() {
        let old = br#"{"status":"paused"}"#;
        let new = br#"{"status":"active","bytesDownloaded":10,"fileSize":20}"#;
        let ignored = br#"{"title":"Other"}"#;
        let file = table(&[
            (&internal("!downloads!steam:1", 1, 1), old),
            (&internal("!downloads!steam:1", 2, 1), new),
            (&internal("!other!key", 3, 1), ignored),
        ]);
        let mut out = HashMap::new();
        read_table(&file, &mut out).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out["!downloads!steam:1"].val.as_deref(), Some(&new[..]));
    }

    #[test]
    fn a_log_record_overrides_a_table_entry() {
        let mut batch = Vec::new();
        batch.extend_from_slice(&20u64.to_le_bytes());
        batch.extend_from_slice(&1u32.to_le_bytes());
        batch.push(1);
        let key = b"!downloads!steam:1";
        push_varint(&mut batch, key.len() as u64);
        batch.extend_from_slice(key);
        let value = br#"{"status":"active"}"#;
        push_varint(&mut batch, value.len() as u64);
        batch.extend_from_slice(value);
        let log = log_record(&batch);
        let mut out = HashMap::new();
        out.insert(
            "!downloads!steam:1".to_owned(),
            DbEntry {
                seq: 10,
                val: Some(b"old".to_vec()),
            },
        );
        read_log(&log, &mut out);
        assert_eq!(out["!downloads!steam:1"].val.as_deref(), Some(&value[..]));
    }

    #[test]
    fn picks_the_newest_active_download_and_falls_back_to_the_library_title() {
        let mut records = HashMap::new();
        records.insert(
            "!downloads!steam:1".to_owned(),
            DbEntry {
                seq: 1,
                val: Some(
                    br#"{"shop":"steam","objectId":"1","status":"complete","timestamp":10}"#
                        .to_vec(),
                ),
            },
        );
        records.insert(
            "!downloads!steam:2".to_owned(),
            DbEntry {
                seq: 2,
                val: Some(
                    br#"{"shop":"steam","objectId":"2","status":"active","bytesDownloaded":29,"fileSize":100,"folderName":null,"timestamp":20}"#
                        .to_vec(),
                ),
            },
        );
        records.insert(
            "!games!steam:2".to_owned(),
            DbEntry {
                seq: 3,
                val: Some(br#"{"title":"Game Two"}"#.to_vec()),
            },
        );
        let download = select_active(&records).unwrap();
        assert_eq!(
            download,
            HydraDownload {
                id: "steam:2".to_owned(),
                name: "Game Two".to_owned(),
                done_bytes: 29,
                total_bytes: Some(100),
            }
        );
    }

    #[test]
    fn extracting_counts_as_an_active_download() {
        let mut records = HashMap::new();
        records.insert(
            "!downloads!steam:3".to_owned(),
            DbEntry {
                seq: 1,
                val: Some(
                    br#"{"shop":"steam","objectId":"3","status":"complete","extracting":true,"folderName":"Game Three"}"#
                        .to_vec(),
                ),
            },
        );
        let download = select_active(&records).unwrap();
        assert_eq!(download.name, "Game Three");
        assert_eq!(download.done_bytes, 0);
        assert_eq!(download.total_bytes, None);
    }
}
