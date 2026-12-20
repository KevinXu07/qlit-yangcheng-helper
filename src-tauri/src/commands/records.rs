//! 填写任务命令。

use tauri::{AppHandle, State};

use crate::campus;
use crate::campus::client::parse_record_detail;
use crate::dto::{
    CampusRecord, FillRequest, RecordUpdateInput, StartFillResult, TaskEvent, TaskKind,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::records::plan::{estimate_total, validate_options};
use crate::records::service::{run_fill, FillContext};
use crate::state::AppState;
use crate::tasks::PreviewDecision;

#[tauri::command(rename_all = "snake_case")]
pub fn start_fill(
    app: AppHandle,
    state: State<'_, AppState>,
    request: FillRequest,
) -> AppResult<StartFillResult> {
    validate_options(&request.options)?;

    let has_shared_notes = !request.options.notes.trim().is_empty();
    let has_per_date_notes = request
        .options
        .per_date
        .iter()
        .any(|entry| !entry.notes.trim().is_empty());
    if !has_shared_notes && !has_per_date_notes {
        return Err(AppError::validation(
            "notes",
            "请填写你真实经历的活动素材；本应用不会自动编造活动内容",
        ));
    }

    // 有 Key 时同步校验 AI 配置，快速失败（与任务内部校验一致）。
    {
        let key = if request.options.ai_key.trim().is_empty() {
            state.vault.ai_key().unwrap_or_default()
        } else {
            request.options.ai_key.trim().to_string()
        };
        if !key.is_empty() {
            let ai = crate::dto::AiConfig::from_settings(&state.settings_snapshot(), &key);
            ai.validate()?;
        }
    }

    let total = estimate_total(&request.options)?;
    let Some((task_id, token)) = state.tasks.try_spawn(TaskKind::Fill, total) else {
        return Err(AppError::new(
            ErrorCode::TaskRunning,
            "已有填写任务正在运行，请先停止或等待完成",
        ));
    };

    let ctx = FillContext {
        auth: state.auth.clone(),
        vault: state.vault.clone(),
        tasks: state.tasks.clone(),
        gate: state.gate.clone(),
        settings: state.settings_snapshot(),
    };

    let app_handle = app.clone();
    let spawned_id = task_id.clone();
    tauri::async_runtime::spawn(async move {
        run_fill(app_handle, spawned_id, token, request, ctx).await;
    });

    tracing::info!(target: "fill", "填写任务已启动：{}（预计 {} 天）", task_id, total);
    state.tasks.emit(&app, &task_id);
    Ok(StartFillResult { task_id, total })
}

#[tauri::command(rename_all = "snake_case")]
pub fn cancel_task(app: tauri::AppHandle, state: State<'_, AppState>, task_id: String) -> bool {
    let cancelled = state.tasks.cancel(&task_id);
    if cancelled {
        tracing::info!(target: "task", "已请求取消任务 {}", task_id);
        state.tasks.emit(&app, &task_id);
    }
    cancelled
}

#[tauri::command]
pub fn list_tasks(state: State<'_, AppState>) -> Vec<TaskEvent> {
    state.tasks.list()
}

#[tauri::command(rename_all = "snake_case")]
pub fn resolve_fill_preview(
    state: State<'_, AppState>,
    task_id: String,
    seq: u64,
    approved: bool,
    xwjl: Option<String>,
    zjfs: Option<String>,
) -> bool {
    // 只接受仍在运行任务的预览回执，避免已结束任务的残留回执误命中新任务。
    if !state.tasks.is_running(&task_id) {
        return false;
    }
    state.gate.resolve(
        seq,
        PreviewDecision {
            approved,
            xwjl,
            zjfs,
        },
    )
}

/// 编辑并更新一条已存在的记录（用户在记录列表中直接修改）。
#[tauri::command]
pub async fn save_record(state: State<'_, AppState>, input: RecordUpdateInput) -> AppResult<()> {
    if input.record_id.trim().is_empty() {
        return Err(AppError::validation("record_id", "缺少记录 ID"));
    }
    let rq = input.rq.trim();
    chrono::NaiveDate::parse_from_str(rq, "%Y-%m-%d")
        .map_err(|_| AppError::validation("rq", "日期格式应为 YYYY-MM-DD"))?;
    if input.category.trim().is_empty() {
        return Err(AppError::validation("category", "类别不能为空"));
    }
    if input.xwjl.trim().is_empty() || input.zjfs.trim().is_empty() {
        return Err(AppError::validation("xwjl", "行为记录与总结反思都不能为空"));
    }

    let session = state.auth.session()?;
    let client = campus::authenticate(&session).await?;
    let (ok, reason) = client
        .update_record(
            input.record_id.trim(),
            rq,
            input.category.trim(),
            input.xwjl.trim(),
            input.zjfs.trim(),
        )
        .await?;
    if !ok {
        return Err(AppError::campus(format!(
            "更新失败：{}",
            if reason.is_empty() {
                "服务端未返回原因"
            } else {
                &reason
            }
        )));
    }
    tracing::info!(target: "records", "记录 {} 已更新", input.record_id);
    Ok(())
}

/// 历史填写记录详情：列表未带正文时按记录 ID 拉取详情（lk=68991300）。
#[tauri::command(rename_all = "snake_case")]
pub async fn record_detail(
    state: State<'_, AppState>,
    record_id: String,
) -> AppResult<CampusRecord> {
    let id = record_id.trim();
    if id.is_empty()
        || id.chars().count() > 128
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(AppError::validation("record_id", "记录 ID 格式异常"));
    }
    // 示例模式不连接校园平台（前端也会拦，这里兜底，避免用真实会话去请求）。
    if state.demo.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(AppError::new(
            ErrorCode::Blocked,
            "示例模式不连接校园平台，无法加载记录详情",
        ));
    }
    let session = state.auth.session()?;
    let client = match campus::authenticate_basic(&session).await {
        Ok(client) => client,
        Err(err) => return Err(record_auth_error(&state, err)),
    };
    let value = match client.get_record_detail(id).await {
        Ok(value) => value,
        Err(err) => return Err(record_auth_error(&state, err)),
    };
    Ok(parse_record_detail(id, &value))
}

/// 只有真正的 AUTH_EXPIRED 才清会话；不按文案关键词改判（理由同 commands::growth）。
fn record_auth_error(state: &AppState, err: AppError) -> AppError {
    state.auth.clear_if_expired(&err);
    err
}
