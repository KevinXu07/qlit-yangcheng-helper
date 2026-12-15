//! 应用级命令：启动引导与设置。

use tauri::State;

use crate::auth::capture_status;
use crate::commands::ai::ai_key_status;
use crate::dto::{AppSettings, BootstrapInfo};
use crate::error::{AppError, AppResult};
use crate::platform;
use crate::state::AppState;

#[tauri::command]
pub fn bootstrap(app: tauri::AppHandle, state: State<'_, AppState>) -> BootstrapInfo {
    let platform = platform::info();
    BootstrapInfo {
        version: app.package_info().version.to_string(),
        os: platform.os.to_string(),
        arch: platform.arch.to_string(),
        secure_store: platform.secure_store,
        data_dir: state.data_dir.display().to_string(),
        log_dir: state.log_dir.display().to_string(),
        settings: state.settings_snapshot(),
        session: state.auth.status(),
        ai_key: ai_key_status(&state),
        migration: state.migration.read().clone(),
        auth_capture: capture_status(&state.data_dir),
        demo: state.demo.load(std::sync::atomic::Ordering::Relaxed),
    }
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state.settings_snapshot()
}

fn validate_settings(settings: &AppSettings) -> AppResult<()> {
    if !matches!(settings.theme_mode.as_str(), "light" | "dark" | "system") {
        return Err(AppError::validation(
            "theme_mode",
            "主题只能是 light/dark/system",
        ));
    }
    if settings.xwjl_min == 0
        || settings.xwjl_max == 0
        || settings.zjfs_min == 0
        || settings.zjfs_max == 0
    {
        return Err(AppError::validation("xwjl_min", "字数限制必须大于 0"));
    }
    if settings.xwjl_min > settings.xwjl_max {
        return Err(AppError::validation(
            "xwjl_min",
            "行为记录最小字数不能大于最大字数",
        ));
    }
    if settings.zjfs_min > settings.zjfs_max {
        return Err(AppError::validation(
            "zjfs_min",
            "总结反思最小字数不能大于最大字数",
        ));
    }
    if [
        settings.xwjl_min,
        settings.xwjl_max,
        settings.zjfs_min,
        settings.zjfs_max,
    ]
    .iter()
    .any(|value| *value > 5000)
    {
        return Err(AppError::validation("xwjl_max", "字数限制最多 5000 字"));
    }
    if !(0.0..=1.0).contains(&settings.creativity) {
        return Err(AppError::validation(
            "creativity",
            "内容灵活度应在 0 到 1 之间",
        ));
    }
    if !(1..=12).contains(&settings.batch_size) {
        return Err(AppError::validation(
            "batch_size",
            "每批天数应在 1 到 12 之间",
        ));
    }
    if !(1..=4).contains(&settings.workers) {
        return Err(AppError::validation("workers", "并发数应在 1 到 4 之间"));
    }
    if !(0.1..=0.9).contains(&settings.sim_threshold) {
        return Err(AppError::validation(
            "sim_threshold",
            "相似度阈值应在 0.1 到 0.9 之间",
        ));
    }
    if settings.persona.chars().count() > 2000 || settings.extra_rules.chars().count() > 2000 {
        return Err(AppError::validation(
            "persona",
            "写作偏好文本过长（最多 2000 字）",
        ));
    }
    if !(0.0..=1.0).contains(&settings.creativity) {
        return Err(AppError::validation(
            "creativity",
            "内容灵活度应在 0 到 1 之间",
        ));
    }
    if !(1..=12).contains(&settings.batch_size) {
        return Err(AppError::validation(
            "batch_size",
            "每批天数应在 1 到 12 之间",
        ));
    }
    if !(1..=4).contains(&settings.workers) {
        return Err(AppError::validation("workers", "并发数应在 1 到 4 之间"));
    }
    if !(0.1..=0.9).contains(&settings.sim_threshold) {
        return Err(AppError::validation(
            "sim_threshold",
            "相似度阈值应在 0.1 到 0.9 之间",
        ));
    }
    if settings.persona.chars().count() > 2000 || settings.extra_rules.chars().count() > 2000 {
        return Err(AppError::validation(
            "persona",
            "写作偏好文本过长（最多 2000 字）",
        ));
    }
    if settings.prompt_template.chars().count() > 20_000 {
        return Err(AppError::validation(
            "prompt_template",
            "提示词过长（最多 20000 字）",
        ));
    }
    if !(0.0..=60.0).contains(&settings.interval) {
        return Err(AppError::validation("interval", "提交间隔应在 0-60 秒之间"));
    }
    if settings.retry > 5 {
        return Err(AppError::validation("retry", "重试次数最多 5 次"));
    }
    if !matches!(
        settings.category_mode.as_str(),
        "rotate-all" | "fixed" | "rotate-subset"
    ) {
        return Err(AppError::validation(
            "category_mode",
            "类别模式只能是 rotate-all/fixed/rotate-subset",
        ));
    }
    if !settings.ai_base.trim().is_empty() {
        let base = settings.ai_base.trim();
        let parsed = url::Url::parse(base)
            .map_err(|_| AppError::validation("ai_base", "API Base 不是合法 URL"))?;
        let scheme = parsed.scheme();
        let local = matches!(parsed.host_str(), Some("127.0.0.1") | Some("localhost"));
        if scheme != "https" && !(scheme == "http" && local) {
            return Err(AppError::validation(
                "ai_base",
                "API Base 必须使用 HTTPS（本机调试可用 http://localhost）",
            ));
        }
    }
    if !settings.update_endpoint.trim().is_empty() {
        let endpoint = settings.update_endpoint.trim();
        let parsed = url::Url::parse(endpoint)
            .map_err(|_| AppError::validation("update_endpoint", "更新地址不是合法 URL"))?;
        if parsed.scheme() != "https" {
            return Err(AppError::validation(
                "update_endpoint",
                "更新地址必须使用 HTTPS",
            ));
        }
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub fn save_settings(
    state: State<'_, AppState>,
    mut settings: AppSettings,
) -> AppResult<AppSettings> {
    validate_settings(&settings)?;
    settings.prompt_template =
        crate::ai::prompt::sanitize_prompt_template(&settings.prompt_template);
    state.storage.save_settings(&settings)?;
    *state.settings.write() = settings.clone();
    tracing::info!(target: "settings", "设置已保存");
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_inverted_word_limits() {
        let settings = AppSettings {
            xwjl_min: 300,
            xwjl_max: 200,
            ..Default::default()
        };
        assert!(validate_settings(&settings).is_err());
    }

    #[test]
    fn rejects_insecure_ai_base() {
        let insecure = AppSettings {
            ai_base: "http://api.example.com/v1".into(),
            ..Default::default()
        };
        assert!(validate_settings(&insecure).is_err());
        let local = AppSettings {
            ai_base: "http://localhost:11434/v1".into(),
            ..Default::default()
        };
        assert!(validate_settings(&local).is_ok());
    }

    #[test]
    fn accepts_defaults() {
        assert!(validate_settings(&AppSettings::default()).is_ok());
    }
}
