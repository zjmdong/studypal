#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod chat;
mod cloud;
mod credentials;
mod math_speech;
mod options;
mod session;
use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .manage(session::Sessions::default())
        .manage(chat::TextJobs::default())
        .invoke_handler(tauri::generate_handler![
            session::start_session,
            session::stop_session,
            session::sensor_command,
            session::list_devices,
            chat::ask_text,
            chat::cancel_text,
            chat::preview_voice,
            chat::default_tutor_prompt,
            chat::preview_instruction,
            chat::project_key,
            credentials::save_service_key,
            chat::pdf_pages,
            chat::open_chat_link,
            chat::check_service
        ])
        .build(tauri::generate_context!())
        .expect("StudyPal desktop")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                tauri::async_runtime::block_on(app.state::<session::Sessions>().close());
            }
        });
}
