// Taken from tauri-plugin-updater 2.14.1, reduced to what StudyPal uses.
// Copyright 2019-2023 Tauri Programme within The Commons Conservancy
// SPDX-License-Identifier: Apache-2.0
// SPDX-License-Identifier: MIT
//! Updates the native apps the same way Tauri updates the earlier versions, under the same
//! names, so `src/updates.rs` builds unchanged and both kinds of app read one release.

use base64::Engine;
use futures_util::StreamExt;
use minisign_verify::{PublicKey, Signature};
use reqwest::{header::ACCEPT, ClientBuilder, StatusCode};
use semver::Version;
use serde::Deserialize;
use std::{collections::HashMap, path::PathBuf, str::FromStr, sync::Arc, time::Duration};
use tauri::{Manager, Url};

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
mod platform;
use platform::{bundle_of, TARGET};

const USER_AGENT: &str = "studypal-updater";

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

/// An update an endpoint announced.
#[derive(Clone)]
pub struct Update {
    pub body: Option<String>,
    pub version: String,
    pub download_url: Url,
    pub signature: String,
    pub timeout: Option<Duration>,
    #[cfg_attr(windows, allow(dead_code))]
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

    // A throwaway key pair made with `tauri signer generate`, and the signature of the payload
    // `test` made with `tauri signer sign --app-version 2.0.0`. Both are from the plugin.
    const PUBLIC_KEY: &str = "untrusted comment: minisign public key: A49EF4746FA6E6D7\nRWTX5qZvdPSepDGWg2bz8n6ArQnBMwgQK1geVosorcbLzcunD+KJ+cYe";
    const SIGNATURE: &str = "untrusted comment: signature from tauri secret key\nRUTX5qZvdPSepPF2zsjvP/L/TQtBLRnWRvaq+4omK1UEugtQp/USrGiI1v762sDy3id3aor7bRC9ETyeot6lMHHrWoZ5hjUM1Qc=\ntrusted comment: timestamp:1791649051\tfile:payload\tversion:2.0.0\nDDq2CLOEl5cQmC2eJRHlnZPVViOZsu1CjpPKQoei4A/XBfkDqGO0B+QMrcrHgEQ5qV3mne75tdFWhJpqUXh9AA==";

    fn encode(value: &str) -> String {
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, value)
    }

    pub(crate) fn updater(current: &str, bundle: &std::path::Path) -> super::Updater {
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

    pub(crate) fn release(version: &str, platform: &str) -> super::RemoteRelease {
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
            let update = updater(current, app).update_from(release(announced, super::TARGET));
            assert_eq!(update.unwrap().is_some(), expected, "{current} {announced}");
        }
        let missing = updater("1.0.0", app).update_from(release("2.0.0", "linux-x86_64"));
        assert!(matches!(missing, Err(Error::TargetNotFound(_))));
        // An older release without this platform is no error.
        let old = updater("3.0.0", app).update_from(release("2.0.0", "linux-x86_64"));
        assert!(old.unwrap().is_none());
    }

    #[test]
    fn rejects_changed_packages_and_other_versions() {
        let app = std::path::Path::new("App.app");
        let check = |version: &str, bytes: &[u8]| {
            let update = updater("1.0.0", app).update_from(release(version, super::TARGET));
            update.unwrap().unwrap().verify(bytes)
        };
        check("2.0.0", b"test").unwrap();
        assert!(matches!(check("2.0.0", b"tess"), Err(Error::Minisign(_))));
        assert!(matches!(
            check("3.0.0", b"test"),
            Err(Error::SignedVersionMismatch { .. })
        ));
    }
}
