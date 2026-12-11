//! Verifies signed release assets the way the in-app updater does.
//!
//! Usage: `verify_release_assets <assets-dir> <release-version> <public-key.pem>
//! [--installed-version=<version>] [--prerelease]`
//!
//! For `V-Notch-Setup.exe` and `V-Notch-Setup-SelfContained.exe` the tool checks the signed
//! manifest with `verify_signed_manifest`, the manifest size and SHA-256 against the installer, the
//! legacy `.sha256` sidecar, that a tampered manifest, tampered signature, wrong installer name or
//! non-newer release is rejected, and that the updater picks and approves the published assets.
//! The installers are only hashed, never run.

#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "command-line release check reports on the console"
)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use vnotch_core::updater::{
    ManifestVerifyContext, ManifestVerifyInput, ReleaseAsset, ReleaseInfo,
    SELF_CONTAINED_SETUP_NAME, SETUP_NAME, SignedUpdateManifest, compute_sha256_hex,
    hashes_match_constant_time, is_approved_update, select_release_assets,
    try_parse_release_version, verify_signed_manifest,
};

const RELEASE_URL: &str = "https://github.com/pendiego/V-Notch-Next/releases/download";

struct Args {
    assets: PathBuf,
    version: String,
    public_key: String,
    installed: String,
    prerelease: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut positional = Vec::new();
    let mut installed = String::from("0.0.1");
    let mut prerelease = false;
    for arg in std::env::args().skip(1) {
        if let Some(value) = arg.strip_prefix("--installed-version=") {
            value.clone_into(&mut installed);
        } else if arg == "--prerelease" {
            prerelease = true;
        } else {
            positional.push(arg);
        }
    }
    let [assets, version, key] = positional.as_slice() else {
        return Err("usage: verify_release_assets <assets-dir> <release-version> <public-key.pem> [--installed-version=<version>] [--prerelease]".to_owned());
    };
    let public_key = fs::read_to_string(key).map_err(|e| format!("cannot read {key}: {e}"))?;
    Ok(Args {
        assets: PathBuf::from(assets),
        version: version.clone(),
        public_key,
        installed,
        prerelease,
    })
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn installer_sha256(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    compute_sha256_hex(&mut file).map_err(|e| format!("cannot hash {}: {e}", path.display()))
}

#[derive(Clone, Copy)]
struct Signed<'a> {
    payload: &'a [u8],
    signature: &'a [u8],
}

/// Runs `verify_signed_manifest` and reports whether the manifest was accepted.
fn accepted(args: &Args, signed: Signed<'_>, installer: &str, current: &str) -> bool {
    verify_signed_manifest(
        ManifestVerifyInput {
            payload: signed.payload,
            signature: signed.signature,
            public_key_pem: &args.public_key,
        },
        ManifestVerifyContext {
            expected_version: &args.version,
            expected_installer: installer,
            current_version: current,
        },
    )
    .is_ok()
}

fn check_manifest(args: &Args, name: &str) -> Result<(), String> {
    let payload = read(&args.assets.join(format!("{name}.manifest.json")))?;
    let signature = read(&args.assets.join(format!("{name}.manifest.sig")))?;
    let signed = Signed {
        payload: &payload,
        signature: &signature,
    };
    let manifest = verify_signed_manifest(
        ManifestVerifyInput {
            payload: signed.payload,
            signature: signed.signature,
            public_key_pem: &args.public_key,
        },
        ManifestVerifyContext {
            expected_version: &args.version,
            expected_installer: name,
            current_version: &args.installed,
        },
    )
    .map_err(|e| format!("{name}: updater rejected the signed manifest: {e}"))?;
    check_installer_files(args, name, &manifest)?;
    check_rejections(args, name, signed)
}

fn check_installer_files(
    args: &Args,
    name: &str,
    manifest: &SignedUpdateManifest,
) -> Result<(), String> {
    let installer = args.assets.join(name);
    let length = fs::metadata(&installer)
        .map_err(|e| format!("cannot stat {}: {e}", installer.display()))?
        .len();
    if u64::try_from(manifest.size).ok() != Some(length) {
        return Err(format!(
            "{name}: manifest size does not match the installer"
        ));
    }
    let actual = installer_sha256(&installer)?;
    if !hashes_match_constant_time(&manifest.sha256, &actual) {
        return Err(format!(
            "{name}: manifest SHA-256 does not match the installer"
        ));
    }
    let sidecar = fs::read_to_string(args.assets.join(format!("{name}.sha256")))
        .map_err(|e| format!("{name}: cannot read the .sha256 sidecar: {e}"))?;
    let mut fields = sidecar.split_whitespace();
    if fields.next().map(str::to_ascii_lowercase) != Some(actual.to_ascii_lowercase())
        || fields.next() != Some(name)
    {
        return Err(format!(
            "{name}: .sha256 sidecar does not match the installer"
        ));
    }
    Ok(())
}

/// Copy of `bytes` with one bit flipped in its first or last byte.
fn flipped(bytes: &[u8], last: bool) -> Vec<u8> {
    let mut copy = bytes.to_vec();
    let byte = if last {
        copy.last_mut()
    } else {
        copy.first_mut()
    };
    if let Some(byte) = byte {
        *byte ^= 1;
    }
    copy
}

fn check_rejections(args: &Args, name: &str, good: Signed<'_>) -> Result<(), String> {
    let bad_payload = flipped(good.payload, false);
    let bad_signature = flipped(good.signature, true);
    let other = if name == SETUP_NAME {
        SELF_CONTAINED_SETUP_NAME
    } else {
        SETUP_NAME
    };
    let installed = args.installed.as_str();
    let tampered_payload = Signed {
        payload: &bad_payload,
        ..good
    };
    let tampered_signature = Signed {
        signature: &bad_signature,
        ..good
    };
    let cases = [
        ("tampered manifest", tampered_payload, name, installed),
        ("tampered signature", tampered_signature, name, installed),
        ("wrong installer name", good, other, installed),
        (
            "release that is not newer",
            good,
            name,
            args.version.as_str(),
        ),
    ];
    for (what, signed, installer, current) in cases {
        if accepted(args, signed, installer, current) {
            return Err(format!("{name}: updater accepted a {what}"));
        }
    }
    Ok(())
}

fn check_channel(args: &Args) -> Result<(), String> {
    let parsed = try_parse_release_version(&args.version)
        .ok_or_else(|| format!("{} is not a release version", args.version))?;
    if parsed.version.prerelease.is_empty() == args.prerelease {
        return Err(format!(
            "release {} is {}a pre-release by version but --prerelease says otherwise",
            args.version,
            if args.prerelease { "not " } else { "" }
        ));
    }
    Ok(())
}

fn check_asset_selection(args: &Args) -> Result<(), String> {
    let tag = format!("v{}", args.version);
    let url = |name: &str| format!("{RELEASE_URL}/{tag}/{name}");
    let assets: Vec<ReleaseAsset> = [SETUP_NAME, SELF_CONTAINED_SETUP_NAME]
        .into_iter()
        .flat_map(|name| [name.to_owned(), format!("{name}.sha256")])
        .map(|name| ReleaseAsset {
            url: url(&name),
            name,
        })
        .collect();
    let (installer, checksum) = select_release_assets(&assets);
    let installer = installer.ok_or("the updater found no installer asset")?;
    if installer.name != SELF_CONTAINED_SETUP_NAME
        || checksum.map(|c| c.name) != Some(format!("{SELF_CONTAINED_SETUP_NAME}.sha256"))
    {
        return Err("the updater did not select the installer and its checksum".to_owned());
    }
    let update = ReleaseInfo {
        version: args.version.clone(),
        release_tag: tag,
        download_url: installer.url.clone(),
        manifest_url: format!("{}.manifest.json", installer.url),
        manifest_signature_url: format!("{}.manifest.sig", installer.url),
        installer_name: installer.name,
        release_notes: String::new(),
        published_at: String::new(),
        is_newer_version: true,
        is_prerelease: args.prerelease,
    };
    if !is_approved_update(&update) {
        return Err("the updater would not approve the release asset URLs".to_owned());
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    check_channel(&args)?;
    for name in [SETUP_NAME, SELF_CONTAINED_SETUP_NAME] {
        check_manifest(&args, name)?;
        println!("{name}: signed manifest, hashes and rejection cases verified");
    }
    check_asset_selection(&args)?;
    println!(
        "Release {} is accepted by the Rust updater (installed {}).",
        args.version, args.installed
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("verify_release_assets: {message}");
            ExitCode::FAILURE
        }
    }
}
