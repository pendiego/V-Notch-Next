//! On-device speech-to-text (voice typing): pinned assets, on-disk layout and audio/text helpers.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// A pinned downloadable file.
#[derive(Debug, Clone, Copy)]
pub struct Asset {
    /// File name on disk.
    pub file_name: &'static str,
    /// Download URL.
    pub url: &'static str,
    /// Lowercase hex SHA-256 of the file.
    pub sha256: &'static str,
    /// Exact size in bytes.
    pub size_bytes: u64,
}

/// The whisper.cpp Windows CPU build.
pub const ENGINE: Asset = Asset {
    file_name: "whisper-bin-x64.zip",
    url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
    size_bytes: 9_168_428,
};
/// Folder inside the engine zip that holds the files.
pub const ENGINE_ZIP_PREFIX: &str = "Release/";
/// Engine files extracted from the zip, without the prefix.
pub const ENGINE_FILES: &[&str] = &[
    "whisper-cli.exe",
    "whisper.dll",
    "ggml.dll",
    "ggml-base.dll",
    "ggml-cpu-alderlake.dll",
    "ggml-cpu-cannonlake.dll",
    "ggml-cpu-cascadelake.dll",
    "ggml-cpu-haswell.dll",
    "ggml-cpu-icelake.dll",
    "ggml-cpu-sandybridge.dll",
    "ggml-cpu-skylakex.dll",
    "ggml-cpu-sse42.dll",
    "ggml-cpu-x64.dll",
];
/// The speech command-line executable inside the engine folder.
pub const CLI_EXE: &str = "whisper-cli.exe";
/// A Whisper model the user can pick, quantized for the CPU build.
#[derive(Debug, Clone, Copy)]
pub struct SpeechModel {
    /// Settings id.
    pub id: &'static str,
    /// Display name (a product name, not translated).
    pub name: &'static str,
    /// The model file.
    pub asset: Asset,
}

/// Hugging Face folder the models come from, pinned to one commit of `ggerganov/whisper.cpp`.
macro_rules! hf_model {
    ($file:literal) => {
        concat!(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/",
            $file
        )
    };
}

/// The models offered, smallest first. Bigger ones are more accurate and slower.
pub const MODELS: &[SpeechModel] = &[
    SpeechModel {
        id: "tiny",
        name: "Tiny",
        asset: Asset {
            file_name: "ggml-tiny-q5_1.bin",
            url: hf_model!("ggml-tiny-q5_1.bin"),
            sha256: "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7",
            size_bytes: 32_152_673,
        },
    },
    SpeechModel {
        id: "base",
        name: "Base",
        asset: Asset {
            file_name: "ggml-base-q5_1.bin",
            url: hf_model!("ggml-base-q5_1.bin"),
            sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
            size_bytes: 59_707_625,
        },
    },
    SpeechModel {
        id: "small",
        name: "Small",
        asset: Asset {
            file_name: "ggml-small-q5_1.bin",
            url: hf_model!("ggml-small-q5_1.bin"),
            sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
            size_bytes: 190_085_487,
        },
    },
    SpeechModel {
        id: "medium",
        name: "Medium",
        asset: Asset {
            file_name: "ggml-medium-q5_0.bin",
            url: hf_model!("ggml-medium-q5_0.bin"),
            sha256: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
            size_bytes: 539_212_467,
        },
    },
    SpeechModel {
        id: "large-v3-turbo",
        name: "Large v3 Turbo",
        asset: Asset {
            file_name: "ggml-large-v3-turbo-q5_0.bin",
            url: hf_model!("ggml-large-v3-turbo-q5_0.bin"),
            sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
            size_bytes: 574_041_195,
        },
    },
];
/// Model selected by default: the best accuracy for its speed on a typical CPU.
pub const DEFAULT_MODEL: &str = "small";

/// The catalog model with settings id `id` (trimmed, case-insensitive), else the default one.
#[must_use]
pub fn model(id: &str) -> &'static SpeechModel {
    let id = id.trim();
    MODELS
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(id))
        .or_else(|| MODELS.iter().find(|m| m.id == DEFAULT_MODEL))
        .unwrap_or(&MODELS[0])
}
/// Folder name under the V-Notch local data folder.
pub const DIR_NAME: &str = "speech";
/// File written once the engine is unpacked; models need no marker because they are renamed into place only after
/// their checksum matched.
pub const INSTALLED_MARKER: &str = "installed.txt";
/// Sample rate Whisper expects.
pub const SAMPLE_RATE: u32 = 16_000;
/// Default global shortcut.
pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+Shift+D";
/// Longest single recording in seconds.
pub const MAX_RECORDING_SECS: u32 = 300;
/// `(code, endonym)` pairs; `auto` has no endonym because the UI labels it.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("auto", ""),
    ("en", "English"),
    ("pt", "Português"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("ru", "Русский"),
    ("tr", "Türkçe"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("zh", "中文"),
    ("ar", "العربية"),
    ("hi", "हिन्दी"),
    ("id", "Bahasa Indonesia"),
    ("vi", "Tiếng Việt"),
];

/// Bytes an install of `model` downloads when nothing is on disk yet.
#[must_use]
pub const fn download_bytes(model: &SpeechModel) -> u64 {
    ENGINE.size_bytes + model.asset.size_bytes
}

/// Where one model's files stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallState {
    /// Nothing, or only part of the files, is installed.
    Missing,
    /// The files are downloading; `done` of `total` bytes so far.
    Downloading {
        /// Bytes fetched so far.
        done: u64,
        /// Bytes the whole download takes.
        total: u64,
    },
    /// Engine and model are installed and verified.
    Installed,
    /// The last install of this model failed; the text is the i18n key of the reason.
    Failed(&'static str),
}

/// The state of model `id`: downloading only when the running install fetches this model (`running` is its id,
/// bytes done and total), failed only when the last failure was this model's, otherwise what `installed` finds on
/// disk. A failed or running install of another model leaves an installed one usable.
#[must_use]
pub fn resolve_state(
    id: &str,
    running: Option<(&str, u64, u64)>,
    failed: Option<(&str, &'static str)>,
    installed: impl FnOnce() -> bool,
) -> InstallState {
    match (running, failed) {
        (Some((run_id, done, total)), _) if run_id == id => {
            InstallState::Downloading { done, total }
        }
        (_, Some((fail_id, key))) if fail_id == id => InstallState::Failed(key),
        _ if installed() => InstallState::Installed,
        _ => InstallState::Missing,
    }
}

/// Maps a language code (trimmed, case-insensitive) to a known code, else `auto`.
#[must_use]
pub fn normalize_language(code: &str) -> &'static str {
    let code = code.trim();
    LANGUAGES
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(code))
        .map_or("auto", |(c, _)| c)
}

/// Where the speech engine and model live on disk.
#[derive(Debug, Clone)]
pub struct Layout {
    root: PathBuf,
}

impl Layout {
    /// Creates a layout rooted at the speech folder.
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The speech folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Folder holding the extracted engine files.
    #[must_use]
    pub fn engine_dir(&self) -> PathBuf {
        self.root.join("engine-b5907")
    }

    /// Path of the speech executable.
    #[must_use]
    pub fn cli_path(&self) -> PathBuf {
        self.engine_dir().join(CLI_EXE)
    }

    /// Path of `model`'s file.
    #[must_use]
    pub fn model_path(&self, model: &SpeechModel) -> PathBuf {
        self.root.join(model.asset.file_name)
    }

    /// Path of the engine marker.
    #[must_use]
    pub fn marker_path(&self) -> PathBuf {
        self.root.join(INSTALLED_MARKER)
    }

    /// True when the marker and every engine file exist.
    #[must_use]
    pub fn engine_installed(&self) -> bool {
        let dir = self.engine_dir();
        self.marker_path().is_file() && ENGINE_FILES.iter().all(|f| dir.join(f).is_file())
    }

    /// True when `model`'s file has its exact size.
    #[must_use]
    pub fn model_installed(&self, model: &SpeechModel) -> bool {
        std::fs::metadata(self.model_path(model)).is_ok_and(|m| m.len() == model.asset.size_bytes)
    }

    /// True when the engine and `model` are both in place.
    #[must_use]
    pub fn is_installed(&self, model: &SpeechModel) -> bool {
        self.engine_installed() && self.model_installed(model)
    }

    /// Whether any catalog model is on disk.
    #[must_use]
    pub fn any_model_installed(&self) -> bool {
        MODELS.iter().any(|m| self.model_installed(m))
    }
}

/// Averages channels and linearly resamples interleaved `f32` audio to 16 kHz mono `i16`.
#[must_use]
pub fn to_mono_16k(interleaved: &[f32], channels: usize, rate: u32) -> Vec<i16> {
    if channels == 0 || rate == 0 {
        return Vec::new();
    }
    #[allow(clippy::cast_precision_loss, reason = "channel counts are tiny")]
    let div = channels as f32;
    let mono: Vec<f32> = interleaved
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / div)
        .collect();
    if mono.is_empty() {
        return Vec::new();
    }
    let step = f64::from(rate) / f64::from(SAMPLE_RATE);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "output length is bounded by the input length"
    )]
    let out_len = (mono.len() as f64 / step).floor() as usize;
    (0..out_len).map(|i| resample_at(&mono, i, step)).collect()
}

/// Output sample `i` of `mono` resampled by `step` input samples per output sample, as a clamped `i16`. Downsampling
/// averages the input samples the output one covers, which keeps content above 8 kHz from folding back into the
/// speech band; upsampling interpolates linearly.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "positions are within the input length; the value is clamped to the i16 range"
)]
fn resample_at(mono: &[f32], i: usize, step: f64) -> i16 {
    let pos = i as f64 * step;
    let idx = pos as usize;
    let value = if step > 1.0 {
        let end = (((i + 1) as f64 * step) as usize).clamp(idx + 1, mono.len());
        let window = &mono[idx..end];
        window.iter().sum::<f32>() / window.len() as f32
    } else {
        let cur = mono[idx];
        let next = mono.get(idx + 1).copied().unwrap_or(cur);
        cur + (next - cur) * (pos - pos.floor()) as f32
    };
    (value.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Builds a 44-byte-header PCM16 mono 16 kHz WAV file.
#[must_use]
pub fn wav_bytes(samples: &[i16]) -> Vec<u8> {
    let data_len = u32::try_from(samples.len().saturating_mul(2)).unwrap_or(u32::MAX - 36);
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Command-line arguments for one transcription run.
#[must_use]
#[allow(
    clippy::too_many_arguments,
    reason = "signature fixed by the shared speech contract"
)]
pub fn cli_args(
    model: &Path,
    wav: &Path,
    out_base: &Path,
    language: &str,
    threads: usize,
) -> Vec<OsString> {
    vec![
        "-m".into(),
        model.into(),
        "-f".into(),
        wav.into(),
        "-l".into(),
        normalize_language(language).into(),
        "-t".into(),
        threads.max(1).to_string().into(),
        "-nt".into(),
        "-np".into(),
        "-otxt".into(),
        "-of".into(),
        out_base.into(),
    ]
}

fn is_tag_only(line: &str) -> bool {
    let b = line.as_bytes();
    match (b.first(), b.last()) {
        (Some(b'['), Some(b']')) | (Some(b'('), Some(b')')) | (Some(b'*'), Some(b'*')) => {
            b.len() >= 2
        }
        _ => false,
    }
}

/// Removes non-speech tags such as `[BLANK_AUDIO]` and joins the remaining lines with single spaces.
#[must_use]
pub fn clean_transcript(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !is_tag_only(l))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::assert_is_empty,
    clippy::format_collect,
    reason = "test fixtures"
)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vnotch-speech-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("tempdir");
        d
    }

    #[test]
    fn wav_header_is_exact() {
        let w = wav_bytes(&[1, -2, 3]);
        assert_eq!(w.len(), 44 + 6);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 36 + 6);
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes(w[20..22].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(w[22..24].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(w[28..32].try_into().unwrap()), 32_000);
        assert_eq!(u16::from_le_bytes(w[32..34].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(w[34..36].try_into().unwrap()), 16);
        assert_eq!(&w[36..40], b"data");
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
        assert_eq!(i16::from_le_bytes(w[46..48].try_into().unwrap()), -2);
    }

    #[test]
    fn mono_16k_resamples_and_averages() {
        let input: Vec<f32> = (0..4800).flat_map(|_| [0.5_f32, -0.25]).collect();
        let out = to_mono_16k(&input, 2, 48_000);
        assert_eq!(out.len(), 1600);
        let want = (0.125_f32 * 32767.0).round() as i16;
        assert!(out.iter().all(|&s| s == want));
        assert_eq!(to_mono_16k(&[0.1; 10], 1, 16_000).len(), 10);
        assert!(to_mono_16k(&input, 0, 48_000).is_empty());
        assert!(to_mono_16k(&input, 2, 0).is_empty());
        assert_eq!(to_mono_16k(&[2.0, -2.0], 1, 16_000), vec![32767, -32767]);
    }

    #[test]
    fn downsampling_does_not_fold_a_16_khz_tone_into_dc() {
        // cos at 16 kHz sampled at 48 kHz: 1, -0.5, -0.5, ... Taking every third sample would give a full-scale DC.
        let input: Vec<f32> = (0..4800).map(|k| [1.0, -0.5, -0.5][k % 3]).collect();
        let out = to_mono_16k(&input, 1, 48_000);
        assert_eq!(out.len(), 1600);
        assert!(out.iter().all(|&s| s.abs() <= 1), "{:?}", &out[..4]);
    }

    #[test]
    fn clean_transcript_strips_tags() {
        assert_eq!(clean_transcript(" [BLANK_AUDIO]\n"), "");
        assert_eq!(clean_transcript(" [Music]\n (silence)\n *laughs*"), "");
        assert_eq!(
            clean_transcript("  Hello   there.\n [BLANK_AUDIO]\n  how are (you)?  \n"),
            "Hello there. how are (you)?"
        );
    }

    #[test]
    fn cli_args_exact() {
        let a = cli_args(
            Path::new("m.bin"),
            Path::new("a.wav"),
            Path::new("out"),
            "PT",
            0,
        );
        let want: Vec<OsString> = [
            "-m", "m.bin", "-f", "a.wav", "-l", "pt", "-t", "1", "-nt", "-np", "-otxt", "-of",
            "out",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        assert_eq!(a, want);
    }

    #[test]
    fn language_normalizes() {
        assert_eq!(normalize_language("xx"), "auto");
        assert_eq!(normalize_language(""), "auto");
        assert_eq!(normalize_language(" PT "), "pt");
    }

    #[test]
    fn another_models_install_leaves_an_installed_model_usable() {
        let failed = Some(("large-v3-turbo", "speech.install.failed"));
        // Small is installed; a Turbo download fails, then the user switches back to Small.
        assert_eq!(
            resolve_state("small", None, failed, || true),
            InstallState::Installed
        );
        assert_eq!(
            resolve_state("large-v3-turbo", None, failed, || false),
            InstallState::Failed("speech.install.failed")
        );
        let running = Some(("medium", 10, 100));
        assert_eq!(
            resolve_state("small", running, None, || true),
            InstallState::Installed
        );
        assert_eq!(
            resolve_state("medium", running, None, || false),
            InstallState::Downloading {
                done: 10,
                total: 100
            }
        );
        assert_eq!(
            resolve_state("tiny", running, failed, || false),
            InstallState::Missing
        );
    }
    #[test]
    fn model_lookup_falls_back_to_default() {
        assert_eq!(model("tiny").id, "tiny");
        assert_eq!(model(" Large-V3-Turbo ").id, "large-v3-turbo");
        assert_eq!(model("").id, DEFAULT_MODEL);
        assert_eq!(model("huge").id, DEFAULT_MODEL);
        let mut files: Vec<_> = MODELS.iter().map(|m| m.asset.file_name).collect();
        files.sort_unstable();
        files.dedup();
        assert_eq!(files.len(), MODELS.len(), "two models share a file");
    }

    #[test]
    fn layout_install_detection() {
        let root = tmp("layout");
        let l = Layout::new(root.clone());
        let small = model("small");
        let tiny = model("tiny");
        assert!(!l.is_installed(small));
        std::fs::create_dir_all(l.engine_dir()).unwrap();
        for f in ENGINE_FILES {
            std::fs::write(l.engine_dir().join(f), b"x").unwrap();
        }
        let file = std::fs::File::create(l.model_path(small)).unwrap();
        file.set_len(small.asset.size_bytes).unwrap();
        assert!(!l.is_installed(small), "marker missing");
        std::fs::write(l.marker_path(), b"ok").unwrap();
        assert!(l.is_installed(small));
        assert!(!l.is_installed(tiny), "only small is on disk");
        assert!(l.any_model_installed());
        std::fs::File::create(l.model_path(small))
            .unwrap()
            .set_len(5)
            .unwrap();
        assert!(!l.is_installed(small), "wrong model size");
        assert!(!l.any_model_installed());
        std::fs::File::create(l.model_path(small))
            .unwrap()
            .set_len(small.asset.size_bytes)
            .unwrap();
        std::fs::remove_file(l.engine_dir().join("ggml.dll")).unwrap();
        assert!(!l.is_installed(small), "engine file missing");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "downloads the engine and every model, ~1.4 GB"]
    fn speech_assets_match_pins() {
        let dir = tmp("assets");
        for asset in std::iter::once(ENGINE).chain(MODELS.iter().map(|m| m.asset)) {
            let path = dir.join(asset.file_name);
            let st = std::process::Command::new("curl")
                .args(["-fsSL", "-o"])
                .arg(&path)
                .arg(asset.url)
                .status()
                .unwrap();
            assert!(st.success(), "download {}", asset.url);
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(bytes.len() as u64, asset.size_bytes, "{}", asset.file_name);
            let hex: String = Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(hex, asset.sha256, "{}", asset.file_name);
            if asset.file_name != ENGINE.file_name {
                std::fs::remove_file(&path).unwrap();
            }
        }
        let mut zip =
            zip::ZipArchive::new(std::fs::File::open(dir.join(ENGINE.file_name)).unwrap()).unwrap();
        for f in ENGINE_FILES {
            assert!(
                zip.by_name(&format!("{ENGINE_ZIP_PREFIX}{f}")).is_ok(),
                "zip entry {f}"
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
