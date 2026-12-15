//! 工作台命令：状态查询、输入设置、生成/重生成/编辑/提交与演示模式开关。

use std::collections::HashSet;
use std::sync::atomic::Ordering;

use chrono::NaiveDate;
use tauri::{AppHandle, State};

use crate::dto::{
    StudioEntryDto, StudioEvent, StudioInputsDto, StudioPlanDto, StudioSummaryDto, StudioView,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;
use crate::studio::service::{
    emit_studio, is_auth_error, run_generate, run_regenerate, run_submit, Stage, StudioState,
    SvcCtx,
};

/// 凭据变更（导入/清除/抓取成功）后使工作台快照失效，避免串用上一账号数据。
/// 先取消进行中的生成/提交，否则旧任务会继续往旧账号提交。
pub async fn invalidate_studio(state: &AppState) {
    let mut guard = state.studio.lock().await;
    guard.cancel_all();
    *guard = StudioState::new(&state.settings_snapshot());
}

fn build_ctx(state: &AppState) -> SvcCtx {
    SvcCtx {
        auth: state.auth.clone(),
        vault: state.vault.clone(),
        settings: state.settings_snapshot(),
        demo: state.demo.load(Ordering::Relaxed),
        state: state.studio.clone(),
    }
}

fn parse_date(value: &str) -> AppResult<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").map_err(|_| {
        AppError::validation("date", format!("日期格式应为 YYYY-MM-DD，收到：{}", value))
    })
}

async fn ensure_snapshot(state: &AppState) -> AppResult<()> {
    let needs = {
        let guard = state.studio.lock().await;
        guard.snapshot.is_none()
    };
    if !needs {
        return Ok(());
    }
    let ctx = build_ctx(state);
    match crate::studio::service::load_internal_snapshot(&ctx).await {
        Ok(snap) => {
            let mut guard = state.studio.lock().await;
            // 另一路可能已填充，快照只在仍为空时写入。
            if guard.snapshot.is_none() {
                guard.snapshot = Some(snap);
                guard.snapshot_error = String::new();
                // 非 Config 阶段（提交后快照被清、再次进入时）只存快照不重建计划：
                // 重建会换掉 plan 的日期/顺序，而 entries 还是旧计划的下标内容，界面随即错位。
                if guard.stage == Stage::Config {
                    guard.build_plan();
                }
            }
            Ok(())
        }
        Err(err) => {
            let mut guard = state.studio.lock().await;
            guard.snapshot_error = crate::studio::service::sanitize_error(&err.message);
            Err(err)
        }
    }
}

async fn current_view(state: &AppState) -> StudioView {
    let guard = state.studio.lock().await;
    build_view(&guard, state)
}

fn build_view(guard: &StudioState, state: &AppState) -> StudioView {
    let filled = guard.filled_map();
    let settings = state.settings_snapshot();
    let plan: Vec<StudioPlanDto> = guard
        .plan
        .iter()
        .map(|item| StudioPlanDto {
            date: item.date.clone(),
            category: item.category.clone(),
            weekday: item.weekday.clone(),
            manual_category: item.manual_category,
            overwrite: guard.inputs.override_existing && filled.contains_key(&item.date),
        })
        .collect();
    let entries: Vec<StudioEntryDto> = guard
        .plan
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let entry = guard.entries.get(i);
            StudioEntryDto {
                index: i,
                date: item.date.clone(),
                category: item.category.clone(),
                xwjl: entry.map(|e| e.xwjl.clone()).unwrap_or_default(),
                zjfs: entry.map(|e| e.zjfs.clone()).unwrap_or_default(),
                source: entry.map(|e| e.source.clone()).unwrap_or_default(),
                similarity: entry.map(|e| e.similarity).unwrap_or(0.0),
                notes: entry.map(|e| e.notes.clone()).unwrap_or_default(),
                skip: entry.map(|e| e.skip).unwrap_or(false),
                edited: guard.edited.get(i).copied().unwrap_or(false),
                status: guard.submit_status.get(i).cloned().unwrap_or_default(),
                error: guard.submit_errors.get(i).cloned().unwrap_or_default(),
            }
        })
        .collect();
    let threshold = settings.sim_threshold;
    StudioView {
        stage: guard.stage.key().to_string(),
        demo: state.demo.load(Ordering::Relaxed),
        inputs: StudioInputsDto {
            start: guard.inputs.start.format("%Y-%m-%d").to_string(),
            end: guard.inputs.end.format("%Y-%m-%d").to_string(),
            skip_weekend: guard.inputs.skip_weekend,
            override_existing: guard.inputs.override_existing,
            strategy: guard.inputs.strategy.key().to_string(),
            chosen: guard.inputs.chosen.clone(),
            manual_overrides: guard.inputs.manual_overrides.clone(),
            excluded: guard.inputs.excluded.iter().cloned().collect(),
            reseed: guard.inputs.reseed,
        },
        validation_error: guard.validation_error(),
        plan,
        entries,
        summary: guard.summary.as_ref().map(|s| StudioSummaryDto {
            ok: s.ok,
            fail: s.fail,
            skip: s.skip,
        }),
        attention: guard.attention_indices(threshold),
        has_api_key: {
            let key = state.vault.ai_key().unwrap_or_default();
            !state.demo.load(Ordering::Relaxed) && !key.trim().is_empty()
        },
        rewriting: guard.rewriting.iter().copied().collect(),
    }
}

#[tauri::command]
pub async fn studio_get(state: State<'_, AppState>) -> AppResult<StudioView> {
    ensure_snapshot(&state).await?;
    Ok(current_view(&state).await)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn studio_set_inputs(
    app: AppHandle,
    state: State<'_, AppState>,
    inputs: StudioInputsDto,
) -> AppResult<StudioView> {
    ensure_snapshot(&state).await?;
    let start = parse_date(&inputs.start)?;
    let end = parse_date(&inputs.end)?;
    {
        let mut guard = state.studio.lock().await;
        if guard.stage != Stage::Config {
            return Err(AppError::new(
                ErrorCode::TaskRunning,
                "当前不在计划阶段，修改输入请先返回修改计划",
            ));
        }
        guard.inputs.start = start;
        guard.inputs.end = end;
        guard.inputs.skip_weekend = inputs.skip_weekend;
        guard.inputs.override_existing = inputs.override_existing;
        guard.inputs.strategy = crate::studio::engine::PlanStrategy::from_key(&inputs.strategy);
        guard.inputs.chosen = inputs.chosen.clone();
        guard.inputs.manual_overrides = inputs.manual_overrides.clone();
        guard.inputs.excluded = inputs.excluded.iter().cloned().collect();
        guard.inputs.reseed = inputs.reseed;
        guard.build_plan();
    }
    emit_studio(
        &app,
        &StudioEvent {
            event_type: "plan".into(),
            stage: None,
            index: None,
            done: None,
            total: None,
            text: None,
            error: None,
            summary: None,
        },
    );
    Ok(current_view(&state).await)
}

#[tauri::command]
pub async fn studio_reseed(app: AppHandle, state: State<'_, AppState>) -> AppResult<StudioView> {
    ensure_snapshot(&state).await?;
    {
        let mut guard = state.studio.lock().await;
        if guard.stage != Stage::Config {
            return Err(AppError::new(
                ErrorCode::TaskRunning,
                "当前不在计划阶段，换一批排期请先返回修改计划",
            ));
        }
        guard.inputs.reseed += 1;
        guard.build_plan();
    }
    emit_studio(
        &app,
        &StudioEvent {
            event_type: "plan".into(),
            stage: None,
            index: None,
            done: None,
            total: None,
            text: None,
            error: None,
            summary: None,
        },
    );
    Ok(current_view(&state).await)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn studio_generate(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    ensure_snapshot(&state).await?;
    {
        let guard = state.studio.lock().await;
        if guard.stage != Stage::Config {
            return Err(AppError::new(ErrorCode::TaskRunning, "当前不在计划阶段"));
        }
        if let Some(err) = guard.validation_error() {
            return Err(AppError::validation("studio", err));
        }
        if guard.plan.is_empty() {
            return Err(AppError::validation("studio", "暂无可用主题"));
        }
    }
    let ctx = build_ctx(&state);
    tauri::async_runtime::spawn(async move {
        run_generate(app, ctx).await;
    });
    Ok(())
}

#[tauri::command]
pub async fn studio_cancel_generate(state: State<'_, AppState>) -> AppResult<bool> {
    let token = {
        let guard = state.studio.lock().await;
        guard.gen_token.clone()
    };
    match token {
        Some(token) => {
            token.cancel();
            Ok(true)
        }
        None => Ok(false),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn studio_regenerate(
    app: AppHandle,
    state: State<'_, AppState>,
    index: usize,
    hint: String,
) -> AppResult<()> {
    ensure_snapshot(&state).await?;
    let ctx = build_ctx(&state);
    tauri::async_runtime::spawn(async move {
        run_regenerate(app, ctx, index, hint).await;
    });
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn studio_regenerate_attention(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    ensure_snapshot(&state).await?;
    let attention = {
        let guard = state.studio.lock().await;
        guard.attention_indices(state.settings_snapshot().sim_threshold)
    };
    let ctx = build_ctx(&state);
    // 并发上限服从设置（workers），避免需留意项多时瞬间打出大量请求触发限流。
    let workers = state.settings_snapshot().workers.max(1) as usize;
    let semaphore = std::sync::Arc::new(tokio::sync::Semaphore::new(workers));
    for index in attention {
        let should = {
            let guard = state.studio.lock().await;
            !guard.edited.get(index).copied().unwrap_or(false)
        };
        if should {
            let ctx_clone = ctx.clone();
            let app_clone = app.clone();
            let semaphore = semaphore.clone();
            tauri::async_runtime::spawn(async move {
                let Ok(_permit) = semaphore.acquire_owned().await else {
                    return;
                };
                run_regenerate(app_clone, ctx_clone, index, String::new()).await;
            });
        }
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn studio_edit(
    state: State<'_, AppState>,
    index: usize,
    xwjl: String,
    zjfs: String,
) -> AppResult<StudioView> {
    let mut guard = state.studio.lock().await;
    if index < guard.entries.len() {
        guard.entries[index].xwjl = xwjl;
        guard.entries[index].zjfs = zjfs;
        if index < guard.edited.len() {
            guard.edited[index] = true;
        }
    }
    Ok(build_view(&guard, &state))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn studio_toggle_skip(
    state: State<'_, AppState>,
    index: usize,
    skip: bool,
) -> AppResult<StudioView> {
    let mut guard = state.studio.lock().await;
    if index < guard.entries.len() {
        guard.entries[index].skip = skip;
    }
    Ok(build_view(&guard, &state))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn studio_submit_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    interval: Option<f64>,
    retry: Option<u32>,
    indices: Option<Vec<usize>>,
) -> AppResult<()> {
    ensure_snapshot(&state).await?;
    let settings = state.settings_snapshot();
    let interval = interval.unwrap_or(settings.interval);
    let retry = retry.unwrap_or(settings.retry);
    let ctx = build_ctx(&state);
    tauri::async_runtime::spawn(async move {
        run_submit(app, ctx, indices, interval, retry).await;
    });
    Ok(())
}

#[tauri::command]
pub async fn studio_cancel_submit(state: State<'_, AppState>) -> AppResult<bool> {
    let token = {
        let guard = state.studio.lock().await;
        guard.sub_token.clone()
    };
    match token {
        Some(token) => {
            token.cancel();
            Ok(true)
        }
        None => Ok(false),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn studio_retry_failed(
    app: AppHandle,
    state: State<'_, AppState>,
    interval: Option<f64>,
    retry: Option<u32>,
) -> AppResult<()> {
    ensure_snapshot(&state).await?;
    let settings = state.settings_snapshot();
    let failed: Vec<usize> = {
        let mut guard = state.studio.lock().await;
        // 防双提交：提交中/生成中拒绝；且仅 Done 时切回 Review（Review 保持）。
        if matches!(guard.stage, Stage::Submitting | Stage::Generating) || guard.sub_token.is_some()
        {
            return Err(AppError::new(
                ErrorCode::TaskRunning,
                "正在提交中，请等待完成或先取消",
            ));
        }
        if !matches!(guard.stage, Stage::Done | Stage::Review) {
            return Err(AppError::new(ErrorCode::TaskRunning, "当前不在结果阶段"));
        }
        let failed: Vec<usize> = guard
            .submit_status
            .iter()
            .enumerate()
            .filter(|(_, s)| *s == "fail")
            .map(|(i, _)| i)
            .collect();
        // 没有失败项时不切阶段（避免 Done 被无意义地切回 Review）。
        if !failed.is_empty() && guard.stage == Stage::Done {
            guard.stage = Stage::Review;
        }
        failed
    };
    if failed.is_empty() {
        return Ok(());
    }
    let ctx = build_ctx(&state);
    tauri::async_runtime::spawn(async move {
        run_submit(
            app,
            ctx,
            Some(failed),
            interval.unwrap_or(settings.interval),
            retry.unwrap_or(settings.retry),
        )
        .await;
    });
    Ok(())
}

#[tauri::command]
pub async fn studio_new_round(app: AppHandle, state: State<'_, AppState>) -> AppResult<StudioView> {
    ensure_snapshot(&state).await?;
    {
        let mut guard = state.studio.lock().await;
        guard.plan = Vec::new();
        guard.entries = Vec::new();
        guard.edited = Vec::new();
        guard.submit_status = Vec::new();
        guard.submit_errors = Vec::new();
        guard.summary = None;
        guard.rewriting.clear();
        guard.stage = Stage::Config;
        guard.build_plan();
    }
    emit_studio(
        &app,
        &StudioEvent {
            event_type: "stage".into(),
            stage: Some("config".into()),
            index: None,
            done: None,
            total: None,
            text: None,
            error: None,
            summary: None,
        },
    );
    Ok(current_view(&state).await)
}

#[tauri::command]
pub async fn studio_back_to_config(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<StudioView> {
    {
        let mut guard = state.studio.lock().await;
        if matches!(guard.stage, Stage::Review | Stage::Done) {
            guard.stage = Stage::Config;
        }
    }
    emit_studio(
        &app,
        &StudioEvent {
            event_type: "stage".into(),
            stage: Some("config".into()),
            index: None,
            done: None,
            total: None,
            text: None,
            error: None,
            summary: None,
        },
    );
    Ok(current_view(&state).await)
}

/// 切换演示模式；忙碌时拒绝（对齐原版 set_demo）。
#[tauri::command(rename_all = "snake_case")]
pub async fn set_demo(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> AppResult<bool> {
    {
        let guard = state.studio.lock().await;
        let busy = matches!(guard.stage, Stage::Generating | Stage::Submitting)
            || guard.sub_token.is_some()
            || guard.gen_token.is_some();
        if busy {
            return Err(AppError::new(ErrorCode::TaskRunning, "请等待当前任务结束"));
        }
        let excluded: HashSet<String> = HashSet::new();
        let _ = excluded;
    }
    state.demo.store(enabled, Ordering::Relaxed);
    {
        let mut guard = state.studio.lock().await;
        *guard = StudioState::new(&state.settings_snapshot());
    }
    emit_studio(
        &app,
        &StudioEvent {
            event_type: "demo_changed".into(),
            stage: None,
            index: None,
            done: None,
            total: None,
            text: Some(if enabled { "on" } else { "off" }.into()),
            error: None,
            summary: None,
        },
    );
    tracing::info!(target: "studio", "演示模式{}", if enabled { "已开启" } else { "已关闭" });
    Ok(enabled)
}

#[tauri::command]
pub fn demo_mode(state: State<'_, AppState>) -> bool {
    state.demo.load(Ordering::Relaxed)
}

/// 供服务层判断鉴权错误（与原版 service.is_auth_error 对齐）。
pub fn auth_error_of(message: &str) -> bool {
    is_auth_error(message)
}
