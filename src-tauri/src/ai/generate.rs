//! 养成教育内容生成。
//!
//! 合规约束（与旧版的根本差异）：
//! - 用户必须提供真实活动素材；没有素材时**拒绝出稿**，不再使用任何模板虚构行为。
//! - AI 只做润色/结构整理，提示词强制“不得添加素材中没有的事实”。
//! - AI 失败时，只有在用户同时提供了反思素材的情况下才退回用户原文，
//!   并明确标注来源与原因；绝不生成虚构内容。

use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::ai::client::post_ai_completion;
use crate::ai::parse::{
    ai_response_content, extract_ai_sections, has_meta_leak, is_placeholder_text, is_refusal_text,
};
use crate::ai::prompt::{render_prompt, sanitize_prompt_template, AI_SYSTEM_PROMPT};
use crate::dto::{AiConfig, GeneratedContent};
use crate::error::{preview, AppError, AppResult, ErrorCode};

pub struct DraftInput<'a> {
    pub category: &'a str,
    pub rq: &'a str,
    pub material: &'a str,
    pub reflection: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct DraftLimits {
    pub xwjl_min: u32,
    pub xwjl_max: u32,
    pub zjfs_min: u32,
    pub zjfs_max: u32,
}

impl Default for DraftLimits {
    fn default() -> Self {
        Self {
            xwjl_min: 150,
            xwjl_max: 250,
            zjfs_min: 120,
            zjfs_max: 200,
        }
    }
}

impl From<&AiConfig> for DraftLimits {
    fn from(ai: &AiConfig) -> Self {
        Self {
            xwjl_min: ai.xwjl_min,
            xwjl_max: ai.xwjl_max,
            zjfs_min: ai.zjfs_min,
            zjfs_max: ai.zjfs_max,
        }
    }
}

fn count_chars(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

fn length_warnings(xwjl: &str, zjfs: &str, limits: DraftLimits) -> Vec<String> {
    let mut warnings = Vec::new();
    let xwjl_len = count_chars(xwjl);
    if xwjl_len < limits.xwjl_min as usize {
        warnings.push(format!(
            "行为记录约 {} 字，低于设定的 {} 字",
            xwjl_len, limits.xwjl_min
        ));
    } else if xwjl_len > limits.xwjl_max as usize {
        warnings.push(format!(
            "行为记录约 {} 字，高于设定的 {} 字",
            xwjl_len, limits.xwjl_max
        ));
    }
    let zjfs_len = count_chars(zjfs);
    if zjfs_len < limits.zjfs_min as usize {
        warnings.push(format!(
            "总结反思约 {} 字，低于设定的 {} 字",
            zjfs_len, limits.zjfs_min
        ));
    } else if zjfs_len > limits.zjfs_max as usize {
        warnings.push(format!(
            "总结反思约 {} 字，高于设定的 {} 字",
            zjfs_len, limits.zjfs_max
        ));
    }
    warnings
}

/// 用用户原文出稿（不使用 AI）。
fn material_draft(
    input: &DraftInput<'_>,
    limits: DraftLimits,
    extra: Option<String>,
) -> GeneratedContent {
    let mut warnings = length_warnings(input.material, input.reflection, limits);
    if let Some(note) = extra {
        warnings.insert(0, note);
    }
    GeneratedContent {
        xwjl: input.material.trim().to_string(),
        zjfs: input.reflection.trim().to_string(),
        source: "material".into(),
        warnings,
    }
}

fn validate_ai_output(content: &str) -> AppResult<(String, String)> {
    let (xwjl, zjfs) = extract_ai_sections(content)?;
    if is_placeholder_text(&xwjl) || is_placeholder_text(&zjfs) {
        return Err(AppError::ai(
            ErrorCode::AiInvalidOutput,
            "AI 返回了省略号或占位内容",
        ));
    }
    if has_meta_leak(&xwjl) || has_meta_leak(&zjfs) {
        return Err(AppError::ai(
            ErrorCode::AiInvalidOutput,
            "AI 返回混入了思考过程或说明文字",
        ));
    }
    if is_refusal_text(&xwjl) || is_refusal_text(&zjfs) || is_refusal_text(content) {
        return Err(AppError::ai(
            ErrorCode::AiInvalidOutput,
            "AI 返回了拒答或说明文字",
        ));
    }
    Ok((xwjl, zjfs))
}

async fn ai_draft(
    ai: &AiConfig,
    input: &DraftInput<'_>,
    token: &CancellationToken,
) -> AppResult<(String, String)> {
    let template = sanitize_prompt_template(&ai.prompt_template);
    let prompt = render_prompt(
        &template,
        input.category,
        input.rq,
        &ai.style,
        input.material.trim(),
        input.reflection.trim(),
        ai.xwjl_min,
        ai.xwjl_max,
        ai.zjfs_min,
        ai.zjfs_max,
    );
    let messages = vec![
        json!({"role": "system", "content": AI_SYSTEM_PROMPT}),
        json!({"role": "user", "content": prompt}),
    ];
    let response = post_ai_completion(ai, &messages, 120, None, token).await?;
    let content = ai_response_content(&response.body);
    if content.trim().is_empty() {
        return Err(AppError::ai(
            ErrorCode::AiInvalidOutput,
            "AI 返回为空或无法识别响应格式",
        ));
    }
    validate_ai_output(&content)
}

/// 生成一天的草稿。
///
/// - `ai` 为 `None` 或未配置：直接使用用户素材（要求反思素材也非空）。
/// - AI 失败：有反思素材时退回原文并给出警告；否则返回错误。
pub async fn generate_draft(
    ai: Option<&AiConfig>,
    input: DraftInput<'_>,
    limits: DraftLimits,
    token: &CancellationToken,
) -> AppResult<GeneratedContent> {
    let material = input.material.trim();
    if material.is_empty() {
        return Err(AppError::ai(
            ErrorCode::AiNoMaterial,
            format!("{} 没有可用的活动素材，已跳过生成", input.rq),
        ));
    }
    let reflection = input.reflection.trim();
    if material.chars().count() > 20_000 || reflection.chars().count() > 20_000 {
        return Err(AppError::validation(
            "notes",
            "活动素材或反思素材过长（最多 20000 字），请拆分到按日期素材中",
        ));
    }

    let Some(ai) = ai.filter(|cfg| cfg.enabled()) else {
        if reflection.is_empty() {
            return Err(AppError::ai(
                ErrorCode::AiNotConfigured,
                format!(
                    "{} 未配置 AI，且没有填写反思素材；为避免虚构内容，请补充反思素材或配置 AI",
                    input.rq
                ),
            ));
        }
        return Ok(material_draft(&input, limits, None));
    };

    match ai_draft(ai, &input, token).await {
        Ok((xwjl, zjfs)) => {
            let warnings = length_warnings(&xwjl, &zjfs, limits);
            Ok(GeneratedContent {
                xwjl,
                zjfs,
                source: "ai".into(),
                warnings,
            })
        }
        Err(err) if err.code == ErrorCode::Cancelled => Err(err),
        Err(err) => {
            tracing::warn!(target: "ai", "AI 生成失败（{}）", err.message);
            if reflection.is_empty() {
                return Err(err);
            }
            Ok(material_draft(
                &input,
                limits,
                Some(format!(
                    "AI 生成失败，已使用你提供的原始素材：{}",
                    preview(&err.message, 120)
                )),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> DraftLimits {
        DraftLimits::default()
    }

    #[tokio::test]
    async fn no_material_is_rejected_instead_of_fabricating() {
        let token = CancellationToken::new();
        let err = generate_draft(
            None,
            DraftInput {
                category: "爱党爱国",
                rq: "2026-06-01",
                material: "   ",
                reflection: "反思",
            },
            limits(),
            &token,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::AiNoMaterial);
    }

    #[tokio::test]
    async fn no_ai_requires_reflection_material() {
        let token = CancellationToken::new();
        let err = generate_draft(
            None,
            DraftInput {
                category: "诚实守信",
                rq: "2026-06-02",
                material: "参加了班级诚信主题活动",
                reflection: "",
            },
            limits(),
            &token,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::AiNotConfigured);
    }

    #[tokio::test]
    async fn no_ai_uses_user_material_verbatim() {
        let token = CancellationToken::new();
        let draft = generate_draft(
            None,
            DraftInput {
                category: "诚实守信",
                rq: "2026-06-02",
                material: "参加了班级诚信主题活动",
                reflection: "认识到诚信要从小事做起",
            },
            limits(),
            &token,
        )
        .await
        .unwrap();
        assert_eq!(draft.source, "material");
        assert_eq!(draft.xwjl, "参加了班级诚信主题活动");
        assert_eq!(draft.zjfs, "认识到诚信要从小事做起");
    }

    #[tokio::test]
    async fn ai_failure_falls_back_to_material_with_warning() {
        let token = CancellationToken::new();
        let ai = AiConfig {
            base: "http://127.0.0.1:9/v1".into(),
            key: "sk-test".into(),
            model: "m".into(),
            style: "正式".into(),
            xwjl_min: 10,
            xwjl_max: 200,
            zjfs_min: 10,
            zjfs_max: 200,
            prompt_template: String::new(),
        };
        let draft = generate_draft(
            Some(&ai),
            DraftInput {
                category: "勤奋学习",
                rq: "2026-06-03",
                material: "在图书馆自习三小时",
                reflection: "复习效率比上周更高",
            },
            limits(),
            &token,
        )
        .await
        .unwrap();
        assert_eq!(draft.source, "material");
        assert!(draft.warnings[0].contains("AI 生成失败"));
        assert_eq!(draft.xwjl, "在图书馆自习三小时");
    }

    #[tokio::test]
    async fn cancelled_ai_returns_cancelled() {
        let token = CancellationToken::new();
        token.cancel();
        let ai = AiConfig {
            base: "http://127.0.0.1:9/v1".into(),
            key: "sk-test".into(),
            model: "m".into(),
            style: "正式".into(),
            xwjl_min: 10,
            xwjl_max: 200,
            zjfs_min: 10,
            zjfs_max: 200,
            prompt_template: String::new(),
        };
        let err = generate_draft(
            Some(&ai),
            DraftInput {
                category: "勤奋学习",
                rq: "2026-06-03",
                material: "在图书馆自习三小时",
                reflection: "复习效率更高",
            },
            limits(),
            &token,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);
    }

    #[test]
    fn length_warnings_are_reported() {
        let warnings = length_warnings("短", "也短", limits());
        assert_eq!(warnings.len(), 2);
        let warnings = length_warnings(&"字".repeat(200), &"字".repeat(150), limits());
        assert!(warnings.is_empty());
    }
}
