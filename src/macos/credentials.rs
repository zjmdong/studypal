use crate::options::Endpoint;
use anyhow::{anyhow, ensure, Result};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use std::{
    collections::BTreeMap,
    sync::{Condvar, Mutex},
    time::Duration,
};

// All keys live in one keychain item. An ad-hoc signed app is a new app to the
// keychain after every update, and macOS asks once per item, so one item means
// one prompt. The item is read once at launch and kept in memory.
// Development builds of the native app set another name, so they never touch saved keys.
const SERVICE: &str = match option_env!("STUDYPAL_KEYCHAIN") {
    Some(name) => name,
    None => "StudyPal",
};
const ITEM: &str = "service-keys";
const NOT_FOUND: i32 = -25300; // errSecItemNotFound

static KEYS: Mutex<Option<BTreeMap<String, String>>> = Mutex::new(None);

fn account(service: &str, endpoint: &Endpoint) -> Result<String> {
    ensure!(matches!(service, "chat" | "asr" | "tts"), "未知服务");
    Ok(format!(
        "StudyPal/{service}/{}",
        endpoint.base()?.origin().ascii_serialization()
    ))
}

fn read() -> Result<BTreeMap<String, String>> {
    match get_generic_password(SERVICE, ITEM) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.code() == NOT_FOUND => Ok(BTreeMap::new()),
        Err(e) => Err(anyhow!("无法读取钥匙串：{e}")),
    }
}

// Set once the camera and microphone prompts at launch are answered. Until then a
// keychain read waits, so its prompt comes after theirs instead of in between.
static PERMISSIONS_ASKED: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn wait_for_permissions() {
    let (asked, changed) = &PERMISSIONS_ASKED;
    let guard = asked.lock().unwrap();
    // Bounded, so a launch that never asks (such as an update test) cannot hang.
    if let Ok((mut guard, _)) =
        changed.wait_timeout_while(guard, Duration::from_secs(120), |asked| !*asked)
    {
        *guard = true;
    }
}

fn with_keys<T>(f: impl FnOnce(&mut BTreeMap<String, String>) -> Result<T>) -> Result<T> {
    wait_for_permissions();
    let mut cache = KEYS.lock().unwrap();
    if cache.is_none() {
        *cache = Some(read()?);
    }
    f(cache.as_mut().unwrap())
}

/// Reads the keychain at launch, after the camera and microphone prompts, so its one
/// access prompt appears then rather than mid-session. After "Always Allow" macOS does
/// not ask again until the app changes, by an update or a reinstall.
pub fn preload() {
    let (asked, changed) = &PERMISSIONS_ASKED;
    *asked.lock().unwrap() = true;
    changed.notify_all();
    if crate::test_mode::data_dir().is_none() {
        let _ = with_keys(|_| Ok(()));
    }
}

fn store(keys: &BTreeMap<String, String>) -> Result<()> {
    if keys.is_empty() {
        return match delete_generic_password(SERVICE, ITEM) {
            Err(e) if e.code() != NOT_FOUND => Err(anyhow!("无法更新钥匙串：{e}")),
            _ => Ok(()),
        };
    }
    set_generic_password(SERVICE, ITEM, &serde_json::to_vec(keys)?)
        .map_err(|e| anyhow!("无法更新钥匙串：{e}"))
}

pub fn get(service: &str, endpoint: &Endpoint) -> Result<Option<String>> {
    let account = account(service, endpoint)?;
    if crate::test_mode::data_dir().is_some() {
        return Ok(crate::test_mode::key(&account));
    }
    with_keys(|keys| {
        if let Some(key) = keys.get(&account) {
            return Ok(Some(key.clone()));
        }
        // 0.1.12 kept one keychain item per service. Move it into the shared item once.
        match get_generic_password(SERVICE, &account) {
            Ok(bytes) => {
                let key = String::from_utf8(bytes)?;
                keys.insert(account.clone(), key.clone());
                store(keys)?;
                let _ = delete_generic_password(SERVICE, &account);
                Ok(Some(key))
            }
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(anyhow!("无法读取钥匙串：{e}")),
        }
    })
}

#[tauri::command]
pub fn save_service_key(service: String, url: String, key: String) -> Result<(), String> {
    let account = account(
        &service,
        &Endpoint {
            url,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    if crate::test_mode::data_dir().is_some() {
        crate::test_mode::save_key(&account, &key);
        return Ok(());
    }
    with_keys(|keys| {
        let mut next = keys.clone();
        if key.is_empty() {
            next.remove(&account);
        } else {
            next.insert(account.clone(), key);
        }
        if next != *keys {
            store(&next)?;
            *keys = next;
        }
        let _ = delete_generic_password(SERVICE, &account);
        Ok(())
    })
    .map_err(|e| e.to_string())
}
