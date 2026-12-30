//! Root of the backend library for the native apps: the same modules as main.rs,
//! reached through four C functions instead of a WebView.
#![allow(dead_code)]
// The updater here uses the same HTTP client as everything else.
extern crate reqwest as updater_http;

mod chat;
mod cloud;
mod conversations;
#[cfg_attr(target_os = "macos", path = "macos/credentials.rs")]
mod credentials;
mod developer_panel;
mod diagnostics;
mod embedding;
mod live_turn;
mod models;
#[cfg(target_os = "macos")]
#[path = "macos/native.rs"]
mod native;
mod options;
#[cfg_attr(target_os = "macos", path = "macos/pdf.rs")]
mod pdf;
mod scene_source;
mod sensors;
mod session;
mod test_mode;
#[cfg(test)]
mod test_server;
mod tutor_turn;
mod updates;

use serde_json::{json, Value};
use std::{
    ffi::{c_char, CStr},
    sync::OnceLock,
};
use tauri::{AppHandle, Call, Manager, Message};

/// What a callback carries: a reply, an error, an event, or channel data.
const REPLY: u32 = 0;
const FAILED: u32 = 1;
const EVENT: u32 = 2;
const CHANNEL: u32 = 3;
const BYTES: u32 = 4;

/// Called from any thread. The bytes are only valid during the call.
type Callback = extern "C" fn(kind: u32, id: u64, data: *const u8, len: usize);

static APP: OnceLock<(AppHandle, Callback)> = OnceLock::new();

fn send(callback: Callback, kind: u32, id: u64, value: &Value) {
    let text = value.to_string();
    callback(kind, id, text.as_ptr(), text.len());
}

/// # Safety
/// The strings must be valid, NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn studypal_start(
    identifier: *const c_char,
    version: *const c_char,
    callback: Callback,
) {
    let identifier = CStr::from_ptr(identifier).to_string_lossy();
    let version = CStr::from_ptr(version).to_string_lossy();
    let app = AppHandle::new(&identifier, &version, move |m| match m {
        Message::Event(name, data) => {
            send(callback, EVENT, 0, &json!({"event": name, "payload": data}))
        }
        Message::Channel(id, data) => send(callback, CHANNEL, id, data),
        Message::Bytes(id, data) => callback(BYTES, id, data.as_ptr(), data.len()),
    });
    if APP.set((app.clone(), callback)).is_err() {
        return;
    }
    app.manage(conversations::Database::open(app.path().app_data_dir()));
    app.manage(embedding::Downloads::default());
    app.manage(session::Sessions::default());
    app.manage(sensors::enrollment::Recordings::default());
    app.manage(studypal_harness::agent::devlog::DevLog::default());
    app.manage(chat::TextJobs::default());
    app.manage(updates::Updates::default());
    app.manage(updater_config());
    diagnostics::init(&app);
    tauri::async_runtime::spawn(conversations::storage::startup(app.clone()));
    tauri::async_runtime::spawn(async move {
        let _ = embedding::sync(&app, false).await;
    });
}

/// Both apps trust the same key, so its only copy is Tauri's configuration.
fn updater_config() -> tauri_plugin_updater::Config {
    let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let config: tauri_plugin_updater::Config =
        serde_json::from_value(config["plugins"]["updater"].clone()).unwrap();
    #[cfg(debug_assertions)]
    if let Ok(pubkey) = std::env::var("STUDYPAL_UPDATE_PUBLIC_KEY") {
        return tauri_plugin_updater::Config { pubkey };
    }
    config
}

/// Asks for the camera, the microphone and the saved keys, one after another.
/// Windows has no such prompts.
#[no_mangle]
pub extern "C" fn studypal_ask_permissions() {
    #[cfg(target_os = "macos")]
    {
        let _ = native::permission(true, true);
        let _ = native::permission(false, true);
        credentials::preload();
    }
}

/// # Safety
/// Both strings must be valid, NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn studypal_invoke(id: u64, name: *const c_char, args: *const c_char) {
    let Some((app, callback)) = APP.get() else {
        return;
    };
    let name = CStr::from_ptr(name).to_string_lossy().into_owned();
    let args = serde_json::from_slice(CStr::from_ptr(args).to_bytes()).unwrap_or(Value::Null);
    let handler = tauri::generate_handler![
        embedding::prepare_memory_model,
        embedding::memory_model_state,
        conversations::jobs::memory_finish,
        conversations::projects::projects_list,
        conversations::projects::project_create,
        conversations::projects::project_rename,
        conversations::projects::project_archive,
        conversations::projects::conversation_move,
        conversations::files::list_files,
        conversations::files::open_file,
        conversations::files::file_thumbnail,
        conversations::files::delete_file,
        conversations::files::delete_files,
        conversations::files::open_in_system,
        conversations::files::camera_sessions,
        conversations::storage::storage_stats,
        conversations::storage::storage_check,
        conversations::storage::set_storage_limit,
        conversations::storage::storage_plan,
        conversations::storage::storage_clean,
        conversations::memory_stats::memory_stats,
        conversations::memory_stats::memory_points,
        conversations::board::memory_list,
        conversations::board::memory_update,
        conversations::board::memory_pin,
        conversations::board::memory_delete,
        conversations::board::memory_enabled,
        conversations::board::set_memory_enabled,
        conversations::board::memory_clear,
        conversations::board::memory_export,
        conversations::board::memory_save,
        conversations::board::memory_sources,
        conversations::stage_legacy_file,
        conversations::import_legacy_history,
        conversations::list_conversations,
        conversations::read_conversation,
        conversations::save_conversation,
        conversations::rename_conversation,
        conversations::delete_conversation,
        conversations::read_attachment,
        models::chat_models,
        models::opencode_models,
        conversations::stats::conversation_context,
        conversations::stats::conversation_usage,
        conversations::stats::conversation_settings,
        conversations::turn::turn_reasoning,
        conversations::steps::turn_steps,
        conversations::compact::progress::conversation_compactions,
        conversations::turn::mute_thinking_warning,
        conversations::turn::set_conversation_settings,
        session::start_session,
        session::stop_session,
        session::sensor_command,
        session::list_devices,
        session::list_camera_modes,
        sensors::enrollment::validate_wake_words,
        sensors::enrollment::train_wake_word,
        sensors::enrollment::cancel_wake_training,
        chat::ask_text,
        chat::cancel_text,
        chat::preview_voice,
        chat::tutor_profiles,
        chat::preview_instruction,
        chat::project_key,
        credentials::save_service_key,
        conversations::documents::prepare_pdf,
        chat::open_chat_link,
        chat::check_service,
        developer_panel::set_developer_mode,
        developer_panel::developer_turns,
        developer_panel::export_developer_turn,
        #[cfg(debug_assertions)]
        developer_panel::developer_demo,
        diagnostics::diag_log,
        diagnostics::export_diagnostics,
        updates::get_update_settings,
        updates::set_update_settings,
        updates::skip_update_version,
        updates::check_update,
        updates::download_and_install_update,
        updates::install_verified_update,
        updates::cancel_update
    ];
    let Some(task) = handler(&name, Call::new(app.clone(), args)) else {
        return send(
            *callback,
            FAILED,
            id,
            &json!(format!("unknown command {name}")),
        );
    };
    tauri::async_runtime::spawn(async move {
        match task.await {
            Ok(value) => send(*callback, REPLY, id, &value),
            Err(error) => send(*callback, FAILED, id, &error),
        }
    });
}

/// The capture process: the app runs its own executable with `--sensors`.
#[no_mangle]
pub extern "C" fn studypal_sensors() -> i32 {
    match sensors::run() {
        Ok(()) => 0,
        Err(error) => {
            sensors::emit("error", json!({"message": error.to_string()}));
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn studypal_stop() {
    if let Some((app, _)) = APP.get() {
        app.state::<sensors::enrollment::Recordings>().stop();
        tauri::async_runtime::block_on(async {
            app.state::<session::Sessions>().close().await;
            conversations::jobs::shutdown().await;
        });
    }
}
