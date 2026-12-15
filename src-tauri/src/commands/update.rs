//! OTA 更新命令（Tauri Updater，签名验证由插件完成）。

use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::UpdaterExt;

use crate::dto::{TaskKind, UpdateCheckResult, UpdateProgressEvent};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;

/// 更新公钥占位符。发布前必须替换为维护者的 minisign 公钥，
/// 并同时修改 `tauri.conf.json` 的 `plugins.updater.pubkey`。
/// 未替换时 `update_check` 返回 not_configured，不伪装成功。
pub const UPDATER_PUBKEY: &str = "REPLACE_WITH_MINISIGN_PUBLIC_KEY";

fn updater_configured() -> bool {
    !UPDATER_PUBKEY.starts_with("REPLACE_")
}

fn build_builder(
    app: &AppHandle,
    endpoint: &str,
) -> AppResult<tauri_plugin_updater::UpdaterBuilder> {
    let mut builder = app.updater_builder().pubkey(UPDATER_PUBKEY.to_string());
    if !endpoint.trim().is_empty() {
        let parsed = url::Url::parse(endpoint.trim())
            .map_err(|_| AppError::validation("update_endpoint", "更新地址不是合法 URL"))?;
        builder = builder
            .endpoints(vec![parsed])
            .map_err(|e| AppError::new(ErrorCode::UpdateError, format!("更新地址无效：{}", e)))?;
    }
    Ok(builder)
}

#[tauri::command]
pub fn updater_ready() -> bool {
    updater_configured()
}

/// 手动检查更新。
#[tauri::command]
pub async fn update_check(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<UpdateCheckResult> {
    let current = app.package_info().version.to_string();
    if !updater_configured() {
        return Ok(UpdateCheckResult {
            status: "not_configured".into(),
            current_version: current,
            version: None,
            notes: None,
            date: None,
            message: "未配置更新签名公钥，自动更新已禁用。请查看 docs/OTA_UPDATES.md。".into(),
        });
    }

    let settings = state.settings_snapshot();
    let updater = build_builder(&app, &settings.update_endpoint)?
        .build()
        .map_err(|e| AppError::new(ErrorCode::UpdateError, format!("更新器初始化失败：{}", e)))?;
    let update = updater
        .check()
        .await
        .map_err(|e| AppError::new(ErrorCode::UpdateError, format!("检查更新失败：{}", e)))?;

    match update {
        None => Ok(UpdateCheckResult {
            status: "up_to_date".into(),
            current_version: current,
            version: None,
            notes: None,
            date: None,
            message: "当前已是最新版本".into(),
        }),
        Some(update) => {
            tracing::info!(target: "update", "发现新版本 {}", update.version);
            Ok(UpdateCheckResult {
                status: "available".into(),
                current_version: update.current_version.clone(),
                version: Some(update.version.clone()),
                notes: update.body.clone(),
                date: update.date.map(|d| d.to_string()),
                message: format!("发现新版本 {}", update.version),
            })
        }
    }
}

/// 下载并安装更新。进度通过 `qlit://update-progress` 事件推送。
#[tauri::command]
pub async fn update_install(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<UpdateCheckResult> {
    if !updater_configured() {
        return Err(AppError::new(
            ErrorCode::UpdateNotConfigured,
            "未配置更新签名公钥，无法安装更新",
        ));
    }
    let _guard = state
        .update_lock
        .try_lock()
        .map_err(|_| AppError::new(ErrorCode::UpdateError, "已有更新任务正在进行"))?;

    // 更新安装可能直接退出进程（不经过 RunEvent::Exit）：此时若有抓取在跑，
    // 系统代理/CA 来不及清理。安装前拒绝并发抓取与生成/提交。
    // 用任务注册表判断（快照文件残留只是上次恢复失败，并不代表正在抓取；
    // 那种情况下更新装完后 recover_leftover 仍会重试恢复，不受安装影响）。
    if state.tasks.has_running(TaskKind::Capture) {
        return Err(AppError::new(
            ErrorCode::TaskRunning,
            "自动抓取正在进行，请等抓取结束后再安装更新",
        ));
    }
    {
        let guard = state.studio.lock().await;
        if matches!(
            guard.stage,
            crate::studio::service::Stage::Generating | crate::studio::service::Stage::Submitting
        ) || guard.gen_token.is_some()
            || guard.sub_token.is_some()
        {
            return Err(AppError::new(
                ErrorCode::TaskRunning,
                "工作台任务正在运行，请等任务结束后再安装更新",
            ));
        }
    }

    let settings = state.settings_snapshot();
    let updater = build_builder(&app, &settings.update_endpoint)?
        .build()
        .map_err(|e| AppError::new(ErrorCode::UpdateError, format!("更新器初始化失败：{}", e)))?;
    let Some(update) = updater
        .check()
        .await
        .map_err(|e| AppError::new(ErrorCode::UpdateError, format!("检查更新失败：{}", e)))?
    else {
        return Ok(UpdateCheckResult {
            status: "up_to_date".into(),
            current_version: app.package_info().version.to_string(),
            version: None,
            notes: None,
            date: None,
            message: "当前已是最新版本".into(),
        });
    };

    let version = update.version.clone();
    let current = update.current_version.clone();
    let notes = update.body.clone();
    // 下载计数经 Arc 共享给进度/安装/完成事件（闭包 move 后外部变量不再更新）。
    let downloaded = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let progress_counter = downloaded.clone();
    let progress_app = app.clone();
    let install_counter = downloaded.clone();
    let install_app = app.clone();

    update
        .download_and_install(
            move |chunk_len, total| {
                let downloaded = progress_counter
                    .fetch_add(chunk_len as u64, std::sync::atomic::Ordering::Relaxed)
                    + chunk_len as u64;
                let _ = progress_app.emit(
                    "qlit://update-progress",
                    UpdateProgressEvent {
                        downloaded,
                        total,
                        phase: "downloading".into(),
                    },
                );
            },
            move || {
                let _ = install_app.emit(
                    "qlit://update-progress",
                    UpdateProgressEvent {
                        downloaded: install_counter.load(std::sync::atomic::Ordering::Relaxed),
                        total: None,
                        phase: "installing".into(),
                    },
                );
            },
        )
        .await
        .map_err(|e| {
            AppError::new(ErrorCode::UpdateError, format!("下载或安装更新失败：{}", e))
                .with_retryable(true)
        })?;

    let _ = app.emit(
        "qlit://update-progress",
        UpdateProgressEvent {
            downloaded: downloaded.load(std::sync::atomic::Ordering::Relaxed),
            total: None,
            phase: "done".into(),
        },
    );
    tracing::info!(target: "update", "更新 {} 安装完成", version);

    Ok(UpdateCheckResult {
        status: "installed".into(),
        current_version: current,
        version: Some(version),
        notes,
        date: None,
        message: "更新已安装，请重启应用".into(),
    })
}
