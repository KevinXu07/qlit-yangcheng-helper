//! 日志命令。

use tauri::State;

use crate::dto::LogEvent;
use crate::logging::hub;
use crate::state::AppState;

#[tauri::command(rename_all = "snake_case")]
pub fn get_logs(_state: State<'_, AppState>, limit: Option<usize>) -> Vec<LogEvent> {
    let entries = hub().entries();
    match limit {
        Some(limit) if limit > 0 && limit < entries.len() => {
            entries[entries.len() - limit..].to_vec()
        }
        _ => entries,
    }
}

#[tauri::command]
pub fn clear_logs() {
    hub().clear();
}

/// 导出当前内存日志到 `{日志目录}/exports/`，返回文件路径。
#[tauri::command]
pub fn export_logs() -> crate::error::AppResult<String> {
    hub().export()
}
