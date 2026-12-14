//! AI 相关命令。

use tauri::State;
use tokio_util::sync::CancellationToken;

use crate::ai::client;
use crate::ai::generate::{generate_draft, DraftInput, DraftLimits};
use crate::dto::{
    AiConfig, AiKeyInput, AiKeyStatus, AiModelsResult, AiPreviewInput, AiTestResult,
    GeneratedContent,
};
use crate::error::{AppError, AppResult};
use crate::secrets::mask_secret;
use crate::state::AppState;

pub fn ai_key_status(state: &AppState) -> AiKeyStatus {
    let key = state.vault.ai_key();
    AiKeyStatus {
        stored: key.is_some(),
        masked: key.as_deref().map(mask_secret),
        persisted: state.vault.ai_key_persisted(),
        backend: state.vault.backend_name().to_string(),
    }
}

/// 解析 AI 配置：命令参数中的临时 Key 优先于钥匙串。
fn resolve_ai(state: &AppState, key_override: &str) -> AppResult<AiConfig> {
    let settings = state.settings_snapshot();
    let key = if key_override.trim().is_empty() {
        state.vault.ai_key().unwrap_or_default()
    } else {
        key_override.trim().to_string()
    };
    let ai = AiConfig::from_settings(&settings, &key);
    ai.validate()?;
    Ok(ai)
}

#[tauri::command(rename_all = "snake_case")]
pub fn set_ai_key(state: State<'_, AppState>, input: AiKeyInput) -> AppResult<AiKeyStatus> {
    let key = input.key.trim();
    if key.is_empty() {
        state.vault.clear_ai_key()?;
    } else if input.remember {
        state.vault.set_ai_key(key);
    } else {
        // 未勾选“记住”时只保存在内存，并清理可能存在的旧持久化 Key。
        state.vault.set_ai_key_memory_only(key);
    }

    let mut settings = state.settings_snapshot();
    settings.remember_ai_key = input.remember;
    state.storage.save_settings(&settings)?;
    *state.settings.write() = settings;

    tracing::info!(
        target: "ai",
        "AI Key 已更新（持久化：{}）",
        state.vault.ai_key_persisted()
    );
    Ok(ai_key_status(&state))
}

#[tauri::command]
pub fn clear_ai_key(state: State<'_, AppState>) -> AppResult<AiKeyStatus> {
    state.vault.clear_ai_key()?;
    tracing::info!(target: "ai", "AI Key 已清除");
    Ok(ai_key_status(&state))
}

#[tauri::command]
pub fn ai_key_status_command(state: State<'_, AppState>) -> AiKeyStatus {
    ai_key_status(&state)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn test_ai_connection(
    state: State<'_, AppState>,
    ai_key: Option<String>,
) -> AppResult<AiTestResult> {
    let ai = match resolve_ai(&state, ai_key.as_deref().unwrap_or("")) {
        Ok(ai) => ai,
        Err(err) => {
            return Ok(AiTestResult {
                connected: false,
                detail: err.message,
            })
        }
    };
    let token = CancellationToken::new();
    match client::test_connection(&ai, &token).await {
        Ok(detail) => {
            tracing::info!(target: "ai", "连通性测试成功");
            Ok(AiTestResult {
                connected: true,
                detail,
            })
        }
        Err(err) => {
            tracing::warn!(target: "ai", "连通性测试失败：{}", err.message);
            Ok(AiTestResult {
                connected: false,
                detail: err.message,
            })
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_ai_models(
    state: State<'_, AppState>,
    ai_key: Option<String>,
) -> AppResult<AiModelsResult> {
    let ai = match resolve_ai(&state, ai_key.as_deref().unwrap_or("")) {
        Ok(ai) => ai,
        Err(err) => {
            return Ok(AiModelsResult {
                models: vec![],
                detail: err.message,
            })
        }
    };
    let token = CancellationToken::new();
    match client::list_models(&ai, &token).await {
        Ok(models) => Ok(AiModelsResult {
            detail: format!("获取到 {} 个模型", models.len()),
            models,
        }),
        Err(err) => Ok(AiModelsResult {
            models: vec![],
            detail: err.message,
        }),
    }
}

/// 生成一条预览，不提交。无素材时返回 AI_NO_MATERIAL。
#[tauri::command(rename_all = "snake_case")]
pub async fn preview_draft(
    state: State<'_, AppState>,
    input: AiPreviewInput,
) -> AppResult<GeneratedContent> {
    if input.rq.trim().is_empty() {
        return Err(AppError::validation("rq", "请选择日期"));
    }
    if input.category.trim().is_empty() {
        return Err(AppError::validation("category", "请选择类别"));
    }
    let settings = state.settings_snapshot();
    let key = if input.ai_key.trim().is_empty() {
        state.vault.ai_key().unwrap_or_default()
    } else {
        input.ai_key.trim().to_string()
    };
    let ai = AiConfig::from_settings(&settings, &key);
    let limits = DraftLimits {
        xwjl_min: settings.xwjl_min,
        xwjl_max: settings.xwjl_max,
        zjfs_min: settings.zjfs_min,
        zjfs_max: settings.zjfs_max,
    };
    // 有 Key 但配置不完整时明确报错，而不是悄悄退回原始素材；无 Key 才用原始素材模式。
    if !key.is_empty() {
        ai.validate()?;
    }
    let token = CancellationToken::new();
    let draft = generate_draft(
        if ai.enabled() { Some(&ai) } else { None },
        DraftInput {
            category: input.category.trim(),
            rq: input.rq.trim(),
            material: &input.material,
            reflection: &input.reflection,
        },
        limits,
        &token,
    )
    .await?;
    tracing::info!(target: "ai", "预览生成完成（来源：{}）", draft.source);
    Ok(draft)
}

/// 明确声明“AI 未配置”这一状态，避免前端把空 Key 当成错误。
#[tauri::command]
pub fn ai_configured(state: State<'_, AppState>) -> bool {
    let settings = state.settings_snapshot();
    let key = state.vault.ai_key().unwrap_or_default();
    let ai = AiConfig::from_settings(&settings, &key);
    ai.enabled()
}

#[cfg(test)]
mod tests {
    use crate::dto::AiConfig;
    use crate::error::ErrorCode;

    #[test]
    fn missing_key_is_reported_as_not_configured() {
        let ai = AiConfig {
            base: "https://api.example.com/v1".into(),
            key: String::new(),
            model: "m".into(),
            style: "正式".into(),
            xwjl_min: 10,
            xwjl_max: 20,
            zjfs_min: 10,
            zjfs_max: 20,
            prompt_template: String::new(),
        };
        assert_eq!(ai.validate().unwrap_err().code, ErrorCode::AiNotConfigured);
    }
}
