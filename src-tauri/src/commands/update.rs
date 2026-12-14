//! OTA 更新命令（Tauri Updater，签名验证由插件完成）。

use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::UpdaterExt;

use crate::dto::{UpdateCheckResult, UpdateProgressEvent};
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
    let mut downloaded: u64 = 0;
    let progress_app = app.clone();
    let install_app = app.clone();

    update
        .download_and_install(
            move |chunk_len, total| {
                downloaded += chunk_len as u64;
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
                        downloaded: 0,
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
            downloaded,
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
