use crate::options::Endpoint;
use anyhow::{ensure, Result};
use windows_sys::Win32::{
    Foundation::ERROR_NOT_FOUND,
    Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    },
};

// Development builds of the native app set another name, so they never touch saved keys.
const PREFIX: &str = match option_env!("STUDYPAL_KEYCHAIN") {
    Some(name) => name,
    None => "StudyPal",
};

fn name(service: &str, endpoint: &Endpoint) -> Result<String> {
    ensure!(matches!(service, "chat" | "asr" | "tts"), "未知服务");
    let origin = endpoint.base()?.origin().ascii_serialization();
    Ok(format!("{PREFIX}/{service}/{origin}"))
}

fn target(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

pub fn get(service: &str, endpoint: &Endpoint) -> Result<Option<String>> {
    let name = name(service, endpoint)?;
    if crate::test_mode::data_dir().is_some() {
        return Ok(crate::test_mode::key(&name));
    }
    let target = target(&name);
    let mut ptr = std::ptr::null_mut();
    if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) } == 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
            return Ok(None);
        }
        return Err(err.into());
    }
    // Windows owns the allocation until CredFree. Copy it before releasing it.
    let bytes = unsafe {
        let c = &*ptr;
        let result = if c.CredentialBlobSize == 0 {
            vec![]
        } else {
            std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec()
        };
        CredFree(ptr.cast());
        result
    };
    Ok(Some(String::from_utf8(bytes)?))
}

#[tauri::command]
pub fn save_service_key(service: String, url: String, key: String) -> Result<(), String> {
    let name = name(
        &service,
        &Endpoint {
            url,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    if crate::test_mode::data_dir().is_some() {
        crate::test_mode::save_key(&name, &key);
        return Ok(());
    }
    let mut target = target(&name);
    let ok = if key.is_empty() {
        unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) }
    } else {
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            CredentialBlob: key.as_ptr().cast_mut(),
            CredentialBlobSize: key.len().try_into().map_err(|_| "密钥过长")?,
            ..Default::default()
        };
        unsafe { CredWriteW(&cred, 0) }
    };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        if !key.is_empty() || err.raw_os_error() != Some(ERROR_NOT_FOUND as i32) {
            return Err(format!("无法更新 Windows 凭据: {err}"));
        }
    }
    Ok(())
}
