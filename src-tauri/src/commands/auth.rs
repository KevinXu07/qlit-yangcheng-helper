//! 登录与 session 命令。

use tauri::State;

use crate::auth::capture_status as blocked_capture_status;
use crate::campus;
use crate::dto::{BlockedFeatureStatus, CampusSnapshot, SessionCheckResult, SessionStatus};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;
use crate::storage;

#[tauri::command(rename_all = "snake_case")]
pub async fn import_session(
    state: State<'_, AppState>,
    raw: String,
) -> AppResult<SessionCheckResult> {
    let result = state.auth.import_session(&raw).await?;
    if result.valid {
        tracing::info!(target: "auth", "session 导入成功（已持久化：{}）", result.persisted);
    } else {
        tracing::warn!(target: "auth", "session 校验未通过：{}", result.detail);
    }
    Ok(result)
}

#[tauri::command]
pub fn session_status(state: State<'_, AppState>) -> SessionStatus {
    state.auth.status()
}

#[tauri::command]
pub fn clear_session(state: State<'_, AppState>) -> AppResult<()> {
    state.auth.clear()?;
    tracing::info!(target: "auth", "session 已清除");
    Ok(())
}

#[tauri::command]
pub async fn check_session(state: State<'_, AppState>) -> AppResult<SessionCheckResult> {
    let persisted = state.auth.status().persisted;
    let (valid, detail) = state.auth.check().await?;
    Ok(SessionCheckResult {
        valid,
        detail,
        persisted,
    })
}

/// 鉴权并加载学生/学期/类别/已填记录。
#[tauri::command]
pub async fn load_campus_snapshot(state: State<'_, AppState>) -> AppResult<CampusSnapshot> {
    let session = state.auth.session()?;
    let (_client, snapshot) = match campus::load_snapshot(&session).await {
        Ok(pair) => pair,
        Err(err) => {
            state.auth.clear_if_expired(&err);
            return Err(err);
        }
    };
    tracing::info!(
        target: "campus",
        "已加载校园数据：学生 {}，学期 {}，记录 {} 条",
        if snapshot.student.is_empty() { "（未返回姓名）" } else { &snapshot.student },
        snapshot.term,
        snapshot.records.len()
    );
    Ok(snapshot)
}

/// 显式导入旧版明文 session。仅在用户点击后执行，且校验通过才写入安全存储。
/// 不删除旧文件（由用户自行处理）。
#[tauri::command]
pub async fn import_legacy_session(state: State<'_, AppState>) -> AppResult<SessionCheckResult> {
    let Some(session) = storage::read_legacy_session()? else {
        return Err(AppError::new(
            ErrorCode::AuthInvalid,
            "未找到旧版 session.txt，或文件内容为空",
        ));
    };
    let result = state.auth.import_session(&session).await?;
    if result.valid {
        tracing::info!(target: "auth", "已从旧版 session.txt 导入并校验通过");
    }
    Ok(result)
}

#[tauri::command]
pub fn capture_status() -> BlockedFeatureStatus {
    blocked_capture_status()
}

/// 让前端可以显式查询“为什么不能自动抓取”。
#[tauri::command]
pub fn auth_capture_blocked() -> AppResult<BlockedFeatureStatus> {
    let status = blocked_capture_status();
    if status.blocked {
        Err(AppError::blocked(&status.feature, status.reason.clone()))
    } else {
        Ok(status)
    }
}
