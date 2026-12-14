//! 填写编排：鉴权 → 计划 → 生成 → 可选逐条确认 → 提交/更新 → 汇总。
//!
//! 所有网络请求都可被 CancellationToken 中断；提交串行执行以避免触发风控。

use std::time::Duration;

use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

use crate::ai::generate::{generate_draft, DraftInput, DraftLimits};
use crate::auth::service::AuthService;
use crate::campus;
use crate::campus::client::looks_like_duplicate;
use crate::dto::{
    AiConfig, AppSettings, FillDayResult, FillPreviewEvent, FillRequest, FillSummary, TaskState,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::records::plan::build_plan;
use crate::secrets::SecretVault;
use crate::tasks::{interruptible_sleep, PreviewGate, TaskRegistry};

const PREVIEW_TIMEOUT: Duration = Duration::from_secs(900);
const RETRY_DELAY: Duration = Duration::from_secs(1);

pub struct FillContext {
    pub auth: AuthService,
    pub vault: SecretVault,
    pub tasks: TaskRegistry,
    pub gate: PreviewGate,
    pub settings: AppSettings,
}

/// 后台任务入口：负责最终任务状态的落定与事件发送。
pub async fn run_fill(
    app: AppHandle,
    task_id: String,
    token: CancellationToken,
    request: FillRequest,
    ctx: FillContext,
) {
    let result = execute(&app, &task_id, &token, &request, &ctx).await;
    ctx.gate.clear();

    match result {
        Ok(summary) => {
            let _ = app.emit("qlit://fill-result", &summary);
            let state = if summary.cancelled || token.is_cancelled() {
                TaskState::Cancelled
            } else {
                TaskState::Done
            };
            let detail = format!(
                "成功 {}，失败 {}，跳过 {}，共 {}",
                summary.ok, summary.fail, summary.skip, summary.total
            );
            tracing::info!(target: "fill", "填写任务结束：{}", detail);
            ctx.tasks.finish(&task_id, state, &detail);
        }
        Err(err) => {
            tracing::error!(target: "fill", "填写任务失败：{}", err.message);
            let state = if err.code == ErrorCode::Cancelled {
                TaskState::Cancelled
            } else {
                TaskState::Error
            };
            ctx.tasks.finish(&task_id, state, &err.message);
        }
    }
    ctx.tasks.emit(&app, &task_id);
}

fn emit_progress(app: &AppHandle, tasks: &TaskRegistry, task_id: &str, done: u32, total: u32) {
    tasks.progress(task_id, done, total);
    tasks.emit(app, task_id);
}

async fn execute(
    app: &AppHandle,
    task_id: &str,
    token: &CancellationToken,
    request: &FillRequest,
    ctx: &FillContext,
) -> AppResult<FillSummary> {
    let options = &request.options;
    // 参数级校验在命令层已经做过一次；这里再校验以免被内部调用绕过。
    crate::records::plan::validate_options(options)?;

    let session = ctx.auth.session()?;
    let snapshot_future = campus::load_snapshot(&session);
    let (client, snapshot) = tokio::select! {
        _ = token.cancelled() => {
            return Ok(FillSummary { ok: 0, fail: 0, skip: 0, total: 0, cancelled: true, days: vec![] });
        }
        result = snapshot_future => result?,
    };
    tracing::info!(
        target: "fill",
        "鉴权成功：学生 {}，学期 {}，类别 {} 个",
        if snapshot.student.is_empty() { "（未返回姓名）" } else { &snapshot.student },
        snapshot.term,
        snapshot.categories.len()
    );

    let plan = build_plan(options, &snapshot.categories, &snapshot.records)?;
    let total = plan.len() as u32;
    emit_progress(app, &ctx.tasks, task_id, 0, total);

    if plan.is_empty() {
        tracing::info!(target: "fill", "没有需要填写的日期");
        return Ok(FillSummary {
            ok: 0,
            fail: 0,
            skip: 0,
            total: 0,
            cancelled: false,
            days: vec![],
        });
    }
    tracing::info!(target: "fill", "待处理 {} 天", total);

    let key = if options.ai_key.trim().is_empty() {
        ctx.vault.ai_key().unwrap_or_default()
    } else {
        options.ai_key.trim().to_string()
    };
    let ai = AiConfig::from_settings(&ctx.settings, &key);
    let ai_enabled = ai.enabled();
    if !ai_enabled {
        tracing::info!(
            target: "fill",
            "未启用 AI：将直接使用你提供的原始素材（需要同时填写活动素材与反思素材）"
        );
    }
    let limits = if ai_enabled {
        DraftLimits::from(&ai)
    } else {
        DraftLimits {
            xwjl_min: ctx.settings.xwjl_min,
            xwjl_max: ctx.settings.xwjl_max,
            zjfs_min: ctx.settings.zjfs_min,
            zjfs_max: ctx.settings.zjfs_max,
        }
    };

    let mut summary = FillSummary {
        ok: 0,
        fail: 0,
        skip: 0,
        total,
        cancelled: false,
        days: vec![],
    };
    let mut seq: u64 = 0;

    'days: for (index, day) in plan.iter().enumerate() {
        if token.is_cancelled() {
            summary.cancelled = true;
            break;
        }
        tracing::info!(
            target: "fill",
            "[{}/{}] {} 类别={}",
            index + 1,
            total,
            day.rq,
            day.category
        );

        let draft = generate_draft(
            if ai_enabled { Some(&ai) } else { None },
            DraftInput {
                category: &day.category,
                rq: &day.rq,
                material: &day.notes,
                reflection: &day.reflection,
            },
            limits,
            token,
        )
        .await;

        let draft = match draft {
            Ok(draft) => draft,
            Err(err) if err.code == ErrorCode::Cancelled => {
                summary.cancelled = true;
                break 'days;
            }
            Err(err) => {
                tracing::warn!(target: "fill", "{} 未出稿：{}", day.rq, err.message);
                summary.fail += 1;
                summary.days.push(FillDayResult {
                    rq: day.rq.clone(),
                    category: day.category.clone(),
                    status: "fail".into(),
                    action: "none".into(),
                    message: err.message,
                });
                emit_progress(app, &ctx.tasks, task_id, (index + 1) as u32, total);
                continue;
            }
        };
        for note in &draft.warnings {
            tracing::warn!(target: "fill", "{}：{}", day.rq, note);
        }

        // 用户可在确认前编辑文本；编辑结果用于本次提交。
        let mut xwjl = draft.xwjl.clone();
        let mut zjfs = draft.zjfs.clone();

        if options.confirm_each {
            seq += 1;
            let rx = ctx.gate.register(seq);
            let _ = app.emit(
                "qlit://fill-preview",
                FillPreviewEvent {
                    task_id: task_id.to_string(),
                    seq,
                    rq: day.rq.clone(),
                    category: day.category.clone(),
                    xwjl: xwjl.clone(),
                    zjfs: zjfs.clone(),
                    source: draft.source.clone(),
                },
            );
            let decision = tokio::select! {
                _ = token.cancelled() => None,
                result = tokio::time::timeout(PREVIEW_TIMEOUT, rx) => match result {
                    Ok(Ok(value)) => Some(value),
                    Ok(Err(_)) => None,
                    Err(_) => {
                        tracing::warn!(target: "fill", "{} 预览确认超时，已跳过", day.rq);
                        Some(crate::tasks::PreviewDecision { approved: false, xwjl: None, zjfs: None })
                    }
                },
            };
            match decision {
                None => {
                    summary.cancelled = true;
                    break 'days;
                }
                Some(decision) if !decision.approved => {
                    tracing::info!(target: "fill", "{} 已跳过（用户未确认）", day.rq);
                    summary.skip += 1;
                    summary.days.push(FillDayResult {
                        rq: day.rq.clone(),
                        category: day.category.clone(),
                        status: "skip".into(),
                        action: "none".into(),
                        message: "未确认预览，已跳过".into(),
                    });
                    emit_progress(app, &ctx.tasks, task_id, (index + 1) as u32, total);
                    continue;
                }
                Some(decision) => {
                    if let Some(edited) = decision.xwjl {
                        if !edited.trim().is_empty() {
                            xwjl = edited.trim().to_string();
                        }
                    }
                    if let Some(edited) = decision.zjfs {
                        if !edited.trim().is_empty() {
                            zjfs = edited.trim().to_string();
                        }
                    }
                }
            }
        }

        let action = if day.existing_id.is_some() {
            "update"
        } else {
            "submit"
        };
        let mut attempt: u32 = 0;
        let mut cancelled = false;
        let mut outcome: Option<Result<(bool, String), AppError>> = None;

        loop {
            if token.is_cancelled() {
                cancelled = true;
                break;
            }
            let request = async {
                match &day.existing_id {
                    Some(id) => {
                        client
                            .update_record(id, &day.rq, &day.category, &xwjl, &zjfs)
                            .await
                    }
                    None => client.submit(&day.rq, &day.category, &xwjl, &zjfs).await,
                }
            };
            let result = tokio::select! {
                _ = token.cancelled() => {
                    cancelled = true;
                    break;
                }
                result = request => result,
            };

            match result {
                Ok((true, _)) => {
                    outcome = Some(Ok((true, String::new())));
                    break;
                }
                Ok((false, reason)) => {
                    // 业务拒绝通常是确定性的（参数/权限/重复），重试无意义。
                    outcome = Some(Ok((false, reason)));
                    break;
                }
                Err(err) => {
                    if err.code == ErrorCode::Cancelled {
                        cancelled = true;
                        break;
                    }
                    if !err.is_retryable() || !attempt_allowed(attempt, options.retry) {
                        outcome = Some(Err(err));
                        break;
                    }
                    attempt += 1;
                    tracing::warn!(
                        target: "fill",
                        "{} 提交异常（{}），第 {}/{} 次重试",
                        day.rq,
                        err.message,
                        attempt,
                        options.retry
                    );
                    if !interruptible_sleep(token, RETRY_DELAY).await {
                        cancelled = true;
                        break;
                    }
                }
            }
        }

        if cancelled {
            summary.cancelled = true;
            break 'days;
        }

        match outcome {
            Some(Ok((true, _))) => {
                tracing::info!(
                    target: "fill",
                    "{} ✓ {}成功",
                    day.rq,
                    if action == "update" { "覆盖" } else { "提交" }
                );
                summary.ok += 1;
                summary.days.push(FillDayResult {
                    rq: day.rq.clone(),
                    category: day.category.clone(),
                    status: "ok".into(),
                    action: action.into(),
                    message: String::new(),
                });
            }
            Some(Ok((false, reason))) if looks_like_duplicate(&reason) => {
                tracing::info!(target: "fill", "{} 已存在，跳过：{}", day.rq, reason);
                summary.skip += 1;
                summary.days.push(FillDayResult {
                    rq: day.rq.clone(),
                    category: day.category.clone(),
                    status: "skip".into(),
                    action: action.into(),
                    message: reason,
                });
            }
            Some(Ok((false, reason))) => {
                tracing::warn!(target: "fill", "{} ✗ 提交失败：{}", day.rq, reason);
                summary.fail += 1;
                summary.days.push(FillDayResult {
                    rq: day.rq.clone(),
                    category: day.category.clone(),
                    status: "fail".into(),
                    action: action.into(),
                    message: reason,
                });
            }
            Some(Err(err)) => {
                tracing::warn!(target: "fill", "{} ✗ 提交异常：{}", day.rq, err.message);
                summary.fail += 1;
                summary.days.push(FillDayResult {
                    rq: day.rq.clone(),
                    category: day.category.clone(),
                    status: "fail".into(),
                    action: action.into(),
                    message: err.message,
                });
            }
            None => {
                summary.fail += 1;
                summary.days.push(FillDayResult {
                    rq: day.rq.clone(),
                    category: day.category.clone(),
                    status: "fail".into(),
                    action: action.into(),
                    message: "未产生提交结果".into(),
                });
            }
        }

        emit_progress(app, &ctx.tasks, task_id, (index + 1) as u32, total);

        if options.submit_interval > 0.0 && index + 1 < plan.len() {
            let jitter = 0.8 + rand::random::<f64>() * 0.4;
            let wait = options.submit_interval * jitter;
            if !interruptible_sleep(token, Duration::from_secs_f64(wait)).await {
                summary.cancelled = true;
                break 'days;
            }
        }
    }

    tracing::info!(
        target: "fill",
        "完成：成功 {}，失败 {}，跳过 {}{}",
        summary.ok,
        summary.fail,
        summary.skip,
        if summary.cancelled { "（已取消）" } else { "" }
    );
    Ok(summary)
}

fn attempt_allowed(attempt: u32, retry: u32) -> bool {
    attempt < retry
}
