//! 统一错误类型。
//!
//! 前端依赖 `code` 做分支（重新登录 / 重试 / 仅提示），不解析中文文案。
//! 序列化格式：`{ "code", "message", "retryable", "detail" }`。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// 尚未导入 session。
    AuthRequired,
    /// session 已过期或无效。
    AuthExpired,
    /// 导入的 session 格式/内容不可用。
    AuthInvalid,
    /// 校园接口返回业务失败（不可重试）。
    CampusRejected,
    /// 校园接口响应结构异常。
    CampusProtocol,
    /// 网络层错误（连接失败、DNS、TLS 等）。
    Network,
    /// 请求超时。
    Timeout,
    /// AI 服务端返回错误。
    AiUpstream,
    /// AI 请求超时。
    AiTimeout,
    /// AI 输出无法通过质量校验。
    AiInvalidOutput,
    /// 没有用户提供的素材，拒绝生成。
    AiNoMaterial,
    /// 未配置 AI。
    AiNotConfigured,
    /// 输入校验失败。
    Validation,
    /// 配置读写失败。
    Storage,
    /// 系统安全存储不可用。
    SecretUnavailable,
    /// 已有同类型任务在运行。
    TaskRunning,
    /// 任务不存在或已结束。
    TaskNotFound,
    /// 用户取消。
    Cancelled,
    /// 功能因合规/授权原因被阻止。
    Blocked,
    /// 更新未配置（公钥或地址缺失）。
    UpdateNotConfigured,
    /// 更新流程失败。
    UpdateError,
    /// 内部错误（不应出现的状态）。
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AuthRequired => "AUTH_REQUIRED",
            Self::AuthExpired => "AUTH_EXPIRED",
            Self::AuthInvalid => "AUTH_INVALID",
            Self::CampusRejected => "CAMPUS_REJECTED",
            Self::CampusProtocol => "CAMPUS_PROTOCOL",
            Self::Network => "NETWORK",
            Self::Timeout => "TIMEOUT",
            Self::AiUpstream => "AI_UPSTREAM",
            Self::AiTimeout => "AI_TIMEOUT",
            Self::AiInvalidOutput => "AI_INVALID_OUTPUT",
            Self::AiNoMaterial => "AI_NO_MATERIAL",
            Self::AiNotConfigured => "AI_NOT_CONFIGURED",
            Self::Validation => "VALIDATION",
            Self::Storage => "STORAGE",
            Self::SecretUnavailable => "SECRET_UNAVAILABLE",
            Self::TaskRunning => "TASK_RUNNING",
            Self::TaskNotFound => "TASK_NOT_FOUND",
            Self::Cancelled => "CANCELLED",
            Self::Blocked => "BLOCKED",
            Self::UpdateNotConfigured => "UPDATE_NOT_CONFIGURED",
            Self::UpdateError => "UPDATE_ERROR",
            Self::Internal => "INTERNAL",
        }
    }

    /// 该错误是否值得自动重试（网络抖动、上游 5xx/429）。
    pub fn default_retryable(self) -> bool {
        matches!(self, Self::Network | Self::Timeout | Self::AiUpstream)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, thiserror::Error)]
#[error("{message}")]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: code.default_retryable(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        if !detail.trim().is_empty() {
            self.detail = Some(preview(&detail, 400));
        }
        self
    }

    pub fn with_retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn auth_required() -> Self {
        Self::new(
            ErrorCode::AuthRequired,
            "尚未导入校园 session，请先完成登录",
        )
    }

    pub fn auth_expired() -> Self {
        Self::new(ErrorCode::AuthExpired, "登录已过期，请重新导入 session")
    }

    pub fn campus(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::CampusRejected, message)
    }

    pub fn campus_protocol(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::CampusProtocol, message)
    }

    pub fn validation(field: &str, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Validation, message).with_detail(format!("字段：{}", field))
    }

    pub fn storage(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Storage, message)
    }

    pub fn secret(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::SecretUnavailable, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    pub fn cancelled() -> Self {
        Self::new(ErrorCode::Cancelled, "任务已取消")
    }

    pub fn blocked(feature: &str, reason: impl Into<String>) -> Self {
        Self::new(
            ErrorCode::Blocked,
            format!("{}已被阻止：{}", feature, reason.into()),
        )
    }

    pub fn ai(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(code, message)
    }

    pub fn is_retryable(&self) -> bool {
        self.retryable
    }

    /// 校园 HTTP 状态 → 错误分类。
    pub fn from_campus_status(status: u16, label: &str, body: &str) -> Self {
        match status {
            401 | 403 => Self::auth_expired(),
            404 => Self::new(
                ErrorCode::CampusProtocol,
                format!("{} 接口不存在（HTTP 404）", label),
            ),
            408 | 425 | 429 | 500..=599 => Self::new(
                ErrorCode::Network,
                format!("{} 服务暂时不可用（HTTP {}）", label, status),
            )
            .with_retryable(true)
            .with_detail(body),
            _ => Self::new(
                ErrorCode::CampusProtocol,
                format!("{} HTTP {}：{}", label, status, preview(body, 180)),
            ),
        }
    }

    /// AI HTTP 状态 → 错误分类。429/5xx 视为可重试。
    pub fn from_ai_status(status: u16, detail: &str) -> Self {
        let retryable = status == 429 || (500..=599).contains(&status);
        Self::new(
            ErrorCode::AiUpstream,
            format!("AI 服务返回 HTTP {}：{}", status, preview(detail, 220)),
        )
        .with_retryable(retryable)
    }
}

impl From<reqwest::Error> for AppError {
    fn from(err: reqwest::Error) -> Self {
        let detail = preview(&err.to_string(), 240);
        if err.is_timeout() {
            return Self::new(ErrorCode::Timeout, "请求超时，请检查网络或稍后重试")
                .with_detail(detail)
                .with_retryable(true);
        }
        if err.is_connect() {
            return Self::new(ErrorCode::Network, "无法连接服务器，请检查网络、代理或 VPN")
                .with_detail(detail)
                .with_retryable(true);
        }
        if err.is_status() {
            let status = err.status().map(|s| s.as_u16()).unwrap_or(0);
            if status == 401 || status == 403 {
                return Self::auth_expired().with_detail(detail);
            }
        }
        Self::new(ErrorCode::Network, "网络请求失败")
            .with_detail(detail)
            .with_retryable(true)
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self::new(ErrorCode::Storage, format!("文件读写失败：{}", err))
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        Self::new(ErrorCode::Storage, format!("JSON 解析失败：{}", err))
    }
}

pub type AppResult<T> = Result<T, AppError>;

/// 读取响应体并施加大小上限，避免异常端点返回超大响应耗尽内存。
pub async fn read_body_limited(
    mut response: reqwest::Response,
    max_bytes: usize,
    code: ErrorCode,
    label: &str,
) -> AppResult<String> {
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if buf.len() + chunk.len() > max_bytes {
            return Err(AppError::new(
                code,
                format!("{}响应过大（超过 {} 字节），已中止读取", label, max_bytes),
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// 与旧版 `_preview_text` 一致：压缩空白并按字符截断。
pub fn preview(text: &str, limit: usize) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = collapsed.chars().collect();
    if chars.len() > limit {
        format!("{}...", chars[..limit].iter().collect::<String>())
    } else {
        collapsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_coded_shape() {
        let err = AppError::validation("start", "开始日期不能晚于结束日期");
        let value = serde_json::to_value(&err).unwrap();
        assert_eq!(value["code"], "VALIDATION");
        assert_eq!(value["retryable"], false);
        assert!(value["detail"].as_str().unwrap().contains("start"));
    }

    #[test]
    fn network_errors_are_retryable() {
        let err = AppError::from_campus_status(503, "接口", "");
        assert_eq!(err.code, ErrorCode::Network);
        assert!(err.is_retryable());

        let rejected = AppError::campus("当天已填写");
        assert!(!rejected.is_retryable());
    }

    #[test]
    fn auth_status_maps_to_expired() {
        let err = AppError::from_campus_status(401, "接口", "");
        assert_eq!(err.code, ErrorCode::AuthExpired);
        assert!(!err.is_retryable());
    }

    #[test]
    fn ai_rate_limit_is_retryable() {
        let err = AppError::from_ai_status(429, "slow down");
        assert!(err.is_retryable());
        let err = AppError::from_ai_status(400, "bad model");
        assert!(!err.is_retryable());
    }

    #[test]
    fn preview_handles_multibyte_without_panicking() {
        let chinese = "一".repeat(300);
        let out = preview(&chinese, 10);
        assert_eq!(out.chars().count(), 13);
    }

    #[test]
    fn preview_collapses_whitespace() {
        assert_eq!(preview("a\nb\tc", 10), "a b c");
    }
}
