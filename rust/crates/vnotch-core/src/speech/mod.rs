//! On-device speech-to-text (voice typing): pinned assets, on-disk layout and audio/text helpers.

pub mod topology;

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

/// Which speech engine runs the transcription.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// whisper.cpp on the CPU, the fallback that runs everywhere.
    WhisperCpp,
    /// Whisper via ggml Vulkan on any Vulkan 1.2+ hardware GPU (NVIDIA, AMD, Intel).
    WhisperVulkan,
    /// OpenVINO GenAI, which runs Whisper on an Intel NPU (or the CPU if the NPU fails).
    OpenVino,
}

impl Backend {
    /// The engine this backend downloads and runs.
    #[must_use]
    pub const fn engine(self) -> &'static Engine {
        match self {
            Self::WhisperCpp => &WHISPER_CPP,
            Self::WhisperVulkan => &WHISPER_VULKAN,
            Self::OpenVino => &OPENVINO,
        }
    }

    /// True when this backend uses ggml `.bin` model files (`WhisperCpp` and `WhisperVulkan`).
    #[must_use]
    pub const fn uses_ggml(self) -> bool {
        matches!(self, Self::WhisperCpp | Self::WhisperVulkan)
    }
}

/// A downloadable engine: one zip and the files taken from it.
#[derive(Debug, Clone, Copy)]
pub struct Engine {
    /// The zip.
    pub asset: Asset,
    /// Folder under the speech folder that holds the extracted files.
    pub dir_name: &'static str,
    /// Zip member paths; each is extracted flat under its base name.
    pub files: &'static [&'static str],
}

/// The whisper.cpp Windows CPU build.
pub const WHISPER_CPP: Engine = Engine {
    asset: Asset {
        file_name: "whisper-bin-x64.zip",
        url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
        sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
        size_bytes: 9_168_428,
    },
    dir_name: "engine-b5907",
    files: &[
        "Release/whisper-cli.exe",
        "Release/whisper.dll",
        "Release/ggml.dll",
        "Release/ggml-base.dll",
        "Release/ggml-cpu-alderlake.dll",
        "Release/ggml-cpu-cannonlake.dll",
        "Release/ggml-cpu-cascadelake.dll",
        "Release/ggml-cpu-haswell.dll",
        "Release/ggml-cpu-icelake.dll",
        "Release/ggml-cpu-sandybridge.dll",
        "Release/ggml-cpu-skylakex.dll",
        "Release/ggml-cpu-sse42.dll",
        "Release/ggml-cpu-x64.dll",
    ],
};

/// The Whisper.net 1.9.1 Windows x64 Vulkan build (ggml Vulkan + AVX2 CPU fallback).
pub const WHISPER_VULKAN: Engine = Engine {
    asset: Asset {
        file_name: "whisper.net.runtime.vulkan.1.9.1.nupkg",
        url: "https://api.nuget.org/v3-flatcontainer/whisper.net.runtime.vulkan/1.9.1/whisper.net.runtime.vulkan.1.9.1.nupkg",
        sha256: "25fbea771d8aaffc4588a1d6aa1345a7bbc74912a8ada895d1695bbacfc1135a",
        size_bytes: 36_867_136,
    },
    dir_name: "engine-vulkan-1.9.1",
    files: &[
        "build/win-x64/whisper.dll",
        "build/win-x64/ggml-whisper.dll",
        "build/win-x64/ggml-base-whisper.dll",
        "build/win-x64/ggml-cpu-whisper.dll",
        "build/win-x64/ggml-vulkan-whisper.dll",
    ],
};

/// Folder inside the OpenVINO GenAI zip that holds the runtime.
macro_rules! ov_zip {
    ($file:literal) => {
        concat!("openvino_genai_windows_2026.5.1.0_x86_64/runtime/", $file)
    };
}

/// The OpenVINO GenAI 2026.5.1 runtime. The list is the import closure of `openvino_genai_c.dll` plus the
/// DLLs it loads by name: the NPU and CPU plugins, the NPU compiler, the IR frontend and the tokenizers.
pub const OPENVINO: Engine = Engine {
    asset: Asset {
        file_name: "openvino_genai_windows_2026.5.1.0_x86_64.zip",
        url: "https://storage.openvinotoolkit.org/repositories/openvino_genai/packages/2026.5.1/windows/openvino_genai_windows_2026.5.1.0_x86_64.zip",
        sha256: "2b256746069443dacf4e90437ee824a6f0ae2a0ff691fefdda20f4df23aa3b64",
        size_bytes: 265_666_980,
    },
    dir_name: "openvino-2026.5.1",
    files: &[
        ov_zip!("bin/intel64/Release/openvino_genai_c.dll"),
        ov_zip!("bin/intel64/Release/openvino_genai.dll"),
        ov_zip!("bin/intel64/Release/openvino_gguf_frontend.dll"),
        ov_zip!("bin/intel64/Release/openvino_c.dll"),
        ov_zip!("bin/intel64/Release/openvino.dll"),
        ov_zip!("bin/intel64/Release/openvino_tokenizers.dll"),
        ov_zip!("bin/intel64/Release/openvino_ir_frontend.dll"),
        ov_zip!("bin/intel64/Release/openvino_intel_npu_plugin.dll"),
        ov_zip!("bin/intel64/Release/openvino_intel_npu_compiler_loader.dll"),
        ov_zip!("bin/intel64/Release/openvino_intel_npu_compiler.dll"),
        ov_zip!("bin/intel64/Release/openvino_intel_npu_vm_runtime.dll"),
        ov_zip!("bin/intel64/Release/openvino_intel_cpu_plugin.dll"),
        ov_zip!("3rdparty/tbb/bin/tbb12.dll"),
        ov_zip!("3rdparty/tbb/bin/tbbbind_2_5.dll"),
        ov_zip!("3rdparty/tbb/bin/tbbmalloc.dll"),
    ],
};

/// The speech command-line executable inside the whisper.cpp engine folder.
pub const CLI_EXE: &str = "whisper-cli.exe";
/// The Whisper C API library inside both `WHISPER_CPP` and `WHISPER_VULKAN` engine folders.
pub const WHISPER_DLL: &str = "whisper.dll";
/// The OpenVINO GenAI C API library inside the OpenVINO engine folder.
pub const GENAI_C_DLL: &str = "openvino_genai_c.dll";

/// The OpenVINO files of one Whisper model, an INT8 export pinned to one commit.
#[derive(Debug, Clone, Copy)]
pub struct OvModel {
    /// Folder under the speech folder, such as `whisper-small-int8-ov`.
    pub dir_name: &'static str,
    /// Every file of the folder; `file_name` is the name inside it.
    pub files: &'static [Asset],
}

impl OvModel {
    /// Total size of the files.
    #[must_use]
    pub const fn size_bytes(&self) -> u64 {
        let mut total = 0;
        let mut i = 0;
        while i < self.files.len() {
            total += self.files[i].size_bytes;
            i += 1;
        }
        total
    }
}

/// A Whisper model the user can pick, in the format of each backend.
#[derive(Debug, Clone, Copy)]
pub struct SpeechModel {
    /// Settings id.
    pub id: &'static str,
    /// Display name (a product name, not translated).
    pub name: &'static str,
    /// The quantized ggml file for whisper.cpp.
    pub asset: Asset,
    /// The OpenVINO export.
    pub ov: OvModel,
}

/// One file of `OpenVINO/whisper-<id>-int8-ov` at commit `$sha`.
macro_rules! ov_file {
    ($id:literal, $sha:literal, $name:literal, $hash:literal, $size:literal) => {
        Asset {
            file_name: $name,
            url: concat!(
                "https://huggingface.co/OpenVINO/whisper-",
                $id,
                "-int8-ov/resolve/",
                $sha,
                "/",
                $name
            ),
            sha256: $hash,
            size_bytes: $size,
        }
    };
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
        ov: OvModel {
            dir_name: "whisper-tiny-int8-ov",
            files: &[
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "added_tokens.json",
                    "9715fd2243b6f06a5858b5e32950d2853f73dd5bc201aafcf76f5082a2d8acd1",
                    34604
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "config.json",
                    "0fa6716cbf0b29c17170bd357c40392e4028839fddfe67ec15fc58a20315b567",
                    1320
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "generation_config.json",
                    "fc88d71574a6d528db596db83093f5ad56371518e78d3e117f77951356bc0419",
                    3742
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "merges.txt",
                    "2df2990a395e35e8dfbc7511e08c12d56018d8d04691e0133e5d63b21e154dc6",
                    493869
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "normalizer.json",
                    "bf1c507dc8724ca9cf9903640dacfb69dae2f00edee4f21ceba106a7392f26dd",
                    52666
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "openvino_config.json",
                    "a029ed680bfd4ec047e3efa398b917b72b7b1c089e96af1399da2a7b51264818",
                    443
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "openvino_decoder_model.bin",
                    "c107778fc23930d2f3cc36f8cad42f10b84a7cadb573f2dca76ce9277401f4c3",
                    29849907
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "openvino_decoder_model.xml",
                    "260490e8c546dfe3e9cee5068d8bb51093c08d76f625809de236251d069e09a0",
                    389347
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "openvino_detokenizer.bin",
                    "2542d1fe6c4c5d838e7b7c61b24996b94ae0cb54e64ff6dbaab2b9dd5ddd7ca0",
                    736181
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "openvino_detokenizer.xml",
                    "bdb1ca4c67fb1dda63ebaca77704999312b744df3645ea72e3f0b4c2c83ee97f",
                    9699
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "openvino_encoder_model.bin",
                    "f0791bd7ff6da4f6daa7be62bc7b266595011186c1d388c361e97392335874a9",
                    10040176
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "openvino_encoder_model.xml",
                    "9c06fbbefabf0af98206186d63a2852058b53c54d19cccb901237b055226bf06",
                    203118
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "openvino_tokenizer.bin",
                    "846f3c65f7a71f120fce7aaaf41b342f0767eb13e3c4e7c2a54f1d49b5c38fda",
                    1898933
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "openvino_tokenizer.xml",
                    "77e8c61148513f4f81c0c23ec23d1e82d1c20bea72491ac222a0ded74e6e8dc9",
                    27011
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "preprocessor_config.json",
                    "994838f1fa6462c8b9b3c90edada831f11f3dd8b4664634e18f4694d005c9dbf",
                    356
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "special_tokens_map.json",
                    "e67ae3a0aaa99abcd9f187138e12db1f65c16a14761c50ef10eef2c174a7a691",
                    2194
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "tokenizer.json",
                    "7b469ff15eb7816315aa45eec391f5943d639b9d73d110f5c003df5192fd54e3",
                    3930494
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "tokenizer_config.json",
                    "21a4fc0483c14b87f4e0bbc177a9a357479bfa7c95aaf21ad53d71e9c5afafb9",
                    282713
                ),
                ov_file!(
                    "tiny",
                    "a850762d97243dee30f46ca309720541af619ab0",
                    "vocab.json",
                    "8f680bba319e01a653d2e8a5dbc17a9157179e0576e6ce74ce0c06356c6e24f9",
                    835550
                ),
            ],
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
        ov: OvModel {
            dir_name: "whisper-base-int8-ov",
            files: &[
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "added_tokens.json",
                    "9715fd2243b6f06a5858b5e32950d2853f73dd5bc201aafcf76f5082a2d8acd1",
                    34604
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "config.json",
                    "7580357cd33e60d3c453b90b6ab4d78606cbc5de32cc2da8df873468dcfac237",
                    1320
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "generation_config.json",
                    "a24ccb25a8638fb23d3acfa0b234982497dd30bb3c577d145619525629f38e97",
                    3802
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "merges.txt",
                    "2df2990a395e35e8dfbc7511e08c12d56018d8d04691e0133e5d63b21e154dc6",
                    493869
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "normalizer.json",
                    "bf1c507dc8724ca9cf9903640dacfb69dae2f00edee4f21ceba106a7392f26dd",
                    52666
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "openvino_config.json",
                    "62a8f3b61e52493b7b60ca1b2f42bd1aa34e2c95df4230945507d45537cafd5e",
                    443
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "openvino_decoder_model.bin",
                    "1e373d629c4a1a5c7a1964188f77c2b52b0bb488f27015fd9dc35bcb1e7eef42",
                    52439987
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "openvino_decoder_model.xml",
                    "901c8584bd9c7721b879d617d2941fb9c318150cfec5d04056bc8faaa9745285",
                    564428
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "openvino_detokenizer.bin",
                    "2542d1fe6c4c5d838e7b7c61b24996b94ae0cb54e64ff6dbaab2b9dd5ddd7ca0",
                    736181
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "openvino_detokenizer.xml",
                    "2ef46e0d325a858753784b4f96172bd0e627cd9ff1fd0c9db5ac8bc1785b8c7f",
                    9699
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "openvino_encoder_model.bin",
                    "a0aa4518850411dfadc7799b426d7c08e966a85367be96588432fbadf40789d8",
                    23097456
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "openvino_encoder_model.xml",
                    "79dc09241718475ca14277bb16766cfb688b279f412cae8972b1c1857863ae3a",
                    295834
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "openvino_tokenizer.bin",
                    "846f3c65f7a71f120fce7aaaf41b342f0767eb13e3c4e7c2a54f1d49b5c38fda",
                    1898933
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "openvino_tokenizer.xml",
                    "3e4ddd6e2031c307d5db367630298ae77d6f9f5675b689cb536e0da617a0e38d",
                    27011
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "preprocessor_config.json",
                    "994838f1fa6462c8b9b3c90edada831f11f3dd8b4664634e18f4694d005c9dbf",
                    356
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "special_tokens_map.json",
                    "e67ae3a0aaa99abcd9f187138e12db1f65c16a14761c50ef10eef2c174a7a691",
                    2194
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "tokenizer.json",
                    "7b469ff15eb7816315aa45eec391f5943d639b9d73d110f5c003df5192fd54e3",
                    3930494
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "tokenizer_config.json",
                    "21a4fc0483c14b87f4e0bbc177a9a357479bfa7c95aaf21ad53d71e9c5afafb9",
                    282713
                ),
                ov_file!(
                    "base",
                    "0606293f0511136ada21755a265492f623a934b8",
                    "vocab.json",
                    "8f680bba319e01a653d2e8a5dbc17a9157179e0576e6ce74ce0c06356c6e24f9",
                    835550
                ),
            ],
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
        ov: OvModel {
            dir_name: "whisper-small-int8-ov",
            files: &[
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "added_tokens.json",
                    "9715fd2243b6f06a5858b5e32950d2853f73dd5bc201aafcf76f5082a2d8acd1",
                    34604
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "config.json",
                    "2d1cf9f56daeb3c1afabb7fbd9df05e9d9e00d4aca728be033097cd9ab8ebf1f",
                    1325
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "generation_config.json",
                    "bf619a40ae65e028b089124d04b294b0e8aabfbc0f9f8c5b93b584652d15ec5e",
                    3841
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "merges.txt",
                    "2df2990a395e35e8dfbc7511e08c12d56018d8d04691e0133e5d63b21e154dc6",
                    493869
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "normalizer.json",
                    "bf1c507dc8724ca9cf9903640dacfb69dae2f00edee4f21ceba106a7392f26dd",
                    52666
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "openvino_config.json",
                    "dce6b43e54dab3eb21d6995fd113dc49f337fd2e650e3c63ed849bcf7bfbd54d",
                    445
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "openvino_decoder_model.bin",
                    "836642928d3354f0f239a45a4166bdd42647cc0e085b7e9d85b303d050e55a3b",
                    154571955
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "openvino_decoder_model.xml",
                    "d44d10b6ff3ce686f1d24cc932c3a178dde693fc1a4107474ce79aaafe6d33bd",
                    1092851
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "openvino_detokenizer.bin",
                    "2542d1fe6c4c5d838e7b7c61b24996b94ae0cb54e64ff6dbaab2b9dd5ddd7ca0",
                    736181
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "openvino_detokenizer.xml",
                    "2a3166e38653bb5531a44bab187ffabefdb49f70069ab3d7a05f2b7dd816dfa0",
                    9699
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "openvino_encoder_model.bin",
                    "cb4ce5067a24d0edf1f29ce4ed7162958be9c5efa7f4cc357b23aaac224d736e",
                    92204656
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "openvino_encoder_model.xml",
                    "778225a033690a0661cfdfd79352c569e34943754ef394234df8ffb507049430",
                    574964
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "openvino_tokenizer.bin",
                    "846f3c65f7a71f120fce7aaaf41b342f0767eb13e3c4e7c2a54f1d49b5c38fda",
                    1898933
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "openvino_tokenizer.xml",
                    "9b362d31bae5855e5c4f5e2e1a2196337264b84f546161333027e34ed92a44dd",
                    27011
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "preprocessor_config.json",
                    "994838f1fa6462c8b9b3c90edada831f11f3dd8b4664634e18f4694d005c9dbf",
                    356
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "special_tokens_map.json",
                    "e67ae3a0aaa99abcd9f187138e12db1f65c16a14761c50ef10eef2c174a7a691",
                    2194
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "tokenizer.json",
                    "7b469ff15eb7816315aa45eec391f5943d639b9d73d110f5c003df5192fd54e3",
                    3930494
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "tokenizer_config.json",
                    "21a4fc0483c14b87f4e0bbc177a9a357479bfa7c95aaf21ad53d71e9c5afafb9",
                    282713
                ),
                ov_file!(
                    "small",
                    "5b831719e093f86e1970be663e524fe001489f9b",
                    "vocab.json",
                    "8f680bba319e01a653d2e8a5dbc17a9157179e0576e6ce74ce0c06356c6e24f9",
                    835550
                ),
            ],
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
        ov: OvModel {
            dir_name: "whisper-medium-int8-ov",
            files: &[
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "added_tokens.json",
                    "9715fd2243b6f06a5858b5e32950d2853f73dd5bc201aafcf76f5082a2d8acd1",
                    34604
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "config.json",
                    "468a4c8675c49b8ab27717fe02223b6ae2565dc2b6411d017e7e04aec8497dec",
                    1326
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "generation_config.json",
                    "d5dd0ffb1125f44ecae80a93f04c06c8127c2a2aff4ea2feec171d2fda919612",
                    3750
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "merges.txt",
                    "2df2990a395e35e8dfbc7511e08c12d56018d8d04691e0133e5d63b21e154dc6",
                    493869
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "normalizer.json",
                    "bf1c507dc8724ca9cf9903640dacfb69dae2f00edee4f21ceba106a7392f26dd",
                    52666
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "openvino_config.json",
                    "fab0fd49ebf95e151c28007a44c0ca1dad31576e02b2e054e1c5767994bae19f",
                    447
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "openvino_decoder_model.bin",
                    "4ff8ba47640c78e30fdfd6b1c91f69ead9f67047877ee38baf83349927b429eb",
                    459016627
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "openvino_decoder_model.xml",
                    "ddc857598959ed2b6f290172da1478cfa29249f1b5b8080ed91e8048e266f7fa",
                    2160825
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "openvino_detokenizer.bin",
                    "2542d1fe6c4c5d838e7b7c61b24996b94ae0cb54e64ff6dbaab2b9dd5ddd7ca0",
                    736181
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "openvino_detokenizer.xml",
                    "9adb820ef4576d3c317bf897afa04255f1fe1f87f63650e60143894e6ff6f2ba",
                    9699
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "openvino_encoder_model.bin",
                    "e74ff119334068b54a6da0b039d9f8a7a8caa5a2b0a5e940f11eb4a20b2251e1",
                    313391216
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "openvino_encoder_model.xml",
                    "fbd9387fee6a1da4ebb779227aeb77f4520370f388c0af8e215f0ad1a7cb2a44",
                    1142319
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "openvino_tokenizer.bin",
                    "846f3c65f7a71f120fce7aaaf41b342f0767eb13e3c4e7c2a54f1d49b5c38fda",
                    1898933
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "openvino_tokenizer.xml",
                    "f15e4c9573899623a9dee76f43ec204901d7bb2721f1e21531b3e82c63fc6362",
                    27011
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "preprocessor_config.json",
                    "994838f1fa6462c8b9b3c90edada831f11f3dd8b4664634e18f4694d005c9dbf",
                    356
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "special_tokens_map.json",
                    "e67ae3a0aaa99abcd9f187138e12db1f65c16a14761c50ef10eef2c174a7a691",
                    2194
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "tokenizer.json",
                    "7b469ff15eb7816315aa45eec391f5943d639b9d73d110f5c003df5192fd54e3",
                    3930494
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "tokenizer_config.json",
                    "21a4fc0483c14b87f4e0bbc177a9a357479bfa7c95aaf21ad53d71e9c5afafb9",
                    282713
                ),
                ov_file!(
                    "medium",
                    "8d43cce846729381f56bd45a1c70925cee2222ff",
                    "vocab.json",
                    "8f680bba319e01a653d2e8a5dbc17a9157179e0576e6ce74ce0c06356c6e24f9",
                    835550
                ),
            ],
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
        ov: OvModel {
            dir_name: "whisper-large-v3-turbo-int8-ov",
            files: &[
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "added_tokens.json",
                    "3c51f66c4c21f9e126970078f11ae77a78c74aee8df606ee9daba86e467108e0",
                    34648
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "config.json",
                    "bfd92c097547ab12cb42abae8008be5a59a91fdc5ab39acce24489eb8a3e8a86",
                    1192
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "generation_config.json",
                    "4617fcca458af3b91a103143aaac919c1ab6680b552d7abd10811b7248bd77b4",
                    3767
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "merges.txt",
                    "2df2990a395e35e8dfbc7511e08c12d56018d8d04691e0133e5d63b21e154dc6",
                    493869
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "normalizer.json",
                    "bf1c507dc8724ca9cf9903640dacfb69dae2f00edee4f21ceba106a7392f26dd",
                    52666
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "openvino_config.json",
                    "9da38e88cec069ad54699d627f1c59d36c36a3dfb54b5e1bb5cfdf5832efaf03",
                    622
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "openvino_decoder_model.bin",
                    "c064991cbafc4381567d29972b7013dc24026de9c326d03eb1e6e4fc44aa959f",
                    172534710
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "openvino_decoder_model.xml",
                    "aeb09fafbf1c0cbf84baf30f46763436005822faf3b365359b8de0aa04f03047",
                    391642
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "openvino_detokenizer.bin",
                    "f2b3c47825a1089525ff65c0c8e49271e1dee69a401a04fc827ac2de5b7766e4",
                    736198
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "openvino_detokenizer.xml",
                    "6e106a14f14b0771b46b7948a99b1d819ff93b2455b7da8f47761ab9dba9dc56",
                    9779
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "openvino_encoder_model.bin",
                    "0590a8f35f96d57801c55990028d917821ac721026e34b7f3f59d7561fc908e6",
                    645332592
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "openvino_encoder_model.xml",
                    "60713d4ed3a8ac8ee020e11c4737ec276d14cabc6a082537bddf2c00ba6ce070",
                    1518660
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "openvino_tokenizer.bin",
                    "adfa3d9a2920d0f314121270a960ab331ec0f05838544bb8ecaaa422282a6fd4",
                    1898973
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "openvino_tokenizer.xml",
                    "cba304e7bad54773b9d2cbccfbc8501117ecf2e3c0f4f5331742a0a3c9feed93",
                    27091
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "preprocessor_config.json",
                    "654cf18d3e163b948ceaf9766da56ce0b52de265d58673cf61c9376f126bd499",
                    357
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "special_tokens_map.json",
                    "baea4ea09372eb4fca86b4e4346139fd73cb807d5087e9de0948e971739c3e74",
                    2186
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "tokenizer.json",
                    "5c1bf30c9e716e1477bedef846b01be0013daecb89e9e3ef7ab89b23c178df1b",
                    3930645
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "tokenizer_config.json",
                    "3c75940dfce3a294fca7041a5faff011677f1b68fa85e47511bb8cf6dccaded6",
                    282873
                ),
                ov_file!(
                    "large-v3-turbo",
                    "b568445dd5dc8c695bde596f8acbb4694fd6ba64",
                    "vocab.json",
                    "6788c80b082e9b0d1393147d3a3e62ba19285ac0c82ace8e5ef00f37ead58971",
                    835528
                ),
            ],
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
/// Settings value of `SpeechToTextModel` that means the user's own model file.
pub const CUSTOM_MODEL_ID: &str = "custom";
/// Folder name under the V-Notch local data folder.
pub const DIR_NAME: &str = "speech";
/// Whether the first bytes of a file are the whisper.cpp ggml magic (`GGML_FILE_MAGIC`, little-endian).
#[must_use]
pub fn is_ggml_model(header: &[u8]) -> bool {
    header.starts_with(b"lmgg")
}
/// File written once the engine is unpacked.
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

/// Bytes of `model`'s files for `backend`.
#[must_use]
pub const fn model_bytes(model: &SpeechModel, backend: Backend) -> u64 {
    if backend.uses_ggml() {
        model.asset.size_bytes
    } else {
        model.ov.size_bytes()
    }
}

/// Bytes an install of `model` for `backend` downloads when nothing is on disk yet.
#[must_use]
pub const fn download_bytes(model: &SpeechModel, backend: Backend) -> u64 {
    backend.engine().asset.size_bytes + model_bytes(model, backend)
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

/// Whisper's language token such as `<|pt|>` for a known code (trimmed, case-insensitive); `None` for `auto` or an
/// unknown code.
#[must_use]
pub fn whisper_language_token(code: &str) -> Option<String> {
    match normalize_language(code) {
        "auto" => None,
        c => Some(format!("<|{c}|>")),
    }
}

/// Where the speech engines and models live on disk.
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

    /// Folder holding `backend`'s extracted engine files.
    #[must_use]
    pub fn engine_dir(&self, backend: Backend) -> PathBuf {
        self.root.join(backend.engine().dir_name)
    }

    /// Path of the whisper.cpp executable.
    #[must_use]
    pub fn cli_path(&self) -> PathBuf {
        self.engine_dir(Backend::WhisperCpp).join(CLI_EXE)
    }

    /// Folder holding `model`'s OpenVINO files.
    #[must_use]
    pub fn ov_model_dir(&self, model: &SpeechModel) -> PathBuf {
        self.root.join(model.ov.dir_name)
    }

    /// Folder where OpenVINO keeps compiled models, which makes later loads fast.
    #[must_use]
    pub fn ov_cache_dir(&self) -> PathBuf {
        self.root.join("ov-cache")
    }

    /// Path of `model`'s file.
    #[must_use]
    pub fn model_path(&self, model: &SpeechModel) -> PathBuf {
        self.root.join(model.asset.file_name)
    }

    /// Path of `backend`'s engine marker. whisper.cpp keeps the marker at the speech folder root, where earlier
    /// versions wrote it.
    #[must_use]
    pub fn marker_path(&self, backend: Backend) -> PathBuf {
        match backend {
            Backend::WhisperCpp => self.root.join(INSTALLED_MARKER),
            Backend::WhisperVulkan | Backend::OpenVino => {
                self.engine_dir(backend).join(INSTALLED_MARKER)
            }
        }
    }

    /// True when `backend`'s marker and every engine file exist.
    #[must_use]
    pub fn engine_installed(&self, backend: Backend) -> bool {
        let dir = self.engine_dir(backend);
        self.marker_path(backend).is_file()
            && backend
                .engine()
                .files
                .iter()
                .all(|f| dir.join(zip_base_name(f)).is_file())
    }

    /// True when every file of `model` for `backend` has its exact size.
    #[must_use]
    pub fn model_installed(&self, model: &SpeechModel, backend: Backend) -> bool {
        let exact = |p: PathBuf, size| std::fs::metadata(p).is_ok_and(|m| m.len() == size);
        if backend.uses_ggml() {
            exact(self.model_path(model), model.asset.size_bytes)
        } else {
            let dir = self.ov_model_dir(model);
            model
                .ov
                .files
                .iter()
                .all(|f| exact(dir.join(f.file_name), f.size_bytes))
        }
    }

    /// True when `backend`'s engine and `model` are both in place.
    #[must_use]
    pub fn is_installed(&self, model: &SpeechModel, backend: Backend) -> bool {
        self.engine_installed(backend) && self.model_installed(model, backend)
    }

    /// Whether any catalog model is on disk.
    #[must_use]
    pub fn any_model_installed(&self) -> bool {
        MODELS.iter().any(|m| {
            self.model_installed(m, Backend::WhisperCpp)
                || self.model_installed(m, Backend::OpenVino)
        })
    }
}

/// The file name at the end of a zip member path.
#[must_use]
pub fn zip_base_name(member: &str) -> &str {
    member.rsplit('/').next().unwrap_or(member)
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
        let tone_16k_at_48k = [1.0, -0.5, -0.5];
        let input: Vec<f32> = (0..4800).map(|k| tone_16k_at_48k[k % 3]).collect();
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
    fn language_token_wraps_known_codes() {
        assert_eq!(whisper_language_token("pt").as_deref(), Some("<|pt|>"));
        assert_eq!(whisper_language_token(" EN ").as_deref(), Some("<|en|>"));
        assert_eq!(whisper_language_token("auto"), None);
        assert_eq!(whisper_language_token("xx"), None);
    }

    #[test]
    fn sizes_per_backend() {
        let small = model("small");
        assert_eq!(
            model_bytes(small, Backend::WhisperCpp),
            small.asset.size_bytes
        );
        assert_eq!(
            model_bytes(small, Backend::WhisperVulkan),
            small.asset.size_bytes
        );
        assert_eq!(model_bytes(small, Backend::OpenVino), 256_754_307);
        assert_eq!(
            download_bytes(small, Backend::OpenVino),
            OPENVINO.asset.size_bytes + 256_754_307
        );
        assert_eq!(
            download_bytes(small, Backend::WhisperCpp),
            WHISPER_CPP.asset.size_bytes + small.asset.size_bytes
        );
        assert_eq!(
            download_bytes(small, Backend::WhisperVulkan),
            WHISPER_VULKAN.asset.size_bytes + small.asset.size_bytes
        );
    }

    #[test]
    fn vulkan_catalog_is_consistent() {
        assert!(Backend::WhisperVulkan.uses_ggml());
        assert!(Backend::WhisperCpp.uses_ggml());
        assert!(!Backend::OpenVino.uses_ggml());
        assert!(
            WHISPER_VULKAN
                .files
                .iter()
                .any(|f| zip_base_name(f) == WHISPER_DLL)
        );
        assert!(
            WHISPER_CPP
                .files
                .iter()
                .any(|f| zip_base_name(f) == WHISPER_DLL)
        );
    }

    #[test]
    fn openvino_catalog_is_consistent() {
        let mut dirs: Vec<_> = MODELS.iter().map(|m| m.ov.dir_name).collect();
        dirs.sort_unstable();
        dirs.dedup();
        assert_eq!(dirs.len(), MODELS.len());
        for m in MODELS {
            assert!(m.ov.files.iter().all(|f| f.url.contains("/resolve/")));
            assert!(
                m.ov.files
                    .iter()
                    .any(|f| f.file_name == "openvino_encoder_model.xml")
            );
        }
        assert!(
            OPENVINO
                .files
                .iter()
                .any(|f| zip_base_name(f) == GENAI_C_DLL)
        );
        assert!(
            WHISPER_CPP
                .files
                .iter()
                .any(|f| zip_base_name(f) == CLI_EXE)
        );
    }

    fn install_engine(l: &Layout, backend: Backend) {
        std::fs::create_dir_all(l.engine_dir(backend)).unwrap();
        for f in backend.engine().files {
            std::fs::write(l.engine_dir(backend).join(zip_base_name(f)), b"x").unwrap();
        }
    }

    fn sized(path: &Path, len: u64) {
        std::fs::File::create(path).unwrap().set_len(len).unwrap();
    }

    #[test]
    fn layout_install_detection_whisper_cpp() {
        let root = tmp("layout");
        let l = Layout::new(root.clone());
        let (small, tiny) = (model("small"), model("tiny"));
        let b = Backend::WhisperCpp;
        assert!(!l.is_installed(small, b));
        install_engine(&l, b);
        sized(&l.model_path(small), small.asset.size_bytes);
        assert!(!l.is_installed(small, b), "marker missing");
        std::fs::write(l.marker_path(b), b"ok").unwrap();
        assert_eq!(
            l.marker_path(b),
            root.join("installed.txt"),
            "old installs stay valid"
        );
        assert!(l.is_installed(small, b));
        assert!(!l.is_installed(tiny, b), "only small is on disk");
        assert!(
            !l.is_installed(small, Backend::OpenVino),
            "other backend untouched"
        );
        assert!(l.any_model_installed());
        sized(&l.model_path(small), 5);
        assert!(!l.is_installed(small, b), "wrong model size");
        assert!(!l.any_model_installed());
        sized(&l.model_path(small), small.asset.size_bytes);
        std::fs::remove_file(l.engine_dir(b).join("ggml.dll")).unwrap();
        assert!(!l.is_installed(small, b), "engine file missing");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn layout_install_detection_openvino() {
        let root = tmp("layout-ov");
        let l = Layout::new(root.clone());
        let (small, tiny) = (model("small"), model("tiny"));
        let b = Backend::OpenVino;
        install_engine(&l, b);
        std::fs::write(l.marker_path(b), b"ok").unwrap();
        assert!(l.engine_installed(b));
        assert!(!l.engine_installed(Backend::WhisperCpp));
        assert!(!l.is_installed(small, b), "no model files");
        std::fs::create_dir_all(l.ov_model_dir(small)).unwrap();
        for f in small.ov.files {
            sized(&l.ov_model_dir(small).join(f.file_name), f.size_bytes);
        }
        assert!(l.is_installed(small, b));
        assert!(!l.is_installed(tiny, b));
        assert!(!l.is_installed(small, Backend::WhisperCpp));
        assert!(l.any_model_installed());
        sized(&l.ov_model_dir(small).join("openvino_decoder_model.bin"), 1);
        assert!(!l.is_installed(small, b), "wrong file size");
        assert!(!l.any_model_installed());
        assert_eq!(l.ov_cache_dir(), root.join("ov-cache"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn layout_install_detection_whisper_vulkan() {
        let root = tmp("layout-vk");
        let l = Layout::new(root.clone());
        let (small, tiny) = (model("small"), model("tiny"));
        let b = Backend::WhisperVulkan;
        install_engine(&l, b);
        sized(&l.model_path(small), small.asset.size_bytes);
        assert!(!l.is_installed(small, b), "marker missing");
        std::fs::write(l.marker_path(b), b"ok").unwrap();
        assert_eq!(
            l.marker_path(b),
            l.engine_dir(b).join(INSTALLED_MARKER),
            "vulkan marker lives inside its engine folder"
        );
        assert!(l.is_installed(small, b));
        assert!(!l.is_installed(tiny, b));
        assert!(!l.is_installed(small, Backend::WhisperCpp));
        assert!(l.any_model_installed());
        std::fs::remove_file(l.engine_dir(b).join("ggml-vulkan-whisper.dll")).unwrap();
        assert!(!l.is_installed(small, b), "engine file missing");
        let _ = std::fs::remove_dir_all(root);
    }

    fn verify_pinned_asset(dir: &Path, asset: Asset, keep: bool) {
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
        if !keep {
            std::fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    #[ignore = "downloads all engines and every model, ~3.5 GB"]
    fn speech_assets_match_pins() {
        let dir = tmp("assets");
        let engines = [WHISPER_CPP, WHISPER_VULKAN, OPENVINO].map(|e| e.asset);
        let ov = MODELS.iter().flat_map(|m| m.ov.files.iter().copied());
        for asset in engines
            .into_iter()
            .chain(MODELS.iter().map(|m| m.asset))
            .chain(ov)
        {
            let keep = engines.iter().any(|e| e.file_name == asset.file_name);
            verify_pinned_asset(&dir, asset, keep);
        }
        for e in [WHISPER_CPP, WHISPER_VULKAN, OPENVINO] {
            let mut zip =
                zip::ZipArchive::new(std::fs::File::open(dir.join(e.asset.file_name)).unwrap())
                    .unwrap();
            for f in e.files {
                assert!(zip.by_name(f).is_ok(), "zip entry {f}");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn is_ggml_model_checks_the_magic_header() {
        assert!(is_ggml_model(b"lmgg\x01"));
        assert!(!is_ggml_model(b"GGUF"));
        assert!(!is_ggml_model(b""));
        assert!(!is_ggml_model(b"lmg"));
    }
}
