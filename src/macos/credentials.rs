use crate::options::Endpoint;
use anyhow::{ensure, Result};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

fn account(service: &str, endpoint: &Endpoint) -> Result<String> {
    ensure!(matches!(service, "chat" | "asr" | "tts"), "未知服务");
    Ok(format!(
        "StudyPal/{service}/{}",
        endpoint.base()?.origin().ascii_serialization()
    ))
}

pub fn get(service: &str, endpoint: &Endpoint) -> Result<Option<String>> {
    match get_generic_password("StudyPal", &account(service, endpoint)?) {
        Ok(bytes) => Ok(Some(String::from_utf8(bytes)?)),
        Err(e) if e.code() == -25300 => Ok(None), // errSecItemNotFound
        Err(e) => Err(e.into()),
    }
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
    let result = if key.is_empty() {
        delete_generic_password("StudyPal", &account)
    } else {
        set_generic_password("StudyPal", &account, key.as_bytes())
    };
    match result {
        Err(e) if key.is_empty() && e.code() == -25300 => Ok(()),
        result => result.map_err(|e| e.to_string()),
    }
}
