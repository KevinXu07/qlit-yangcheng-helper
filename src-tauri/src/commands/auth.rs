//! 登录与 session 命令。

use tauri::{AppHandle, State};

use crate::auth::capture::{self, CaptureContext, DEFAULT_TIMEOUT_SECS};
use crate::auth::capture_status as blocked_capture_status;
use crate::campus;
use crate::dto::{
    BlockedFeatureStatus, CampusSnapshot, SessionCheckResult, SessionStatus, StartFillResult,
    TaskKind,
};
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
        super::studio::invalidate_studio(&state).await;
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
pub async fn clear_session(state: State<'_, AppState>) -> AppResult<()> {
    state.auth.clear()?;
    super::studio::invalidate_studio(&state).await;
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
///
/// 示例模式下走与真实模式相同的返回结构（本地示例快照），
/// 总览页无需感知数据来源；真实模式保持原有鉴权链路不变。
#[tauri::command]
pub async fn load_campus_snapshot(state: State<'_, AppState>) -> AppResult<CampusSnapshot> {
    if state.demo.load(std::sync::atomic::Ordering::Relaxed) {
        let snap = crate::studio::service::demo_snapshot();
        return Ok(CampusSnapshot {
            student: snap.student_name,
            term: snap.term_id,
            term_name: snap.term_name,
            categories: snap.categories,
            records: snap.records,
            stats: snap
                .stats
                .into_iter()
                .map(|s| crate::dto::TermStatDto {
                    category: s.category,
                    count: s.count,
                    dates: s.dates,
                })
                .collect(),
        });
    }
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
        super::studio::invalidate_studio(&state).await;
        tracing::info!(target: "auth", "已从旧版 session.txt 导入并校验通过");
    }
    Ok(result)
}

#[tauri::command]
pub fn capture_status(state: State<'_, AppState>) -> BlockedFeatureStatus {
    blocked_capture_status(&state.data_dir)
}

/// 查询自动抓取在当前平台是否可用，不可用时返回 BLOCKED 错误。
#[tauri::command]
pub fn auth_capture_blocked(state: State<'_, AppState>) -> AppResult<BlockedFeatureStatus> {
    let status = blocked_capture_status(&state.data_dir);
    if status.blocked {
        Err(AppError::blocked(&status.feature, status.reason.clone()))
    } else {
        Ok(status)
    }
}

/// 开始自动抓取：安装本地 CA、临时设置系统代理，捕获本人登录凭据后恢复设置。
/// 调用前前端应向用户说明影响并取得确认。本命令只启动后台任务，立即返回 task_id。
#[tauri::command(rename_all = "snake_case")]
pub fn start_capture(
    app: AppHandle,
    state: State<'_, AppState>,
    timeout_secs: Option<u64>,
) -> AppResult<StartFillResult> {
    if !crate::auth::platform_capture::supported() {
        return Err(AppError::blocked(
            "自动抓取",
            "当前平台暂不支持，请使用手动导入",
        ));
    }
    let timeout = timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS).clamp(30, 900);
    let Some((task_id, token)) = state.tasks.try_spawn(TaskKind::Capture, 0) else {
        return Err(AppError::new(
            ErrorCode::TaskRunning,
            "已有抓取任务正在运行，请先停止或等待完成",
        ));
    };
    let ctx = CaptureContext {
        vault: state.vault.clone(),
        auth: state.auth.clone(),
        tasks: state.tasks.clone(),
        data_dir: state.data_dir.clone(),
        studio: state.studio.clone(),
        settings: state.settings_snapshot(),
    };
    let app_handle = app.clone();
    let spawned_id = task_id.clone();
    tauri::async_runtime::spawn(async move {
        capture::run_capture(app_handle, spawned_id, token, timeout, ctx).await;
    });
    tracing::info!(target: "capture", "自动抓取任务已启动：{}（超时 {} 秒）", task_id, timeout);
    Ok(StartFillResult { task_id, total: 0 })
}

/// 清除本地抓取 CA（系统信任库 + 本地文件）。
#[tauri::command]
pub fn remove_capture_ca(state: State<'_, AppState>) -> AppResult<String> {
    capture::remove_capture_ca(&state.data_dir)
}
