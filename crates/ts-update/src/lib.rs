//! Application updates.
//!
//! Each release publishes the installer and a `latest.json` manifest
//! (version, address, size, SHA-256 hash). The application reads the
//! manifest of the latest release, downloads the installer, checks its size and
//! hash, and runs it silently: on request, or at the next start for an update
//! that was *staged* (downloaded in advance, with its manifest next to it).
//!
//! Everything goes over HTTPS (Windows TLS). The hash is computed by the
//! Windows cryptography API (CNG), with no embedded library.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::str::FromStr;
use std::time::Duration;

/// Maximum accepted size for the downloaded installer.
pub const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;
/// Maximum manifest size.
const MAX_MANIFEST: u64 = 64 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("network: {0}")]
    Network(String),
    #[error("HTTP {status} for {url}")]
    Http { status: u16, url: String },
    #[error("invalid manifest: {0}")]
    Manifest(String),
    #[error("downloaded file rejected: {0}")]
    Integrity(String),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
}

impl UpdateError {
    /// No release published at this address (not an outage).
    pub fn is_not_found(&self) -> bool {
        matches!(self, UpdateError::Http { status: 404, .. })
    }
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> UpdateError + '_ {
    move |source| UpdateError::Io { path: path.to_owned(), source }
}

/// Version `major.minor.patch`, optionally followed by a prerelease suffix
/// (`-beta.1`), which sorts before the final version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    /// `false` for a prerelease: `1.0.0-beta < 1.0.0`.
    release: bool,
}

impl Version {
    pub fn is_prerelease(&self) -> bool {
        !self.release
    }
}

impl FromStr for Version {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let t = s.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match t.split_once(['-', '+']) {
            Some((c, rest)) => (c, !rest.is_empty() && t.as_bytes()[c.len()] == b'-'),
            None => (t, false),
        };
        let mut parts = core.split('.');
        let mut next = |name: &str| -> Result<u32, String> {
            match parts.next() {
                None => Ok(0),
                Some(p) => p.parse().map_err(|_| format!("\"{s}\": invalid {name}")),
            }
        };
        let v = Version { major: next("major")?, minor: next("minor")?, patch: next("patch")?, release: !pre };
        if parts.next().is_some() || core.is_empty() {
            return Err(format!("\"{s}\" is not a version"));
        }
        Ok(v)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.release {
            f.write_str("-pre")?;
        }
        Ok(())
    }
}

/// `latest.json` manifest of a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub pub_date: String,
    /// Windows x64 installer.
    pub url: String,
    pub size: u64,
    /// SHA-256 hash of the installer, in hexadecimal.
    pub sha256: String,
    /// Release page (notes, manual download).
    #[serde(default)]
    pub page: String,
}

impl Manifest {
    pub fn parse(json: &str) -> Result<Self, UpdateError> {
        let m: Manifest = serde_json::from_str(json).map_err(|e| UpdateError::Manifest(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    pub fn parsed_version(&self) -> Result<Version, UpdateError> {
        self.version.parse().map_err(UpdateError::Manifest)
    }

    fn validate(&self) -> Result<(), UpdateError> {
        self.parsed_version()?;
        if !self.url.starts_with("https://") {
            return Err(UpdateError::Manifest(format!("non-HTTPS address: {}", self.url)));
        }
        if self.size == 0 || self.size > MAX_DOWNLOAD {
            return Err(UpdateError::Manifest(format!("size {} out of range", self.size)));
        }
        if self.sha256.len() != 64 || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(UpdateError::Manifest("invalid SHA-256 hash".into()));
        }
        Ok(())
    }

    /// Checks a downloaded installer: size, hash, PE header.
    pub fn verify(&self, data: &[u8]) -> Result<(), UpdateError> {
        if data.len() as u64 != self.size {
            return Err(UpdateError::Integrity(format!("{} bytes received, {} expected", data.len(), self.size)));
        }
        let digest = sha256_hex(data)?;
        if !digest.eq_ignore_ascii_case(&self.sha256) {
            return Err(UpdateError::Integrity(format!("hash {digest}, {} expected", self.sha256)));
        }
        if !data.starts_with(b"MZ") {
            return Err(UpdateError::Integrity("not a Windows executable".into()));
        }
        Ok(())
    }
}

/// Is `candidate` newer than `current`? Prereleases are offered only to
/// users already on one.
pub fn is_newer(current: Version, candidate: Version) -> bool {
    candidate > current && (candidate.release || !current.release)
}

/// Update client.
pub struct Updater {
    agent: ureq::Agent,
    manifest_url: String,
}

impl Updater {
    pub fn new(manifest_url: &str, user_agent: &str, timeout: Duration) -> Result<Self, UpdateError> {
        if !manifest_url.starts_with("https://") {
            return Err(UpdateError::Manifest(format!("non-HTTPS manifest address: {manifest_url}")));
        }
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .https_only(true)
            .user_agent(user_agent)
            .timeout_connect(Some(Duration::from_secs(10).min(timeout)))
            .timeout_recv_response(Some(timeout))
            .timeout_global(Some(timeout * 6))
            .build()
            .into();
        Ok(Updater { agent, manifest_url: manifest_url.to_owned() })
    }

    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, UpdateError> {
        let resp = self.agent.get(url).call().map_err(|e| UpdateError::Network(format!("{url}: {e}")))?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err(UpdateError::Http { status, url: url.to_owned() });
        }
        let mut data = Vec::new();
        resp.into_body()
            .into_with_config()
            .limit(limit)
            .reader()
            .read_to_end(&mut data)
            .map_err(|e| UpdateError::Network(format!("{url}: {e}")))?;
        Ok(data)
    }

    /// Manifest of the latest release.
    pub fn latest(&self) -> Result<Manifest, UpdateError> {
        let body = self.get(&self.manifest_url, MAX_MANIFEST)?;
        let text = String::from_utf8(body).map_err(|_| UpdateError::Manifest("not UTF-8 text".into()))?;
        Manifest::parse(&text)
    }

    /// The latest release, if it is newer than `current`.
    pub fn check(&self, current: Version) -> Result<Option<Manifest>, UpdateError> {
        let m = self.latest()?;
        Ok(is_newer(current, m.parsed_version()?).then_some(m))
    }

    /// Downloads the update for the next start, unless it is already there.
    pub fn stage(&self, m: &Manifest, dir: &Path) -> Result<(), UpdateError> {
        if staged(dir).as_ref() == Some(m) {
            return Ok(());
        }
        remove_leftovers(dir);
        self.download(m, &installer_path(dir))?;
        mark_staged(dir, m)
    }

    /// Downloads and checks the installer, then writes it to `dest`.
    pub fn download(&self, m: &Manifest, dest: &Path) -> Result<(), UpdateError> {
        let data = self.get(&m.url, m.size + 1)?;
        m.verify(&data)?;
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir).map_err(io_err(dir))?;
        }
        let part = dest.with_extension("part");
        std::fs::write(&part, &data).map_err(io_err(&part))?;
        std::fs::rename(&part, dest).map_err(io_err(dest))?;
        Ok(())
    }
}

/// Where the installer of the new version is downloaded, inside `dir`.
pub fn installer_path(dir: &Path) -> PathBuf {
    dir.join("Rublens-Setup.exe")
}

/// Manifest of the staged update, next to its installer. Its presence is what
/// makes the installer run at the next start.
fn marker_path(dir: &Path) -> PathBuf {
    dir.join("staged.json")
}

/// The update downloaded in advance in `dir`, if its installer is still intact.
pub fn staged(dir: &Path) -> Option<Manifest> {
    let m = Manifest::parse(&std::fs::read_to_string(marker_path(dir)).ok()?).ok()?;
    let data = std::fs::read(installer_path(dir)).ok()?;
    m.verify(&data).ok()?;
    Some(m)
}

/// Marks the installer already in `dir` as the one to run at the next start.
fn mark_staged(dir: &Path, m: &Manifest) -> Result<(), UpdateError> {
    let marker = marker_path(dir);
    let part = dir.join("staged.part");
    let json = serde_json::to_string(m).map_err(|e| UpdateError::Manifest(e.to_string()))?;
    std::fs::write(&part, json).map_err(io_err(&part))?;
    std::fs::rename(&part, &marker).map_err(io_err(&marker))
}

/// Takes the staged installer, to run it now, if it is newer than `current`.
///
/// It is offered once: the mark goes first. An installer that fails starts the
/// application again, which must not run it again and again.
pub fn take_staged(dir: &Path, current: Version) -> Option<(PathBuf, Manifest)> {
    let m = staged(dir)?;
    if !is_newer(current, m.parsed_version().ok()?) {
        return None;
    }
    if let Err(e) = std::fs::remove_file(marker_path(dir)) {
        tracing::warn!("staged update left aside: {e}");
        return None;
    }
    Some((installer_path(dir), m))
}

/// Arguments of the installer for an update: no window (the game may be in the
/// foreground), and `/UPDATE=1` makes it restart the application at the end
/// (see `installer/rublens.iss`).
pub const INSTALLER_ARGS: [&str; 5] = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", "/UPDATE=1"];

/// Starts the downloaded installer. It closes the application itself once it
/// is ready to copy the files.
pub fn start_installer(installer: &Path) -> Result<Child, UpdateError> {
    Command::new(installer).args(INSTALLER_ARGS).spawn().map_err(io_err(installer))
}

/// Removes the installer of a previous update, and its mark. It may still be running just
/// after the update: a failure is not an error, the next call will do it.
pub fn remove_leftovers(dir: &Path) {
    let installer = installer_path(dir);
    for p in [marker_path(dir), installer.with_extension("part"), installer] {
        if p.exists() {
            match std::fs::remove_file(&p) {
                Ok(()) => tracing::info!("update file removed: {}", p.display()),
                Err(e) => tracing::debug!("{} not removed: {e}", p.display()),
            }
        }
    }
}

/// SHA-256 hash in hexadecimal (Windows CNG).
pub fn sha256_hex(data: &[u8]) -> Result<String, UpdateError> {
    #[cfg(windows)]
    {
        use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
        let mut out = [0u8; 32];
        let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
        if status.is_err() {
            return Err(UpdateError::Integrity(format!("cannot compute the hash ({:#x})", status.0)));
        }
        Ok(out.iter().map(|b| format!("{b:02x}")).collect())
    }
    #[cfg(not(windows))]
    {
        let _ = data;
        Err(UpdateError::Integrity("SHA-256 hash: Windows only".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        s.parse().unwrap()
    }

    #[test]
    fn versions_compare() {
        assert!(v("0.2.0") > v("0.1.9"));
        assert!(v("v1.10.0") > v("1.9.3"));
        assert_eq!(v("1.2"), v("1.2.0"));
        assert!(v("1.0.0-beta.2") < v("1.0.0"));
        assert!(v("1.0.0-beta") > v("0.9.9"));
        assert!(v("1.0.0+build.5") == v("1.0.0"));
        assert!("1.x".parse::<Version>().is_err());
        assert!("1.2.3.4".parse::<Version>().is_err());
        assert!("".parse::<Version>().is_err());
    }

    #[test]
    fn prereleases_only_for_prerelease_users() {
        assert!(is_newer(v("0.1.0"), v("0.2.0")));
        assert!(!is_newer(v("0.2.0"), v("0.2.0")));
        assert!(!is_newer(v("0.3.0"), v("0.2.0")));
        assert!(!is_newer(v("0.1.0"), v("0.2.0-beta")));
        assert!(is_newer(v("0.2.0-beta"), v("0.2.0")));
    }

    #[test]
    fn sha256_known_vector() {
        assert_eq!(sha256_hex(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    fn manifest(data: &[u8]) -> Manifest {
        Manifest {
            version: "0.2.0".into(),
            notes: String::new(),
            pub_date: String::new(),
            url: "https://github.com/o/r/releases/download/v0.2.0/Rublens-Setup.exe".into(),
            size: data.len() as u64,
            sha256: sha256_hex(data).unwrap(),
            page: String::new(),
        }
    }

    #[test]
    fn manifest_validation() {
        let m = manifest(b"MZ fake");
        let ok = serde_json::to_string(&m).unwrap();
        assert_eq!(Manifest::parse(&ok).unwrap(), m);
        let bad = |f: &dyn Fn(&mut Manifest)| {
            let mut b = m.clone();
            f(&mut b);
            Manifest::parse(&serde_json::to_string(&b).unwrap()).is_err()
        };
        assert!(bad(&|b| b.url = "http://example.com/x.exe".into()));
        assert!(bad(&|b| b.sha256 = "zz".into()));
        assert!(bad(&|b| b.size = 0));
        assert!(bad(&|b| b.size = MAX_DOWNLOAD + 1));
        assert!(bad(&|b| b.version = "latest".into()));
        assert!(Manifest::parse("{}").is_err());
    }

    #[test]
    fn verification_rejects_tampering() {
        let data = b"MZ\x90\x00 programme".to_vec();
        let m = manifest(&data);
        m.verify(&data).unwrap();
        let mut changed = data.clone();
        changed[5] ^= 1;
        assert!(matches!(m.verify(&changed), Err(UpdateError::Integrity(_))));
        assert!(matches!(m.verify(&data[..data.len() - 1]), Err(UpdateError::Integrity(_))));
        let not_pe = b"PK zip file".to_vec();
        assert!(manifest(&not_pe).verify(&not_pe).is_err());
    }

    #[test]
    fn leftovers_are_removed() {
        let dir = std::env::temp_dir().join(format!("ts-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Nothing downloaded yet, not even the folder: no error.
        remove_leftovers(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let installer = installer_path(&dir);
        std::fs::write(&installer, b"MZ").unwrap();
        std::fs::write(installer.with_extension("part"), b"MZ").unwrap();
        std::fs::write(dir.join("other"), b"kept").unwrap();
        remove_leftovers(&dir);
        assert!(!installer.exists() && !installer.with_extension("part").exists());
        assert!(dir.join("other").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_staged_update_is_taken_once_and_only_if_intact_and_newer() {
        let dir = std::env::temp_dir().join(format!("ts-staged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let data = b"MZ installer";
        let m = manifest(data);
        let installer = installer_path(&dir);
        let put = |data: &[u8]| {
            std::fs::write(&installer, data).unwrap();
            mark_staged(&dir, &m).unwrap();
        };

        // An installer without its mark (asked for by hand) is not staged.
        std::fs::write(&installer, data).unwrap();
        assert_eq!(take_staged(&dir, v("0.1.0")), None);

        put(data);
        assert_eq!(staged(&dir), Some(m.clone()));
        assert_eq!(take_staged(&dir, v("0.2.0")), None, "already installed");
        assert_eq!(take_staged(&dir, v("0.1.0")), Some((installer.clone(), m.clone())));
        assert_eq!(take_staged(&dir, v("0.1.0")), None, "one try");

        put(b"MZ tampered!");
        assert_eq!(take_staged(&dir, v("0.1.0")), None);

        put(data);
        remove_leftovers(&dir);
        assert_eq!(staged(&dir), None);
        assert!(!installer.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_installer_is_an_error() {
        assert!(matches!(start_installer(Path::new("absent/Rublens-Setup.exe")), Err(UpdateError::Io { .. })));
    }
}
