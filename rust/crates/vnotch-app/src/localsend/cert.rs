//! The client certificate phones demand over HTTPS: LocalSend devices answer a TLS handshake without one by closing
//! it. One self-signed certificate is made once with PowerShell (no crypto crate here: `ring` is banned) and kept as a
//! PKCS#12 file; its SHA-256 is the device fingerprint LocalSend expects.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::log;

/// Password of the stored PKCS#12 file (the file is not a secret: it only identifies this PC to phones).
const PFX_PASSWORD: &str = "vnotch";

/// The certificate as reqwest takes it, and its SHA-256 in lowercase hex.
#[derive(Clone)]
pub struct Cert {
    pub pfx: Vec<u8>,
    pub fingerprint: String,
}

#[cfg(not(test))]
fn dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("V-Notch"))
}

/// Tests keep their certificate in a scratch folder, never in the user's profile.
#[cfg(test)]
fn dir() -> Option<PathBuf> {
    Some(std::env::temp_dir().join(format!("vnotch-test-cert-{}", std::process::id())))
}

/// The password of [`Cert::pfx`].
pub const fn password() -> &'static str {
    PFX_PASSWORD
}

/// Held while the certificate is made: discovery and the first HTTPS send can both ask for it at once.
static MAKING: Mutex<()> = Mutex::new(());

/// The stored certificate, or `None` when none was made yet.
#[must_use]
pub fn load() -> Option<Cert> {
    load_in(&dir()?)
}

fn load_in(dir: &Path) -> Option<Cert> {
    let pfx = fs::read(dir.join("localsend-client.pfx")).ok()?;
    let fingerprint = fs::read_to_string(dir.join("localsend-client.sha256")).ok()?;
    let fingerprint = fingerprint.trim().to_owned();
    (fingerprint.len() == 64 && fingerprint.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(Cert { pfx, fingerprint })
}

/// The stored certificate, made first when missing (takes a second or two; call off the UI thread).
#[must_use]
pub fn load_or_create() -> Option<Cert> {
    ensure(&dir()?, create)
}

/// Makes the certificate with `make` unless `dir` holds one; callers wait for each other, so it is made once and the
/// file and its fingerprint always belong together.
fn ensure(dir: &Path, make: impl FnOnce(&Path)) -> Option<Cert> {
    let _making = MAKING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    load_in(dir).or_else(|| {
        make(dir);
        load_in(dir)
    })
}

#[cfg(windows)]
fn create(dir: &Path) {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    // Written beside the final name and renamed once the fingerprint is known, so a reader never sees half a record.
    let pfx = dir.join("localsend-client.pfx.tmp");
    let pfx_arg = ps_path(&pfx);
    // The certificate is created in the user's store only to export it, then removed again.
    let script = format!(
        "$ErrorActionPreference='Stop';\
         $c=New-SelfSignedCertificate -Subject 'CN=LocalSend User' -KeyAlgorithm RSA -KeyLength 2048 -HashAlgorithm SHA256 \
         -KeyExportPolicy Exportable -CertStoreLocation Cert:\\CurrentUser\\My -NotAfter (Get-Date).AddYears(10);\
         try{{$p=ConvertTo-SecureString -String '{PFX_PASSWORD}' -AsPlainText -Force;\
         Export-PfxCertificate -Cert $c -FilePath '{pfx_arg}' -Password $p|Out-Null;\
         $h=[Security.Cryptography.SHA256]::Create().ComputeHash($c.RawData);\
         [BitConverter]::ToString($h).Replace('-','').ToLower()}}\
         finally{{Remove-Item (\"Cert:\\CurrentUser\\My\\\" + $c.Thumbprint) -Force}}"
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let hash = String::from_utf8_lossy(&o.stdout).trim().to_owned();
            let stored = fs::write(dir.join("localsend-client.sha256.tmp"), hash)
                .and_then(|()| fs::rename(&pfx, dir.join("localsend-client.pfx")))
                .and_then(|()| {
                    fs::rename(
                        dir.join("localsend-client.sha256.tmp"),
                        dir.join("localsend-client.sha256"),
                    )
                });
            if stored.is_err() {
                log::error("LOCALSEND", "client certificate: could not store it");
            }
        }
        Ok(o) => log::error(
            "LOCALSEND",
            &format!("client certificate failed: {}", String::from_utf8_lossy(&o.stderr).trim()),
        ),
        Err(e) => log::error("LOCALSEND", &format!("client certificate: {e}")),
    }
}

#[cfg(not(windows))]
fn create(_: &Path) {}

/// A path inside a PowerShell single-quoted string: a quote is doubled.
#[cfg_attr(not(windows), allow(dead_code))]
fn ps_path(path: &Path) -> String {
    path.display().to_string().replace('\'', "''")
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    #[test]
    fn simultaneous_first_use_makes_one_matching_record() {
        let dir = std::env::temp_dir().join(format!("vnotch-cert-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let made = AtomicUsize::new(0);
        let hash = "ab".repeat(32);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let cert = ensure(&dir, |d| {
                        made.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(50));
                        fs::write(d.join("localsend-client.pfx"), b"pfx").expect("pfx");
                        fs::write(d.join("localsend-client.sha256"), &hash).expect("hash");
                    });
                    assert_eq!(cert.expect("certificate").fingerprint, hash);
                });
            }
        });
        assert_eq!(made.load(Ordering::SeqCst), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_quote_in_the_profile_path_is_doubled_for_powershell() {
        let path = Path::new(r"C:\Users\O'Brien\AppData\Local\V-Notch\localsend-client.pfx");
        assert_eq!(
            ps_path(path),
            r"C:\Users\O''Brien\AppData\Local\V-Notch\localsend-client.pfx"
        );
    }
}
