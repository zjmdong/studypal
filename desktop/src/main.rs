#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod cloud;
mod math_speech;
mod session;
use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .manage(session::Sessions::default())
        .invoke_handler(tauri::generate_handler![
            session::start_session,
            session::stop_session,
            session::sensor_command
        ])
        .build(tauri::generate_context!())
        .expect("StudyPal desktop")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                tauri::async_runtime::block_on(app.state::<session::Sessions>().close());
            }
        });
}
