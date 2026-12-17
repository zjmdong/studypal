#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod chat;
mod cloud;
mod conversations;
#[cfg_attr(target_os = "macos", path = "macos/credentials.rs")]
mod credentials;
mod developer_panel;
mod diagnostics;
mod embedding;
mod options;
#[cfg_attr(target_os = "macos", path = "macos/pdf.rs")]
mod pdf;
// The harness reads scenes through it once the turn flow moves there (H-14).
mod live_turn;
mod models;
#[cfg_attr(not(test), allow(dead_code))]
mod scene_source;
mod sensors;
mod session;
mod test_mode;
#[cfg(test)]
mod test_server;
mod tutor_turn;
mod updates;
use tauri::Manager;

#[cfg(target_os = "macos")]
#[path = "macos/native.rs"]
mod native;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--list-devices") {
        match sensors::devices() {
            Ok(list) => println!("{list}"),
            Err(e) => {
                eprintln!("{e:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--sensors") {
        if let Err(error) = sensors::run() {
            sensors::emit("error", serde_json::json!({"message": error.to_string()}));
            std::process::exit(1);
        }
        return;
    }
    let mut context = tauri::generate_context!();
    #[cfg(target_os = "macos")]
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("StudyPal {}", context.package_info().version);
        return;
    }
    if sensors::lab::enabled() {
        #[cfg(windows)]
        std::env::set_var("OPENCV_VIDEOIO_MSMF_ENABLE_HW_TRANSFORMS", "0");
        context.config_mut().app.windows[0].url = tauri::WebviewUrl::App("cv-lab.html".into());
        context.config_mut().app.windows[0].title = "StudyPal · 桌面视觉实验台".into();
    }
    let builder = tauri::Builder::default();
    let init_store = |app: &mut tauri::App| {
        app.manage(conversations::Database::open(app.path().app_data_dir()));
        app.manage(embedding::Downloads::default());
        tauri::async_runtime::spawn(conversations::storage::startup(app.handle().clone()));
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
            let _ = embedding::sync(&handle, false).await;
        });
        Ok(())
    };
    let builder = builder.setup(init_store);
    #[cfg(all(debug_assertions, target_os = "macos"))]
    let builder = if std::env::args().nth(1).as_deref() == Some("--test-bundle-update") {
        // No real WebView needed; keep the main runloop for the platform updater.
        context.config_mut().app.windows.clear();
        builder.setup(|app| {
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match updates::exercise_bundle_update(&handle).await {
                    Ok(()) => handle.exit(0),
                    Err(e) => {
                        eprintln!("{e}");
                        handle.exit(1);
                    }
                }
            });
            Ok(())
        })
    } else {
        builder
    };
    builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .manage(sensors::lab::Lab::default())
        .manage(session::Sessions::default())
        .manage(sensors::enrollment::Recordings::default())
        .manage(studypal_harness::agent::devlog::DevLog::default())
        .manage(chat::TextJobs::default())
        .on_page_load(|view, load| {
            if view.label() == "main"
                && matches!(load.event(), tauri::webview::PageLoadEvent::Started)
            {
                view.state::<sensors::enrollment::Recordings>().stop();
            }
        })
        .invoke_handler(tauri::generate_handler![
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
            updates::get_update_settings,
            updates::set_update_settings,
            updates::skip_update_version,
            updates::check_update,
            updates::download_and_install_update,
            updates::install_verified_update,
            updates::cancel_update,
            session::start_session,
            session::stop_session,
            session::sensor_command,
            session::list_devices,
            session::list_camera_modes,
            sensors::enrollment::validate_wake_words,
            sensors::enrollment::train_wake_word,
            sensors::enrollment::cancel_wake_training,
            sensors::lab::lab_start,
            sensors::lab::lab_view,
            sensors::lab::lab_folder,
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
            diagnostics::export_diagnostics
        ])
        .build(context)
        .expect("StudyPal desktop")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Ready) {
                diagnostics::init(app);
            }
            #[cfg(target_os = "macos")]
            if matches!(event, tauri::RunEvent::Ready)
                && std::env::args().nth(1).as_deref() != Some("--test-bundle-update")
            {
                // Ask for everything StudyPal needs while it opens, one prompt after
                // another, so nothing pops up later in the middle of a question.
                // Camera and microphone first, then the keychain.
                std::thread::spawn(|| {
                    let _ = native::permission(true, true);
                    let _ = native::permission(false, true);
                    credentials::preload();
                });
            }
            if matches!(event, tauri::RunEvent::Exit) {
                diag!("app", "quit");
                app.state::<sensors::enrollment::Recordings>().stop();
                tauri::async_runtime::block_on(async {
                    app.state::<session::Sessions>().close().await;
                    conversations::jobs::shutdown().await;
                });
            }
        });
}
