//! OpenAI 兼容 / Responses 兼容 AI 客户端。
//!
//! - 自动在 Chat Completions 与 Responses 之间切换；
//! - JSON mode 被 400/422 拒绝时自动降级重试；
//! - 所有请求支持取消（CancellationToken）；
//! - 不接收校园凭据，只发送用户素材。

use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use crate::ai::parse::ai_response_content;
use crate::dto::AiConfig;
use crate::error::{preview, read_body_limited, AppError, AppResult, ErrorCode};

/// AI 响应体上限。
const MAX_AI_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProtocol {
    Chat,
    Responses,
}

impl AiProtocol {
    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "Chat Completions",
            Self::Responses => "Responses API",
        }
    }
}

fn base_shape_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(https?://[^/]+)(/.*)?$").expect("base shape regex"))
}

/// 返回兼容服务可能使用的 API 入口，顺序优先标准 /v1 路径。
pub fn ai_endpoint_candidates(base: &str) -> AppResult<Vec<(AiProtocol, String)>> {
    let endpoint = base.trim().trim_end_matches('/');
    if endpoint.is_empty() {
        return Err(AppError::validation("ai_base", "未填写 API Base"));
    }

    if endpoint.ends_with("/chat/completions") {
        return Ok(vec![(AiProtocol::Chat, endpoint.to_string())]);
    }
    if endpoint.ends_with("/responses") {
        return Ok(vec![(AiProtocol::Responses, endpoint.to_string())]);
    }

    let is_root = base_shape_regex()
        .captures(endpoint)
        .map(|caps| {
            caps.get(2)
                .map(|m| m.as_str().trim_matches('/').is_empty())
                .unwrap_or(true)
        })
        .unwrap_or(false);
    let special_root = url::Url::parse(endpoint)
        .ok()
        .and_then(|parsed| parsed.host_str().map(|host| host.to_ascii_lowercase()))
        .is_some_and(|host| host == "api.deepseek.com" || host == "api.minimaxi.com");

    if is_root || special_root {
        let versioned = format!("{}/v1", endpoint);
        return Ok(vec![
            (AiProtocol::Chat, format!("{}/chat/completions", versioned)),
            (AiProtocol::Responses, format!("{}/responses", versioned)),
            (AiProtocol::Chat, format!("{}/chat/completions", endpoint)),
            (AiProtocol::Responses, format!("{}/responses", endpoint)),
        ]);
    }
    Ok(vec![
        (AiProtocol::Chat, format!("{}/chat/completions", endpoint)),
        (AiProtocol::Responses, format!("{}/responses", endpoint)),
    ])
}

/// 模型列表接口候选地址。
pub fn models_endpoint_candidates(base: &str) -> AppResult<Vec<String>> {
    let mut endpoint = base.trim().trim_end_matches('/').to_string();
    if endpoint.is_empty() {
        return Err(AppError::validation("ai_base", "未填写 API Base"));
    }
    for suffix in ["/chat/completions", "/responses"] {
        if endpoint.ends_with(suffix) {
            endpoint.truncate(endpoint.len() - suffix.len());
            break;
        }
    }
    if endpoint.ends_with("/v1") {
        return Ok(vec![format!("{}/models", endpoint)]);
    }
    let is_root = base_shape_regex()
        .captures(&endpoint)
        .map(|caps| {
            caps.get(2)
                .map(|m| m.as_str().trim_matches('/').is_empty())
                .unwrap_or(true)
        })
        .unwrap_or(false);
    if is_root {
        return Ok(vec![
            format!("{}/v1/models", endpoint),
            format!("{}/models", endpoint),
        ]);
    }
    Ok(vec![
        format!("{}/models", endpoint),
        format!("{}/v1/models", endpoint),
    ])
}

/// 复用的 AI 客户端：连接池共享；单请求超时通过 `RequestBuilder::timeout` 覆盖。
pub fn ai_shared_client() -> AppResult<reqwest::Client> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    let entry = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .use_rustls_tls()
            .timeout(Duration::from_secs(120))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())
    });
    match entry {
        Ok(client) => Ok(client.clone()),
        Err(message) => Err(AppError::new(
            ErrorCode::Internal,
            format!("HTTP 客户端初始化失败：{}", message),
        )),
    }
}

#[derive(Debug)]
pub struct AiResponse {
    pub body: String,
    pub protocol: AiProtocol,
    pub endpoint: String,
}

fn is_html_response(content_type: &str, body: &str) -> bool {
    let body_start = body.trim_start().to_lowercase();
    content_type.to_lowercase().contains("text/html")
        || body_start.starts_with("<!doctype html")
        || body_start.starts_with("<html")
}

fn build_payloads(
    protocol: AiProtocol,
    model: &str,
    messages: &[Value],
    max_tokens: Option<u32>,
    temperature: f64,
) -> (Value, Value) {
    match protocol {
        AiProtocol::Chat => {
            let mut payload = json!({
                "model": model,
                "messages": messages,
                "temperature": temperature,
                "stream": false,
            });
            if let Some(mt) = max_tokens {
                payload["max_tokens"] = json!(mt);
            }
            let mut with_format = payload.clone();
            with_format["response_format"] = json!({"type": "json_object"});
            (payload, with_format)
        }
        AiProtocol::Responses => {
            let system: Vec<String> = messages
                .iter()
                .filter(|m| m.get("role").and_then(Value::as_str) == Some("system"))
                .filter_map(|m| m.get("content").and_then(Value::as_str))
                .map(str::to_string)
                .collect();
            let input: Vec<Value> = messages
                .iter()
                .filter(|m| m.get("role").and_then(Value::as_str) != Some("system"))
                .cloned()
                .collect();
            let mut payload = json!({
                "model": model,
                "input": input,
                "instructions": system.join("\n\n"),
                "temperature": temperature,
                "stream": false,
            });
            if let Some(mt) = max_tokens {
                payload["max_output_tokens"] = json!(mt);
            }
            let mut with_format = payload.clone();
            with_format["text"] = json!({"format": {"type": "json_object"}});
            (payload, with_format)
        }
    }
}

async fn send_with_cancel(
    client: &reqwest::Client,
    endpoint: &str,
    key: &str,
    body: &Value,
    timeout_secs: u64,
    token: &CancellationToken,
) -> AppResult<reqwest::Response> {
    let fut = client
        .post(endpoint)
        .timeout(Duration::from_secs(timeout_secs))
        .header("Authorization", format!("Bearer {}", key))
        .header("Content-Type", "application/json")
        .json(body)
        .send();
    tokio::select! {
        _ = token.cancelled() => Err(AppError::cancelled()),
        response = fut => response.map_err(AppError::from),
    }
}

/// 发送完成请求。成功返回 2xx 响应；可切换协议的端点失败会自动尝试下一个。
pub async fn post_ai_completion(
    ai: &AiConfig,
    messages: &[Value],
    timeout_secs: u64,
    max_tokens: Option<u32>,
    token: &CancellationToken,
) -> AppResult<AiResponse> {
    post_ai_completion_at(ai, messages, timeout_secs, max_tokens, 0.7, token).await
}

/// 带温度的版本（工作台批次生成按创意度传参）。
pub async fn post_ai_completion_at(
    ai: &AiConfig,
    messages: &[Value],
    timeout_secs: u64,
    max_tokens: Option<u32>,
    temperature: f64,
    token: &CancellationToken,
) -> AppResult<AiResponse> {
    ai.validate()?;
    let client = ai_shared_client()?;
    let mut last_error: Option<AppError> = None;

    for (protocol, endpoint) in ai_endpoint_candidates(&ai.base)? {
        let (plain, with_format) =
            build_payloads(protocol, &ai.model, messages, max_tokens, temperature);

        let response = send_with_cancel(
            &client,
            &endpoint,
            &ai.key,
            &with_format,
            timeout_secs,
            token,
        )
        .await?;
        let mut status = response.status().as_u16();

        // 部分中转服务不支持 JSON mode：去掉格式声明重试一次。
        let response = if status == 400 || status == 422 {
            send_with_cancel(&client, &endpoint, &ai.key, &plain, timeout_secs, token).await?
        } else {
            response
        };
        status = response.status().as_u16();

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = read_body_limited(
            response,
            MAX_AI_BODY_BYTES,
            ErrorCode::AiUpstream,
            "AI 服务",
        )
        .await?;

        if (200..300).contains(&status) {
            if is_html_response(&content_type, &body) {
                last_error = Some(AppError::new(
                    ErrorCode::AiUpstream,
                    "AI 端点返回了 HTML 页面，可能 Base URL 配置错误",
                ));
                continue;
            }
            return Ok(AiResponse {
                body,
                protocol,
                endpoint,
            });
        }

        if matches!(status, 404 | 405 | 501) || is_html_response(&content_type, &body) {
            last_error = Some(AppError::new(
                ErrorCode::AiUpstream,
                format!("AI 端点不可用（HTTP {}）", status),
            ));
            continue;
        }

        return Err(AppError::from_ai_status(status, &ai_response_error(&body)));
    }

    Err(last_error.unwrap_or_else(|| {
        AppError::new(
            ErrorCode::AiUpstream,
            "没有可用的 AI API 入口，请检查 API Base",
        )
    }))
}

/// 提取服务端错误详情。
pub fn ai_response_error(body: &str) -> String {
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(body) {
        if let Some(error) = map.get("error") {
            if let Some(obj) = error.as_object() {
                for key in ["message", "detail"] {
                    if let Some(message) = obj.get(key).and_then(Value::as_str) {
                        if !message.is_empty() {
                            return preview(message, 220);
                        }
                    }
                }
            }
            if let Some(message) = error.as_str() {
                if !message.is_empty() {
                    return preview(message, 220);
                }
            }
        }
        for key in ["message", "detail", "msg"] {
            if let Some(message) = map.get(key).and_then(Value::as_str) {
                if !message.is_empty() {
                    return preview(message, 220);
                }
            }
        }
    }
    let trimmed = preview(body, 220);
    if trimmed.is_empty() {
        "服务端未返回错误详情".into()
    } else {
        trimmed
    }
}

/// 获取当前 API Key 可访问的模型 ID 列表。
pub async fn list_models(ai: &AiConfig, token: &CancellationToken) -> AppResult<Vec<String>> {
    if ai.key.trim().is_empty() {
        return Err(AppError::new(ErrorCode::AiNotConfigured, "未填写 API Key"));
    }
    let endpoints = models_endpoint_candidates(&ai.base)?;
    let client = ai_shared_client()?;
    let mut last_error: Option<AppError> = None;

    for endpoint in &endpoints {
        let fut = client
            .get(endpoint)
            .timeout(Duration::from_secs(20))
            .header("Authorization", format!("Bearer {}", ai.key))
            .send();
        let response = tokio::select! {
            _ = token.cancelled() => return Err(AppError::cancelled()),
            response = fut => response?,
        };
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = read_body_limited(
            response,
            MAX_AI_BODY_BYTES,
            ErrorCode::AiUpstream,
            "模型列表接口",
        )
        .await?;

        if matches!(status, 404 | 405 | 501) || is_html_response(&content_type, &body) {
            last_error = Some(AppError::new(
                ErrorCode::AiUpstream,
                format!("模型列表端点不可用（HTTP {}）", status),
            ));
            continue;
        }
        if !(200..300).contains(&status) {
            return Err(AppError::from_ai_status(status, &ai_response_error(&body)));
        }

        let payload: Value = serde_json::from_str(&body).map_err(|_| {
            AppError::new(
                ErrorCode::AiUpstream,
                format!("模型列表响应不是 JSON：{}", preview(&body, 160)),
            )
        })?;
        let raw_models = if payload.is_object() {
            payload
                .get("data")
                .or_else(|| payload.get("models"))
                .cloned()
                .unwrap_or(Value::Array(vec![]))
        } else {
            payload
        };
        let Some(items) = raw_models.as_array() else {
            return Err(AppError::new(ErrorCode::AiUpstream, "模型列表响应格式异常"));
        };
        let mut models: Vec<String> = vec![];
        for item in items {
            let id = if let Some(s) = item.as_str() {
                s.trim().to_string()
            } else if let Some(obj) = item.as_object() {
                obj.get("id")
                    .or_else(|| obj.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string()
            } else {
                String::new()
            };
            if !id.is_empty() && !models.contains(&id) {
                models.push(id);
            }
        }
        if models.is_empty() {
            return Err(AppError::new(
                ErrorCode::AiUpstream,
                "接口返回了空的模型列表",
            ));
        }
        models.sort();
        return Ok(models);
    }

    Err(last_error
        .unwrap_or_else(|| AppError::new(ErrorCode::AiUpstream, "未找到可用的模型列表接口")))
}

/// 测试 AI 连接：发一个极简请求，不依赖校园 session。
pub async fn test_connection(ai: &AiConfig, token: &CancellationToken) -> AppResult<String> {
    ai.validate()?;
    let messages = vec![
        json!({"role": "system", "content": "你是连通性测试助手，只返回OK。"}),
        json!({"role": "user", "content": "请回复OK"}),
    ];
    let response = post_ai_completion(ai, &messages, 20, Some(16), token).await?;
    let content = ai_response_content(&response.body);
    if content.is_empty() {
        return Ok("连接正常（HTTP 200，但响应中没有可读取的文本）".into());
    }
    Ok(format!(
        "连接正常（{}，模型 {} 回复：{}）",
        response.protocol.label(),
        ai.model,
        preview(&content, 30)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_base_prefers_v1_endpoints() {
        let candidates = ai_endpoint_candidates("https://sub2api.example.invalid").unwrap();
        assert_eq!(
            candidates[0].1,
            "https://sub2api.example.invalid/v1/chat/completions"
        );
        assert_eq!(
            candidates[1].1,
            "https://sub2api.example.invalid/v1/responses"
        );
        assert_eq!(
            candidates[2].1,
            "https://sub2api.example.invalid/chat/completions"
        );
    }

    #[test]
    fn v1_base_appends_directly() {
        let candidates = ai_endpoint_candidates("https://example.invalid/v1").unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(
            candidates[0].1,
            "https://example.invalid/v1/chat/completions"
        );
        assert_eq!(candidates[1].1, "https://example.invalid/v1/responses");
    }

    #[test]
    fn non_root_path_keeps_direct_concat() {
        let candidates = ai_endpoint_candidates("https://open.bigmodel.cn/api/paas/v4").unwrap();
        assert_eq!(
            candidates[0].1,
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
    }

    #[test]
    fn explicit_full_endpoint_is_used_verbatim() {
        let candidates = ai_endpoint_candidates("https://x.invalid/v1/chat/completions").unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].0, AiProtocol::Chat);
        let responses = ai_endpoint_candidates("https://x.invalid/v1/responses").unwrap();
        assert_eq!(responses[0].0, AiProtocol::Responses);
    }

    #[test]
    fn deepseek_root_is_versioned() {
        let candidates = ai_endpoint_candidates("https://api.deepseek.com").unwrap();
        assert_eq!(
            candidates[0].1,
            "https://api.deepseek.com/v1/chat/completions"
        );
    }

    #[test]
    fn empty_base_is_rejected() {
        assert!(ai_endpoint_candidates("   ").is_err());
    }

    #[test]
    fn models_candidates() {
        let root = models_endpoint_candidates("https://sub2api.example.invalid").unwrap();
        assert_eq!(root[0], "https://sub2api.example.invalid/v1/models");
        assert_eq!(root[1], "https://sub2api.example.invalid/models");

        let v1 = models_endpoint_candidates("https://example.invalid/v1").unwrap();
        assert_eq!(v1, vec!["https://example.invalid/v1/models"]);

        let full = models_endpoint_candidates("https://x.invalid/v1/chat/completions").unwrap();
        assert_eq!(full, vec!["https://x.invalid/v1/models"]);

        let other = models_endpoint_candidates("https://z.invalid/api/paas/v4").unwrap();
        assert_eq!(other[0], "https://z.invalid/api/paas/v4/models");
    }

    #[test]
    fn chat_payload_carries_json_mode_first() {
        let messages = vec![json!({"role": "user", "content": "ping"})];
        let (plain, with_format) = build_payloads(AiProtocol::Chat, "m", &messages, Some(8), 0.7);
        assert!(with_format.get("response_format").is_some());
        assert!(plain.get("response_format").is_none());
        assert_eq!(plain["max_tokens"], json!(8));
    }

    #[test]
    fn responses_payload_moves_system_to_instructions() {
        let messages = vec![
            json!({"role": "system", "content": "sys prompt"}),
            json!({"role": "user", "content": "user prompt"}),
        ];
        let (plain, with_format) =
            build_payloads(AiProtocol::Responses, "m", &messages, Some(8), 0.7);
        assert!(plain.get("messages").is_none());
        assert_eq!(plain["instructions"], json!("sys prompt"));
        assert_eq!(plain["max_output_tokens"], json!(8));
        assert!(with_format.get("text").is_some());
        assert_eq!(plain["input"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn provider_error_message_is_extracted() {
        assert_eq!(
            ai_response_error("{\"error\":{\"message\":\"invalid model\"}}"),
            "invalid model"
        );
        assert_eq!(ai_response_error(""), "服务端未返回错误详情");
    }

    #[test]
    fn html_detection() {
        assert!(is_html_response("text/html; charset=utf-8", "<html>"));
        assert!(is_html_response("", "  <!DOCTYPE html>"));
        assert!(!is_html_response("application/json", "{}"));
    }
}
