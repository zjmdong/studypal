use crate::session::Sessions;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State, Url};
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Deserialize)]
struct Source {
    id: String,
    manifest: Url,
    releases: Url,
}

fn sources() -> Result<Vec<Source>, String> {
    let list: Vec<Source> =
        serde_json::from_str(include_str!("update_sources.json")).map_err(|e| e.to_string())?;
    #[cfg(debug_assertions)]
    if let Ok(endpoints) = std::env::var("STUDYPAL_UPDATE_ENDPOINT") {
        let overrides: Vec<_> = endpoints.split(',').collect();
        if overrides.len() != list.len() {
            return Err("Invalid local update endpoints".into());
        }
        return list
            .into_iter()
            .zip(overrides)
            .map(|(mut source, value)| {
                let url = Url::parse(value.trim()).map_err(|e| e.to_string())?;
                if url.scheme() != "http" || url.host_str() != Some("127.0.0.1") {
                    return Err("Local update tests require http://127.0.0.1".into());
                }
                source.releases = url.join("./").map_err(|e| e.to_string())?;
                source.manifest = url;
                Ok(source)
            })
            .collect();
    }
    Ok(list)
}

fn ordered(mut list: Vec<Source>, preferred: &str) -> Vec<Source> {
    if let Some(i) = list.iter().position(|s| s.id == preferred) {
        list[..=i].rotate_right(1);
    }
    list
}

fn update_error(error: tauri_plugin_updater::Error) -> String {
    use tauri_plugin_updater::Error;
    match error {
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::MissingSignedVersion
        | Error::SignedVersionMismatch { .. } => "安装包签名或签名版本无效".into(),
        Error::Reqwest(e) if e.is_timeout() => "连接更新源超时".into(),
        Error::Reqwest(e) if e.is_connect() => "无法连接更新源".into(),
        // The connection was lost in the middle of an answer.
        Error::Reqwest(e) if e.is_request() || e.is_body() || e.is_decode() => {
            "网络连接失败，请检查网络后重试。".into()
        }
        Error::ReleaseNotFound | Error::Serialization(_) => "更新清单不可用".into(),
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => "没有适用的安装包".into(),
        Error::Network(message) => message
            .strip_prefix("Download request failed with status: ")
            .map(|s| format!("HTTP {s}"))
            .unwrap_or(message),
        other => other.to_string(),
    }
}

#[cfg(windows)]
const UPDATE_SUFFIX: &str = "x64-setup.exe";
#[cfg(target_os = "macos")]
const UPDATE_SUFFIX: &str = "aarch64.app.tar.gz";

impl Source {
    fn installer(&self, version: &str, file_suffix: &str) -> Result<Url, String> {
        self.releases
            .join(&format!("v{version}/StudyPal_{version}_{file_suffix}"))
            .map_err(|e| e.to_string())
    }

    async fn check(&self, app: &AppHandle) -> Result<Option<Update>, String> {
        let builder = app
            .updater_builder()
            .endpoints(vec![self.manifest.clone()])
            .map_err(|e| e.to_string())?
            .timeout(Duration::from_secs(8));
        // Apply to the entire redirect chain, including GitHub's asset CDN.
        let builder = builder.configure_client(|client| client.https_only(true));
        #[cfg(debug_assertions)]
        let builder = if self.manifest.scheme() == "http" {
            builder.configure_client(|client| {
                client
                    .no_proxy()
                    .redirect(updater_http::redirect::Policy::none())
            })
        } else {
            builder
        };
        let updater = builder.build().map_err(|e| e.to_string())?;
        let mut update = updater.check().await.map_err(update_error)?;
        if let Some(item) = &mut update {
            if item.download_url != self.installer(&item.version, UPDATE_SUFFIX)? {
                return Err("安装包地址与更新源不符".into());
            }
            item.timeout = Some(Duration::from_secs(180));
        }
        Ok(update)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct UpdateSettings {
    automatic: bool,
    source: String,
    skipped: Option<String>,
}
impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            automatic: true,
            source: "auto".into(),
            skipped: None,
        }
    }
}
#[derive(Clone)]
struct Offer {
    source: Source,
    update: Update,
    mirrors: Vec<Source>,
}
struct Transfer {
    token: CancellationToken,
    verified: Option<(Update, Vec<u8>)>,
}
#[derive(Default)]
pub struct Updates {
    settings: Mutex<UpdateSettings>,
    offer: tokio::sync::Mutex<Option<Offer>>,
    transfer: Mutex<Option<Transfer>>,
}

#[tauri::command]
pub fn get_update_settings(state: State<'_, Updates>) -> UpdateSettings {
    state.settings.lock().unwrap().clone()
}
#[tauri::command]
pub fn set_update_settings(
    state: State<'_, Updates>,
    settings: UpdateSettings,
) -> Result<(), String> {
    if settings.source != "auto" && !sources()?.iter().any(|s| s.id == settings.source) {
        return Err("未知更新源".into());
    }
    *state.settings.lock().unwrap() = settings;
    Ok(())
}

#[tauri::command]
pub async fn skip_update_version(
    state: State<'_, Updates>,
    version: String,
) -> Result<UpdateSettings, String> {
    let offer = state.offer.lock().await;
    if !offer.as_ref().is_some_and(|o| o.update.version == version) {
        return Err("更新信息已过期".into());
    }
    let mut prefs = state.settings.lock().unwrap();
    prefs.skipped = Some(version);
    Ok(prefs.clone())
}

#[derive(Serialize)]
pub struct Notice {
    version: String,
    notes: String,
    source: String,
    skipped: bool,
}

#[tauri::command]
pub async fn check_update(
    app: AppHandle,
    state: State<'_, Updates>,
    preferred: Option<String>,
) -> Result<Option<Notice>, String> {
    let mut slot = state.offer.try_lock().map_err(|_| "更新任务进行中")?;
    if state.transfer.lock().unwrap().is_some() {
        return Err("更新任务进行中".into());
    }
    *slot = None;
    let prefs = state.settings.lock().unwrap().clone();
    let list = ordered(sources()?, preferred.as_deref().unwrap_or(&prefs.source));
    let mut errors = Vec::new();
    for source in &list {
        match source.check(&app).await {
            Ok(Some(update)) => {
                let notice = Notice {
                    skipped: prefs.skipped.as_ref() == Some(&update.version),
                    version: update.version.clone(),
                    notes: update.body.clone().unwrap_or_default(),
                    source: source.id.clone(),
                };
                let mirrors = list.iter().filter(|s| s.id != source.id).cloned().collect();
                *slot = Some(Offer {
                    source: source.clone(),
                    update,
                    mirrors,
                });
                crate::diag!("update", "{} offers {}", source.id, notice.version);
                return Ok(Some(notice));
            }
            Ok(None) => {
                crate::diag!("update", "{}: up to date", source.id);
                return Ok(None);
            }
            Err(e) => errors.push(format!("{}: {e}", source.id)),
        }
    }
    crate::diag!("update", "check failed: {}", errors.join(" · "));
    Err(errors.join(" · "))
}

#[derive(Clone, Serialize)]
struct Progress<'a> {
    source: &'a str,
    received: u64,
    total: Option<u64>,
}

async fn download(app: &AppHandle, offer: &Offer) -> Result<(Update, Vec<u8>), String> {
    let mut errors = Vec::new();
    for (index, source) in std::iter::once(&offer.source)
        .chain(&offer.mirrors)
        .enumerate()
    {
        let report = |received, total| {
            let _ = app.emit_to(
                "main",
                "update-progress",
                Progress {
                    source: &source.id,
                    received,
                    total,
                },
            );
        };
        report(0, None);
        let update = if index == 0 {
            offer.update.clone()
        } else {
            match source.check(app).await {
                Ok(Some(item)) if item.version == offer.update.version => item,
                Ok(_) => {
                    errors.push(format!("{}: 该源缺少此版本", source.id));
                    continue;
                }
                Err(e) => {
                    errors.push(format!("{}: {e}", source.id));
                    continue;
                }
            }
        };
        let mut received = 0;
        let mut last = Instant::now();
        let result = update
            .download(
                |size, total| {
                    received += size as u64;
                    if last.elapsed() >= Duration::from_millis(120) || Some(received) == total {
                        report(received, total);
                        last = Instant::now();
                    }
                },
                || {},
            )
            .await;
        match result {
            Ok(bytes) => return Ok((update, bytes)),
            Err(error) => errors.push(format!("{}: {}", source.id, update_error(error))),
        }
    }
    Err(errors.join(" · "))
}

// Keep verified bytes in memory until the user explicitly confirms the UAC handoff.
#[tauri::command]
pub async fn download_and_install_update(
    app: AppHandle,
    state: State<'_, Updates>,
    version: String,
) -> Result<(), String> {
    let guard = state.offer.try_lock().map_err(|_| "更新任务进行中")?;
    let offer = guard
        .as_ref()
        .filter(|o| o.update.version == version)
        .ok_or("更新信息已过期")?;
    let token = CancellationToken::new();
    {
        let mut active = state.transfer.lock().unwrap();
        if active.is_some() {
            return Err("更新任务进行中".into());
        }
        *active = Some(Transfer {
            token: token.clone(),
            verified: None,
        });
    }
    let result = tokio::select! {
        biased;
        _ = token.cancelled() => Err("已取消下载".into()),
        result = download(&app, offer) => result,
    };
    let mut active = state.transfer.lock().unwrap();
    match (result, active.as_mut()) {
        (Ok(package), Some(transfer)) => {
            crate::diag!("update", "{version} downloaded and verified");
            transfer.verified = Some(package);
            Ok(())
        }
        (Err(error), _) => {
            crate::diag!("update", "download failed: {error}");
            *active = None;
            Err(error)
        }
        _ => Err("已取消下载".into()),
    }
}

#[tauri::command]
pub fn cancel_update(state: State<'_, Updates>) {
    if let Some(active) = state.transfer.lock().unwrap().take() {
        active.token.cancel();
    }
}

#[tauri::command]
pub async fn install_verified_update(
    _app: AppHandle,
    state: State<'_, Updates>,
    sessions: State<'_, Sessions>,
) -> Result<(), String> {
    install_pending(&state, &sessions).await?;
    #[cfg(target_os = "macos")]
    _app.restart();
    #[cfg(not(target_os = "macos"))]
    Ok(())
}

async fn install_pending(state: &Updates, sessions: &Sessions) -> Result<(), String> {
    sessions
        .while_idle(|| {
            let mut active = state.transfer.lock().unwrap();
            let (update, bytes) = active
                .as_ref()
                .and_then(|t| t.verified.as_ref())
                .ok_or("更新信息已过期")?;
            let result = update.install(bytes).map_err(update_error);
            match &result {
                Ok(()) => crate::diag!("update", "{} installed", update.version),
                Err(e) => crate::diag!("update", "install failed: {e}"),
            }
            *active = None;
            result
        })
        .await
}

// Used only by the disposable-key CI build, inside a temporary copy of the app.
#[cfg(all(debug_assertions, target_os = "macos"))]
pub async fn exercise_bundle_update(app: &AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let temp = std::env::temp_dir()
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let bundle = crate::native::contents().ok_or("Missing test bundle")?;
    if !bundle
        .canonicalize()
        .map_err(|e| e.to_string())?
        .starts_with(temp)
        || app.package_info().version.to_string() != "0.1.11-test"
        || std::env::var_os("STUDYPAL_UPDATE_ENDPOINT").is_none()
    {
        return Err("Disposable bundle and loopback sources required".into());
    }
    let offer = check_update(app.clone(), app.state(), None)
        .await?
        .ok_or("Missing test update")?;
    if offer.version != "0.1.12-test" {
        return Err("Unexpected test version".into());
    }
    download_and_install_update(app.clone(), app.state(), offer.version).await?;
    install_pending(&app.state::<Updates>(), &app.state::<Sessions>()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri_plugin_updater::RemoteRelease;

    #[tokio::test]
    async fn a_lost_connection_is_explained() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let half = std::thread::spawn(move || {
            let mut client = server.accept().unwrap().0;
            let _ = client.read(&mut [0; 1024]).unwrap();
            client
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf")
                .unwrap();
        });
        // As the updater does. Another test may have been first.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = updater_http::Client::builder().no_proxy().build().unwrap();
        let answer = client.get(url).send().await.unwrap();
        let error = answer.bytes().await.unwrap_err();
        half.join().unwrap();
        assert_eq!(
            update_error(error.into()),
            "网络连接失败，请检查网络后重试。"
        );
    }

    #[test]
    fn source_order_and_release_manifest() {
        let list: Vec<Source> = serde_json::from_str(include_str!("update_sources.json")).unwrap();
        for (preferred, ids) in [
            ("auto", ["github", "cloudflare"]),
            ("github", ["github", "cloudflare"]),
            ("cloudflare", ["cloudflare", "github"]),
        ] {
            assert_eq!(
                ordered(list.clone(), preferred)
                    .iter()
                    .map(|s| s.id.as_str())
                    .collect::<Vec<_>>(),
                ids
            );
        }
        let expected = [
            "https://github.com/zjmdong/studypal/releases/download/",
            "https://dl-sp-cf.zjmdo.com/studypal/",
        ];
        for (source, prefix) in list.iter().zip(expected) {
            for (platform, suffix) in [
                ("windows-x86_64", "x64-setup.exe"),
                ("darwin-aarch64", "aarch64.app.tar.gz"),
            ] {
                let url = format!("{prefix}v0.1.11-test/StudyPal_0.1.11-test_{suffix}");
                let manifest: RemoteRelease = serde_json::from_value(serde_json::json!({
                    "version":"0.1.11-test", "notes":"Changes", "pub_date":"2026-12-05T12:00:00Z",
                    "platforms":{(platform):{"signature":"encoded","url":url}}
                }))
                .unwrap();
                assert_eq!(
                    manifest.download_url(platform).unwrap(),
                    &source.installer("0.1.11-test", suffix).unwrap()
                );
                assert_eq!(manifest.signature(platform).unwrap(), "encoded");
            }
        }
    }
}
