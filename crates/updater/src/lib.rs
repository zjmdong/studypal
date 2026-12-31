// Taken from tauri-plugin-updater 2.14.1, reduced to what StudyPal uses on macOS.
// Copyright 2019-2023 Tauri Programme within The Commons Conservancy
// SPDX-License-Identifier: Apache-2.0
// SPDX-License-Identifier: MIT
//! Updates the native app the same way Tauri updates the earlier versions, under the same
//! names, so `src/updates.rs` builds unchanged and both kinds of app read one release.

use base64::Engine;
use futures_util::StreamExt;
use minisign_verify::{PublicKey, Signature};
use reqwest::{header::ACCEPT, ClientBuilder, StatusCode};
use semver::Version;
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    str::FromStr,
    sync::Arc,
    time::Duration,
};
use tauri::{Manager, Url};

const USER_AGENT: &str = "studypal-updater";
const TARGET: &str = "darwin-aarch64";

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Semver(#[from] semver::Error),
    #[error(transparent)]
    Serialization(#[from] serde_json::Error),
    #[error("Could not fetch a valid release JSON from the remote")]
    ReleaseNotFound,
    #[error("Failed to determine updater package extract path.")]
    FailedToDetermineExtractPath,
    #[error(transparent)]
    Reqwest(#[from] reqwest::Error),
    #[error("the platform `{0}` was not found in the response `platforms` object")]
    TargetNotFound(String),
    #[error(
        "None of the fallback platforms `{0:?}` were found in the response `platforms` object"
    )]
    TargetsNotFound(Vec<String>),
    #[error("`{0}`")]
    Network(String),
    #[error(transparent)]
    Minisign(#[from] minisign_verify::Error),
    #[error(transparent)]
    Base64(#[from] base64::DecodeError),
    #[error("The signature {0} could not be decoded")]
    SignatureUtf8(String),
    #[error("temp directory is not on the same mount point as the app")]
    TempDirNotOnSameMountPoint,
    #[error("failed to install the update and to restore the previous app, which was left at {0}")]
    PreviousAppNotRestored(PathBuf),
    #[error("The update was signed for version {signed} but the update endpoint announced version {announced}.")]
    SignedVersionMismatch { signed: String, announced: String },
    #[error("The update signature does not specify the version it was signed for")]
    MissingSignedVersion,
}
pub type Result<T> = std::result::Result<T, Error>;

/// The part of `plugins.updater` in tauri.conf.json that applies here. A signed version is
/// always required.
#[derive(Clone, Deserialize)]
pub struct Config {
    pub pubkey: String,
}

#[derive(Debug, Deserialize, Clone)]
struct Platform {
    url: Url,
    signature: String,
}

/// The release manifest.
#[derive(Debug, Deserialize, Clone)]
pub struct RemoteRelease {
    #[serde(deserialize_with = "parse_version")]
    pub version: Version,
    pub notes: Option<String>,
    platforms: HashMap<String, Platform>,
}
impl RemoteRelease {
    fn platform(&self, target: &str) -> Result<&Platform> {
        let found = self.platforms.get(target);
        found.ok_or_else(|| Error::TargetNotFound(target.into()))
    }
    pub fn download_url(&self, target: &str) -> Result<&Url> {
        Ok(&self.platform(target)?.url)
    }
    pub fn signature(&self, target: &str) -> Result<&String> {
        Ok(&self.platform(target)?.signature)
    }
}

type Configure = Arc<dyn Fn(ClientBuilder) -> ClientBuilder + Send + Sync>;

pub trait UpdaterExt {
    fn updater_builder(&self) -> UpdaterBuilder;
}
impl<T: Manager> UpdaterExt for T {
    fn updater_builder(&self) -> UpdaterBuilder {
        UpdaterBuilder {
            current: self.app_handle().package_info().version.to_string(),
            pubkey: self.state::<Config>().pubkey.clone(),
            endpoints: Vec::new(),
            timeout: None,
            configure: None,
        }
    }
}

pub struct UpdaterBuilder {
    current: String,
    pubkey: String,
    endpoints: Vec<Url>,
    timeout: Option<Duration>,
    configure: Option<Configure>,
}
impl UpdaterBuilder {
    pub fn endpoints(mut self, endpoints: Vec<Url>) -> Result<Self> {
        self.endpoints = endpoints;
        Ok(self)
    }
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
    /// Replaces an earlier one, as it does in the plugin.
    pub fn configure_client<F>(mut self, configure: F) -> Self
    where
        F: Fn(ClientBuilder) -> ClientBuilder + Send + Sync + 'static,
    {
        self.configure = Some(Arc::new(configure));
        self
    }
    pub fn build(self) -> Result<Updater> {
        Ok(Updater {
            current: Version::from_str(&self.current)?,
            bundle: bundle_of(&std::env::current_exe()?)?,
            builder: self,
        })
    }
}

pub struct Updater {
    current: Version,
    bundle: PathBuf,
    builder: UpdaterBuilder,
}
impl Updater {
    /// The first release an endpoint announces, or `None` when it is not newer than this app.
    pub async fn check(&self) -> Result<Option<Update>> {
        let mut last = Error::ReleaseNotFound;
        for url in &self.builder.endpoints {
            match self.release(url).await {
                Ok(None) => return Ok(None),
                Ok(Some(release)) => return self.update_from(release),
                Err(error) => last = error,
            }
        }
        Err(last)
    }
    async fn release(&self, url: &Url) -> Result<Option<RemoteRelease>> {
        let client = client(self.builder.timeout, &self.builder.configure)?;
        let request = client.get(url.clone()).header(ACCEPT, "application/json");
        let response = request.send().await?;
        if response.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(Error::ReleaseNotFound);
        }
        Ok(Some(serde_json::from_slice(&response.bytes().await?)?))
    }
    fn update_from(&self, release: RemoteRelease) -> Result<Option<Update>> {
        if release.version <= self.current {
            return Ok(None);
        }
        Ok(Some(Update {
            version: release.version.to_string(),
            download_url: release.download_url(TARGET)?.clone(),
            signature: release.signature(TARGET)?.clone(),
            body: release.notes,
            timeout: None,
            extract_path: self.bundle.clone(),
            pubkey: self.builder.pubkey.clone(),
            configure: self.builder.configure.clone(),
        }))
    }
}

fn client(timeout: Option<Duration>, configure: &Option<Configure>) -> Result<reqwest::Client> {
    let mut client = ClientBuilder::new().user_agent(USER_AGENT);
    if let Some(timeout) = timeout {
        client = client.timeout(timeout);
    }
    if let Some(configure) = configure {
        client = configure(client);
    }
    Ok(client.build()?)
}

/// `…/StudyPal.app` for `…/StudyPal.app/Contents/MacOS/studypal`.
fn bundle_of(program: &Path) -> Result<PathBuf> {
    let folder = program.parent().filter(|p| p.ends_with("Contents/MacOS"));
    let bundle = folder.and_then(Path::parent).and_then(Path::parent);
    bundle
        .map(Path::to_path_buf)
        .ok_or(Error::FailedToDetermineExtractPath)
}

/// An update an endpoint announced.
#[derive(Clone)]
pub struct Update {
    pub body: Option<String>,
    pub version: String,
    pub download_url: Url,
    pub signature: String,
    pub timeout: Option<Duration>,
    extract_path: PathBuf,
    pubkey: String,
    configure: Option<Configure>,
}
impl Update {
    /// Downloads the package and returns its bytes once they are verified.
    pub async fn download<C: FnMut(usize, Option<u64>), D: FnOnce()>(
        &self,
        mut on_chunk: C,
        on_download_finish: D,
    ) -> Result<Vec<u8>> {
        let client = client(self.timeout, &self.configure)?;
        let request = client.get(self.download_url.clone());
        let request = request.header(ACCEPT, "application/octet-stream");
        let response = request.send().await?;
        if !response.status().is_success() {
            return Err(Error::Network(format!(
                "Download request failed with status: {}",
                response.status()
            )));
        }
        let length = response.content_length();
        let mut buffer = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            on_chunk(chunk.len(), length);
            buffer.extend(chunk);
        }
        on_download_finish();
        self.verify(&buffer)?;
        Ok(buffer)
    }

    fn verify(&self, bytes: &[u8]) -> Result<()> {
        verify_signature(bytes, &self.signature, &self.pubkey, &self.version, true)
    }

    /// Replaces the app. It keeps running the old program until it is opened again.
    pub fn install(&self, bytes: impl AsRef<[u8]>) -> Result<()> {
        self.verify(bytes.as_ref())?;
        self.install_inner(bytes.as_ref())
    }

    /// ### Expected structure:
    /// ├── [AppName]_[version]_x64.app.tar.gz       # GZ generated by tauri-bundler
    /// │   └──[AppName].app                         # Main application
    /// │      └── Contents                          # Application contents...
    /// │          └── ...
    /// └── ...
    fn install_inner(&self, bytes: &[u8]) -> Result<()> {
        use flate2::read::GzDecoder;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let cursor = std::io::Cursor::new(bytes);

        // The app is moved with renames, which only work within one file system, so the
        // temp dirs for backup and extraction go on the app's volume: in the system temp
        // dir when it is there, and next to the app otherwise. If neither is, refuse now
        // rather than fail after the current app has been moved away. The renames act on
        // the install path itself, so a symlink there is not followed.
        let app_dev = std::fs::symlink_metadata(&self.extract_path)?.dev();
        let tmp_root = [
            Some(std::env::temp_dir()),
            self.extract_path.parent().map(Path::to_path_buf),
        ]
        .into_iter()
        .flatten()
        .find(|dir| dir.metadata().is_ok_and(|m| m.dev() == app_dev))
        .ok_or(Error::TempDirNotOnSameMountPoint)?;

        let tmp_backup_dir = tempfile::Builder::new()
            .prefix("tauri_current_app")
            .tempdir_in(&tmp_root)?;

        let tmp_extract_dir = tempfile::Builder::new()
            .prefix("tauri_updated_app")
            .tempdir_in(&tmp_root)?;

        let decoder = GzDecoder::new(cursor);
        let mut archive = tar::Archive::new(decoder);

        // Extract files to temporary directory
        for entry in archive.entries()? {
            let mut entry = entry?;
            let collected_path: PathBuf = entry.path()?.iter().skip(1).collect();
            let extraction_path = tmp_extract_dir.path().join(&collected_path);

            // Ensure parent directories exist
            if let Some(parent) = extraction_path.parent() {
                std::fs::create_dir_all(parent)?;
            }

            if let Err(err) = entry.unpack(&extraction_path) {
                // Cleanup on error
                std::fs::remove_dir_all(tmp_extract_dir.path()).ok();
                return Err(err.into());
            }
        }

        // The temp dir becomes the installed bundle's root, and tempfile creates it
        // with mode 0700, which stops every other user of the machine from launching
        // the updated app.
        std::fs::set_permissions(
            tmp_extract_dir.path(),
            std::fs::Permissions::from_mode(0o755),
        )?;

        // Exchange the current app and the new one in a single step where the file
        // system supports it, so the install path is never empty; the previous app
        // then sits in the extraction temp dir, which is removed on drop. Where the
        // swap is not supported, fall back to two renames with a restore on failure.
        // File systems report that with different errors (`ENOTSUP` on HFS+,
        // `EOPNOTSUPP`, `ENOSYS` or `EINVAL` elsewhere), so anything but a permission
        // error, which needs the privileged install instead, gets the fallback.
        let backup = tmp_backup_dir.path().join("current_app");
        let moved = match swap_bundle(&self.extract_path, tmp_extract_dir.path()) {
            Err(err) if err.kind() != std::io::ErrorKind::PermissionDenied => {
                replace_bundle(&self.extract_path, tmp_extract_dir.path(), &backup)
            }
            other => other,
        };
        let need_authorization = match moved {
            Ok(()) => false,
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => true,
            Err(err) => {
                if let Some(kept) = keep_backup_if_not_restored(
                    &self.extract_path,
                    tmp_backup_dir,
                    &backup,
                    std::env::home_dir().as_deref(),
                ) {
                    return Err(Error::PreviousAppNotRestored(kept));
                }
                std::fs::remove_dir_all(tmp_extract_dir.path()).ok();
                return Err(err.into());
            }
        };

        if need_authorization {
            // Use AppleScript to swap the bundles, or move them where the file system
            // cannot swap, with admin privileges: the current app is only deleted once
            // the new one is in place.
            let apple_script = format!(
                "do shell script {} with administrator privileges",
                applescript_string(&privileged_install_command(
                    &self.extract_path,
                    tmp_extract_dir.path(),
                    &backup
                ))
            );

            let (tx, rx) = std::sync::mpsc::channel();
            on_main_thread(move || {
                let mut script =
                    osakit::Script::new_from_source(osakit::Language::AppleScript, &apple_script);
                let result = match script.compile() {
                    Ok(()) => script.execute().map(|_| ()).map_err(|e| e.to_string()),
                    Err(e) => Err(e.to_string()),
                };
                let _ = tx.send(result);
            });
            let result = rx.recv().unwrap_or_else(|e| Err(e.to_string()));

            if result.is_err() {
                if let Some(kept) = keep_backup_if_not_restored(
                    &self.extract_path,
                    tmp_backup_dir,
                    &backup,
                    std::env::home_dir().as_deref(),
                ) {
                    return Err(Error::PreviousAppNotRestored(kept));
                }
                std::fs::remove_dir_all(tmp_extract_dir.path()).ok();
                return Err(Error::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "Failed to move the new app into place",
                )));
            }
        }

        let _ = std::process::Command::new("touch")
            .arg(&self.extract_path)
            .status();

        Ok(())
    }
}

/// AppleScript asks for the password in the app's own name only on the main thread.
fn on_main_thread<F: FnOnce() + Send + 'static>(work: F) {
    use std::ffi::c_void;
    #[repr(C)]
    struct Queue([u8; 0]);
    extern "C" {
        static _dispatch_main_q: Queue;
        fn dispatch_async_f(
            queue: *const Queue,
            data: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }
    extern "C" fn run<F: FnOnce()>(data: *mut c_void) {
        // SAFETY: `data` is the box below, handed over exactly once.
        let work = unsafe { Box::from_raw(data as *mut F) };
        work()
    }
    // SAFETY: the main queue lives as long as the process and runs `run` once with `data`.
    unsafe {
        dispatch_async_f(
            &_dispatch_main_q,
            Box::into_raw(Box::new(work)) as *mut c_void,
            run::<F>,
        )
    }
}

/// Exchange `target` and `staged` atomically, so there is no instant at which
/// `target` does not exist. APFS supports the swap; other file systems return an
/// error, and the caller falls back to [`replace_bundle`].
fn swap_bundle(target: &Path, staged: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let from = CString::new(staged.as_os_str().as_bytes())?;
    let to = CString::new(target.as_os_str().as_bytes())?;
    // SAFETY: both pointers are valid NUL-terminated strings that outlive the call,
    // and `renamex_np` only reads them.
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Move `staged` into `target`, keeping what was at `target` in `backup` until the
/// move has succeeded. If the second rename fails, the first is undone so `target`
/// is left exactly as it was. Both renames must be within one file system.
fn replace_bundle(target: &Path, staged: &Path, backup: &Path) -> std::io::Result<()> {
    std::fs::rename(target, backup)?;
    if let Err(err) = std::fs::rename(staged, target) {
        // Best effort: the error worth reporting is the one from the failed move.
        let _ = std::fs::rename(backup, target);
        return Err(err);
    }
    Ok(())
}

/// Exchanges the two paths it is given like [`swap_bundle`], for the privileged install:
/// the shell has no command for the swap, but `osascript` running this JavaScript for
/// Automation can call `renamex_np` (`2` is `RENAME_SWAP`), and ships with every macOS.
/// It prints `swapped` or `failed`, so the caller can tell a swap that did not happen
/// from an `osascript` failure that leaves unknown whether it did.
const SWAP_BUNDLE_JXA: &str = r#"function run(argv) {
  ObjC.import("stdio");
  return $.renamex_np(argv[0], argv[1], 2) === 0 ? "swapped" : "failed";
}"#;

/// The shell command the privileged install runs: the same swap as [`swap_bundle`], and
/// where the file system cannot swap, the same moves as [`replace_bundle`], deleting the
/// previous app only once the new one is in place. The moves only run once the swap is
/// known not to have happened, since after a swap they would put the previous app back.
fn privileged_install_command(target: &Path, staged: &Path, backup: &Path) -> String {
    let swap = sh_quote(Path::new(SWAP_BUNDLE_JXA));
    let target = sh_quote(target);
    let staged = sh_quote(staged);
    let backup = sh_quote(backup);
    format!(
        "case \"$(/usr/bin/osascript -l JavaScript -e {swap} {staged} {target} 2>/dev/null)\" in swapped) rm -rf {staged};; failed) mv -f {target} {backup} && {{ mv -f {staged} {target} || {{ mv -f {backup} {target}; exit 1; }}; }} && rm -rf {backup};; *) exit 1;; esac"
    )
}

/// Quotes `path` as a single `sh` word, whatever characters it holds.
fn sh_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// Quotes `s` as an AppleScript string literal.
fn applescript_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', r"\\").replace('"', "\\\""))
}

/// After a failed install, returns where the previous app is if it never made it back to
/// `target`. `backup` is then the only copy left, and usually sits in the system temp dir,
/// which macOS empties on its own, so it is moved next to `target`, or to `fallback_dir`
/// (the home folder) when that is not writable, as `<name> (previous version).app`. If
/// neither works, `backup_dir` is kept rather than deleted on drop as it otherwise is.
fn keep_backup_if_not_restored(
    target: &Path,
    backup_dir: tempfile::TempDir,
    backup: &Path,
    fallback_dir: Option<&Path>,
) -> Option<PathBuf> {
    if std::fs::symlink_metadata(target).is_ok() || std::fs::symlink_metadata(backup).is_err() {
        return None;
    }

    let mut name = target.file_stem().unwrap_or_default().to_os_string();
    name.push(" (previous version)");
    if let Some(extension) = target.extension() {
        name.push(".");
        name.push(extension);
    }
    let kept = [target.parent(), fallback_dir]
        .into_iter()
        .flatten()
        .map(|dir| dir.join(&name))
        // `rename` replaces an empty directory, so never move onto anything already there
        .filter(|kept| std::fs::symlink_metadata(kept).is_err())
        .find(|kept| std::fs::rename(backup, kept).is_ok());

    match kept {
        Some(kept) => Some(kept),
        None => {
            let _ = backup_dir.keep();
            Some(backup.to_path_buf())
        }
    }
}

fn parse_version<'de, D>(deserializer: D) -> std::result::Result<Version, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let str = String::deserialize(deserializer)?;

    Version::from_str(str.trim_start_matches('v')).map_err(serde::de::Error::custom)
}

// Validate signature
fn verify_signature(
    data: &[u8],
    release_signature: &str,
    pub_key: &str,
    announced_version: &str,
    require_signed_version: bool,
) -> Result<()> {
    // we need to convert the pub key
    let pub_key_decoded = base64_to_string(pub_key)?;
    let public_key = PublicKey::decode(&pub_key_decoded)?;
    let signature_base64_decoded = base64_to_string(release_signature)?;
    let signature = Signature::decode(&signature_base64_decoded)?;

    // Validate signature or bail out
    public_key.verify(data, &signature, true)?;

    // Only now is the trusted comment usable: minisign's global signature covers it, and
    // `verify` above is what checks that global signature. Reading it before this point would
    // be trusting attacker controlled data.
    verify_signed_version(
        signature.trusted_comment(),
        announced_version,
        require_signed_version,
    )
}

/// Checks the version the artifact was signed for against the version the update endpoint
/// announced.
///
/// The endpoint response is not signed, so its `version` field on its own does not prove which
/// release the `url` and `signature` actually point at. Comparing it against the signed version
/// is what stops a tampered response from pairing a new version number with an older release.
fn verify_signed_version(
    trusted_comment: &str,
    announced_version: &str,
    require_signed_version: bool,
) -> Result<()> {
    let Some(signed_version) = signed_version(trusted_comment) else {
        // Signatures produced before the Tauri CLI started recording the version carry none, so
        // this can only be enforced when the app opts in. Note that leaving it off means an
        // attacker can bypass the check outright by serving one of those older signatures.
        return if require_signed_version {
            Err(Error::MissingSignedVersion)
        } else {
            Ok(())
        };
    };

    // compare as semver so that equivalent spellings like `1.2.3` and `v1.2.3` match, falling
    // back to a literal comparison for versions that are not valid semver
    let matches = match (
        Version::from_str(signed_version.trim_start_matches('v')),
        Version::from_str(announced_version.trim_start_matches('v')),
    ) {
        (Ok(signed), Ok(announced)) => signed == announced,
        _ => signed_version == announced_version,
    };

    if matches {
        Ok(())
    } else {
        Err(Error::SignedVersionMismatch {
            signed: signed_version.to_string(),
            announced: announced_version.to_string(),
        })
    }
}

/// Reads the `version` field out of a signature's trusted comment, which the Tauri CLI writes as
/// tab separated `key:value` pairs, e.g. `timestamp:1700000000\tfile:app.tar.gz\tversion:1.2.3`.
fn signed_version(trusted_comment: &str) -> Option<&str> {
    trusted_comment
        .split('\t')
        .find_map(|field| field.strip_prefix("version:"))
}

fn base64_to_string(base64_string: &str) -> Result<String> {
    let decoded_string = &base64::engine::general_purpose::STANDARD.decode(base64_string)?;
    let result = std::str::from_utf8(decoded_string)
        .map_err(|_| Error::SignatureUtf8(base64_string.into()))?
        .to_string();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::{signed_version, verify_signed_version};
    use crate::Error;

    const CURRENT: &str = "timestamp:1700000000\tfile:app_1.2.3_x64.msi.zip\tversion:1.2.3";
    // signatures produced before the CLI started embedding the version
    const LEGACY: &str = "timestamp:1600000000\tfile:app_1.0.0_x64.msi.zip";

    #[test]
    fn reads_the_signed_version() {
        assert_eq!(signed_version(CURRENT), Some("1.2.3"));
        assert_eq!(signed_version(LEGACY), None);
        // must not match on a field that merely ends in `version:`
        assert_eq!(signed_version("timestamp:1\tfile:app-version:2.zip"), None);
    }

    #[test]
    fn accepts_a_matching_version() {
        assert!(verify_signed_version(CURRENT, "1.2.3", true).is_ok());
        assert!(verify_signed_version(CURRENT, "1.2.3", false).is_ok());
        // the endpoint and the CLI may spell the same version differently
        assert!(verify_signed_version(CURRENT, "v1.2.3", true).is_ok());
    }

    #[test]
    fn rejects_a_version_the_artifact_was_not_signed_for() {
        // the rollback the flag exists to stop: an old artifact announced as a new version
        let err = verify_signed_version(CURRENT, "9.9.9", false).unwrap_err();
        assert!(
            matches!(err, Error::SignedVersionMismatch { ref signed, ref announced }
                if signed == "1.2.3" && announced == "9.9.9"),
            "unexpected error: {err}"
        );
        // rejected regardless of whether the app opted in, since the signature does say
        // which version it covers
        assert!(verify_signed_version(CURRENT, "9.9.9", true).is_err());
        assert!(verify_signed_version(CURRENT, "1.2.4", true).is_err());
    }

    #[test]
    fn only_requires_a_signed_version_when_configured() {
        assert!(verify_signed_version(LEGACY, "9.9.9", false).is_ok());
        assert!(matches!(
            verify_signed_version(LEGACY, "9.9.9", true).unwrap_err(),
            Error::MissingSignedVersion
        ));
    }

    #[test]
    fn compares_non_semver_versions_literally() {
        let comment = "timestamp:1700000000\tfile:app.zip\tversion:2024-01-01";
        assert!(verify_signed_version(comment, "2024-01-01", true).is_ok());
        assert!(verify_signed_version(comment, "2024-01-02", true).is_err());
    }

    #[test]
    fn replace_bundle_moves_the_staged_bundle_into_place() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("App.app");
        let staged = dir.path().join("staged");
        let backup = dir.path().join("backup");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("version"), "old").unwrap();
        std::fs::create_dir(&staged).unwrap();
        std::fs::write(staged.join("version"), "new").unwrap();

        super::replace_bundle(&target, &staged, &backup).unwrap();

        assert_eq!(
            std::fs::read_to_string(target.join("version")).unwrap(),
            "new"
        );
        assert_eq!(
            std::fs::read_to_string(backup.join("version")).unwrap(),
            "old"
        );
        assert!(!staged.exists());
    }

    fn is_apfs(path: &std::path::Path) -> bool {
        use std::os::unix::ffi::OsStrExt;

        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: `path` is NUL-terminated and `stat` is a valid `statfs` to write to.
        assert_eq!(unsafe { libc::statfs(path.as_ptr(), &mut stat) }, 0);
        // SAFETY: `f_fstypename` is a NUL-terminated string filled in by `statfs`.
        let name = unsafe { std::ffi::CStr::from_ptr(stat.f_fstypename.as_ptr()) };
        name.to_bytes() == b"apfs"
    }

    #[test]
    fn swap_bundle_exchanges_the_two_bundles_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("App.app");
        let staged = dir.path().join("staged");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("version"), "old").unwrap();
        std::fs::create_dir(&staged).unwrap();
        std::fs::write(staged.join("version"), "new").unwrap();

        // A temp dir on a file system without swap support proves nothing here, but on
        // APFS the swap has to work: the install would otherwise always fall back.
        if !is_apfs(dir.path()) {
            return;
        }
        super::swap_bundle(&target, &staged).unwrap();

        assert_eq!(
            std::fs::read_to_string(target.join("version")).unwrap(),
            "new"
        );
        assert_eq!(
            std::fs::read_to_string(staged.join("version")).unwrap(),
            "old"
        );
    }

    #[test]
    fn replace_bundle_restores_the_current_bundle_when_the_move_fails() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("App.app");
        let backup = dir.path().join("backup");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("version"), "old").unwrap();
        let missing = dir.path().join("missing");

        let err = super::replace_bundle(&target, &missing, &backup).unwrap_err();

        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(
            std::fs::read_to_string(target.join("version")).unwrap(),
            "old"
        );
        assert!(!backup.exists());
    }

    /// A directory whose name `sh` and AppleScript would both misread unquoted.
    fn hostile_dir() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("it's \"a\" \\ $(touch pwned) `dir`\n")
            .tempdir()
            .unwrap()
    }

    fn assert_privileged_install_command_moved(dir: &std::path::Path) {
        let target = dir.join("Bob's \"App\".app");
        assert_eq!(
            std::fs::read_to_string(target.join("version")).unwrap(),
            "new"
        );
        assert!(!dir.join("staged").exists());
        assert!(!dir.join("backup").exists());
        assert!(!dir.join("pwned").exists());
    }

    fn stage_privileged_install(dir: &std::path::Path) -> String {
        let target = dir.join("Bob's \"App\".app");
        let staged = dir.join("staged");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("version"), "old").unwrap();
        std::fs::create_dir(&staged).unwrap();
        std::fs::write(staged.join("version"), "new").unwrap();
        super::privileged_install_command(&target, &staged, &dir.join("backup"))
    }

    #[test]
    fn privileged_install_command_quotes_every_path() {
        let dir = hostile_dir();
        let command = stage_privileged_install(dir.path());

        let status = std::process::Command::new("sh")
            .arg("-c")
            .arg(&command)
            .current_dir(dir.path())
            .status()
            .unwrap();

        assert!(status.success());
        assert_privileged_install_command_moved(dir.path());
    }

    /// The command the install runs, wrapped the way it is handed to AppleScript, only without
    /// `with administrator privileges` so it runs without a prompt.
    #[test]
    fn privileged_install_script_quotes_every_path() {
        let dir = hostile_dir();
        let command = stage_privileged_install(dir.path());

        let output = std::process::Command::new("osascript")
            .arg("-e")
            .arg(format!(
                "do shell script {}",
                super::applescript_string(&command)
            ))
            .current_dir(dir.path())
            .output()
            .unwrap();

        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_privileged_install_command_moved(dir.path());
    }

    /// The privileged install swaps the bundles where the file system can, so on APFS it
    /// never touches the backup: one in a directory that does not exist must not matter.
    #[test]
    fn privileged_install_command_swaps_the_bundles() {
        let dir = tempfile::tempdir().unwrap();
        if !is_apfs(dir.path()) {
            return;
        }
        let target = dir.path().join("App.app");
        let staged = dir.path().join("staged");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("version"), "old").unwrap();
        std::fs::create_dir(&staged).unwrap();
        std::fs::write(staged.join("version"), "new").unwrap();
        let backup = dir.path().join("missing").join("backup");

        let status = std::process::Command::new("sh")
            .arg("-c")
            .arg(super::privileged_install_command(&target, &staged, &backup))
            .status()
            .unwrap();

        assert!(status.success());
        assert_eq!(
            std::fs::read_to_string(target.join("version")).unwrap(),
            "new"
        );
        assert!(!staged.exists());
    }

    #[test]
    fn keeps_the_backup_when_the_previous_app_was_not_restored() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("App.app");
        let backup_dir = tempfile::tempdir_in(dir.path()).unwrap();
        let backup_dir_path = backup_dir.path().to_path_buf();
        let backup = backup_dir_path.join("current_app");
        std::fs::create_dir(&backup).unwrap();
        std::fs::write(backup.join("version"), "old").unwrap();

        let kept = super::keep_backup_if_not_restored(&target, backup_dir, &backup, None);

        let expected = dir.path().join("App (previous version).app");
        assert_eq!(kept.as_deref(), Some(expected.as_path()));
        assert_eq!(
            std::fs::read_to_string(expected.join("version")).unwrap(),
            "old"
        );
        assert!(!backup_dir_path.exists());
    }

    #[test]
    fn moves_the_backup_to_the_fallback_dir_when_it_cannot_go_next_to_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("App.app");
        std::fs::write(dir.path().join("App (previous version).app"), "other").unwrap();
        let backup_dir = tempfile::tempdir_in(dir.path()).unwrap();
        let backup = backup_dir.path().join("current_app");
        std::fs::create_dir(&backup).unwrap();
        std::fs::write(backup.join("version"), "old").unwrap();
        let fallback = tempfile::tempdir_in(dir.path()).unwrap();

        let kept =
            super::keep_backup_if_not_restored(&target, backup_dir, &backup, Some(fallback.path()));

        let expected = fallback.path().join("App (previous version).app");
        assert_eq!(kept.as_deref(), Some(expected.as_path()));
        assert_eq!(
            std::fs::read_to_string(expected.join("version")).unwrap(),
            "old"
        );
    }

    #[test]
    fn keeps_the_backup_in_place_when_it_cannot_be_moved() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("App.app");
        // A file where the backup would go next to the app, which must not be replaced
        std::fs::write(dir.path().join("App (previous version).app"), "other").unwrap();
        let backup_dir = tempfile::tempdir_in(dir.path()).unwrap();
        let backup_dir_path = backup_dir.path().to_path_buf();
        let backup = backup_dir_path.join("current_app");
        std::fs::create_dir(&backup).unwrap();
        std::fs::write(backup.join("version"), "old").unwrap();
        let missing = dir.path().join("missing");

        let kept = super::keep_backup_if_not_restored(&target, backup_dir, &backup, Some(&missing));

        assert_eq!(kept.as_deref(), Some(backup.as_path()));
        assert_eq!(
            std::fs::read_to_string(backup.join("version")).unwrap(),
            "old"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("App (previous version).app")).unwrap(),
            "other"
        );
    }

    #[test]
    fn drops_the_backup_when_the_previous_app_is_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("App.app");
        std::fs::create_dir(&target).unwrap();
        let backup_dir = tempfile::tempdir_in(dir.path()).unwrap();
        let backup_dir_path = backup_dir.path().to_path_buf();
        let backup = backup_dir_path.join("current_app");
        std::fs::create_dir(&backup).unwrap();

        assert!(super::keep_backup_if_not_restored(&target, backup_dir, &backup, None).is_none());
        assert!(!backup_dir_path.exists());
    }

    // A throwaway key pair made with `tauri signer generate`, and the signature of the payload
    // `test` made with `tauri signer sign --app-version 2.0.0`. Both are from the plugin.
    const PUBLIC_KEY: &str = "untrusted comment: minisign public key: A49EF4746FA6E6D7\nRWTX5qZvdPSepDGWg2bz8n6ArQnBMwgQK1geVosorcbLzcunD+KJ+cYe";
    const SIGNATURE: &str = "untrusted comment: signature from tauri secret key\nRUTX5qZvdPSepPF2zsjvP/L/TQtBLRnWRvaq+4omK1UEugtQp/USrGiI1v762sDy3id3aor7bRC9ETyeot6lMHHrWoZ5hjUM1Qc=\ntrusted comment: timestamp:1791649051\tfile:payload\tversion:2.0.0\nDDq2CLOEl5cQmC2eJRHlnZPVViOZsu1CjpPKQoei4A/XBfkDqGO0B+QMrcrHgEQ5qV3mne75tdFWhJpqUXh9AA==";

    fn encode(value: &str) -> String {
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, value)
    }

    fn updater(current: &str, bundle: &std::path::Path) -> super::Updater {
        super::Updater {
            current: current.parse().unwrap(),
            bundle: bundle.into(),
            builder: super::UpdaterBuilder {
                current: current.into(),
                pubkey: encode(PUBLIC_KEY),
                endpoints: Vec::new(),
                timeout: None,
                configure: None,
            },
        }
    }

    fn release(version: &str, platform: &str) -> super::RemoteRelease {
        serde_json::from_value(serde_json::json!({
            "version": version, "notes": "Notes", "pub_date": "2026-01-01T00:00:00Z",
            "platforms": {(platform): {"signature": encode(SIGNATURE), "url": "https://example.invalid/app"}}
        }))
        .unwrap()
    }

    #[test]
    fn only_a_higher_version_is_an_update() {
        let app = std::path::Path::new("App.app");
        for (current, announced, expected) in [
            ("1.0.0", "v2.0.0", true),
            ("0.3.2", "0.4.0", true),
            ("2.0.0", "2.0.0", false),
            ("2.0.1", "2.0.0", false),
            ("2.0.0-beta.1", "2.0.0", true),
        ] {
            let update = updater(current, app).update_from(release(announced, "darwin-aarch64"));
            assert_eq!(update.unwrap().is_some(), expected, "{current} {announced}");
        }
        let missing = updater("1.0.0", app).update_from(release("2.0.0", "windows-x86_64"));
        assert!(matches!(missing, Err(Error::TargetNotFound(_))));
        // An older release without this platform is no error.
        let old = updater("3.0.0", app).update_from(release("2.0.0", "windows-x86_64"));
        assert!(old.unwrap().is_none());
    }

    #[test]
    fn rejects_changed_packages_and_other_versions() {
        let app = std::path::Path::new("App.app");
        let check = |version: &str, bytes: &[u8]| {
            let update = updater("1.0.0", app).update_from(release(version, "darwin-aarch64"));
            update.unwrap().unwrap().verify(bytes)
        };
        check("2.0.0", b"test").unwrap();
        assert!(matches!(check("2.0.0", b"tess"), Err(Error::Minisign(_))));
        assert!(matches!(
            check("3.0.0", b"test"),
            Err(Error::SignedVersionMismatch { .. })
        ));
    }

    #[test]
    fn a_broken_archive_leaves_the_app_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("App.app");
        std::fs::create_dir(&app).unwrap();
        std::fs::write(app.join("version"), "old").unwrap();
        let update = updater("1.0.0", &app).update_from(release("2.0.0", "darwin-aarch64"));
        let update = update.unwrap().unwrap();
        assert!(update.install_inner(b"not an archive").is_err());
        assert_eq!(std::fs::read_to_string(app.join("version")).unwrap(), "old");

        let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        let mut header = tar::Header::new_gnu();
        header.set_size(3);
        header.set_mode(0o755);
        archive
            .append_data(&mut header, "New.app/version", &b"new"[..])
            .unwrap();
        let bytes = archive.into_inner().unwrap().finish().unwrap();
        update.install_inner(&bytes).unwrap();
        assert_eq!(std::fs::read_to_string(app.join("version")).unwrap(), "new");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
