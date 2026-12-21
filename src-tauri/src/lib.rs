//! QLIT 养成教育助手 — Tauri 2 应用入口。
//!
//! 分层：commands（薄命令层）→ services（业务）→ campus/ai/storage/platform。
//! lib.rs 只负责插件注册、状态初始化与命令表，不包含业务逻辑。

pub mod ai;
pub mod auth;
pub mod campus;
pub mod commands;
pub mod dto;
pub mod error;
pub mod logging;
pub mod platform;
pub mod records;
pub mod secrets;
pub mod state;
pub mod storage;
pub mod studio;
pub mod tasks;

use std::sync::Arc;

use tauri::Manager;

use crate::secrets::{KeyringStore, SecretVault};
use crate::state::AppState;
use crate::storage::Storage;

fn fallback_data_dir() -> std::path::PathBuf {
    storage::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(".qlit-yangcheng-helper")
}

pub fn run() {
    tauri::Builder::default()
        // single-instance 必须是第一个注册的插件。
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| fallback_data_dir());
            let log_dir = app
                .path()
                .app_log_dir()
                .unwrap_or_else(|_| data_dir.join("logs"));
            std::fs::create_dir_all(&data_dir)?;

            logging::init(app.handle().clone(), log_dir.clone());

            crate::auth::platform_capture::recover_leftover(&data_dir);

            let storage = Storage::new(&data_dir);
            let migration = storage::scan_and_merge_legacy(&storage);
            let settings = storage.load_settings();

            // 窗口在配置里设为不可见；尽早（状态装配之前）完成边框样式与背景色
            // 并显示，避免开屏闪原生标题栏与默认白底，也避免后续初始化失败时静默无窗口。
            if let Some(window) = app.get_webview_window("main") {
                #[cfg(target_os = "macos")]
                {
                    let _ = window.set_title_bar_style(tauri::TitleBarStyle::Overlay);
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let _ = window.set_decorations(false);
                }
                let dark = match settings.theme_mode.as_str() {
                    "dark" => true,
                    "light" => false,
                    _ => window
                        .theme()
                        .map(|t| t == tauri::Theme::Dark)
                        .unwrap_or(false),
                };
                let color = if dark {
                    tauri::window::Color(0x13, 0x13, 0x13, 0xFF)
                } else {
                    tauri::window::Color(0xF5, 0xF4, 0xF1, 0xFF)
                };
                let _ = window.set_background_color(Some(color));
                let _ = window.show();
            }

            for note in &migration.notes {
                tracing::info!(target: "migration", "{}", note);
            }

            let vault = SecretVault::new(Arc::new(KeyringStore));
            app.manage(AppState::new(
                data_dir, log_dir, vault, storage, settings, migration,
            ));

            tracing::info!(
                target: "app",
                "启动完成：{} {}",
                platform::info().os,
                platform::info().arch
            );

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::bootstrap,
            commands::app::get_settings,
            commands::app::save_settings,
            commands::auth::import_session,
            commands::auth::session_status,
            commands::auth::clear_session,
            commands::auth::check_session,
            commands::auth::load_campus_snapshot,
            commands::auth::import_legacy_session,
            commands::auth::capture_status,
            commands::auth::auth_capture_blocked,
            commands::auth::start_capture,
            commands::auth::remove_capture_ca,
            commands::growth::growth_context,
            commands::growth::growth_list_plans,
            commands::growth::growth_create_plan,
            commands::growth::growth_fill_plan,
            commands::growth::growth_list_activities,
            commands::growth::growth_create_activity,
            commands::growth::growth_upload_activity_image,
            commands::growth::growth_submit_self_eval,
            commands::growth::growth_list_scores,
            commands::growth::growth_score_detail,
            commands::ai::set_ai_key,
            commands::ai::clear_ai_key,
            commands::ai::ai_key_status_command,
            commands::ai::test_ai_connection,
            commands::ai::list_ai_models,
            commands::ai::preview_draft,
            commands::ai::ai_configured,
            commands::records::start_fill,
            commands::records::cancel_task,
            commands::records::list_tasks,
            commands::records::resolve_fill_preview,
            commands::records::save_record,
            commands::records::record_detail,
            commands::logs::get_logs,
            commands::logs::clear_logs,
            commands::logs::export_logs,
            commands::update::update_check,
            commands::update::update_install,
            commands::update::updater_ready,
            commands::studio::studio_get,
            commands::studio::studio_set_inputs,
            commands::studio::studio_reseed,
            commands::studio::studio_generate,
            commands::studio::studio_cancel_generate,
            commands::studio::studio_regenerate,
            commands::studio::studio_regenerate_attention,
            commands::studio::studio_edit,
            commands::studio::studio_toggle_skip,
            commands::studio::studio_submit_cmd,
            commands::studio::studio_cancel_submit,
            commands::studio::studio_retry_failed,
            commands::studio::studio_new_round,
            commands::studio::studio_back_to_config,
            commands::studio::set_demo,
            commands::studio::demo_mode,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            // 正常退出时兜底清理抓取残留（系统代理 + 本地 CA）：
            // 抓取中关窗口不再把整机代理指向已停监听的本地端口。
            // 无残留快照时 recover_leftover 直接返回；强杀/panic=abort 仍靠下次启动恢复。
            if matches!(event, tauri::RunEvent::Exit) {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    let data_dir = state.data_dir.clone();
                    crate::auth::platform_capture::recover_leftover(&data_dir);
                }
            }
        });
}
