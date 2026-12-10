use std::sync::Arc;
use studypal_harness::agent::devlog::{DevLog, Recorder, TurnRecord};
use tauri::{AppHandle, Emitter, Manager, State};

#[tauri::command]
pub fn set_developer_mode(log: State<'_, DevLog>, enabled: bool) -> bool {
    log.set_enabled(enabled);
    cfg!(debug_assertions)
}

#[tauri::command]
pub fn developer_turns(log: State<'_, DevLog>) -> Vec<TurnRecord> {
    log.records()
}

/// H-14 can attach this sink to the real turn bus and wrap the selected provider.
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub fn recorder(app: &AppHandle, keys: &[&str]) -> Option<Arc<Recorder>> {
    let recorder = app.state::<DevLog>().recorder(keys)?;
    let app = app.clone();
    Some(Arc::new(recorder.on_finished(move || {
        let _ = app.emit("developer-turn", ());
    })))
}

#[cfg(debug_assertions)]
#[tauri::command]
pub async fn developer_demo(app: AppHandle) -> Result<(), String> {
    let recorder = recorder(&app, &[]).ok_or("开发者模式已关闭")?;
    studypal_harness::agent::devlog::demo::run(recorder)
        .await
        .map_err(|_| "演示回合失败".to_owned())
}

#[tauri::command]
pub async fn export_developer_turn(app: AppHandle, turn_id: String) -> Result<String, String> {
    let record = app
        .state::<DevLog>()
        .record(&turn_id)
        .ok_or("找不到该回合")?;
    let folder = app.path().download_dir().map_err(|_| "找不到下载目录")?;
    #[cfg(debug_assertions)]
    let folder = std::env::var_os("STUDYPAL_TEST_DATA_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or(folder);
    tauri::async_runtime::spawn_blocking(move || {
        use std::io::Write;
        let bytes = serde_json::to_vec_pretty(&record).map_err(|_| "导出失败")?;
        let mut file = tempfile::Builder::new()
            .prefix("StudyPal-turn-")
            .suffix(".json")
            .tempfile_in(folder)
            .map_err(|_| "导出失败")?;
        file.write_all(&bytes).map_err(|_| "导出失败")?;
        let (_, path) = file.keep().map_err(|_| "导出失败")?;
        Ok(path.display().to_string())
    })
    .await
    .map_err(|_| "导出失败")?
}
