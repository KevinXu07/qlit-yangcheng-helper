//! session 有效性检测 — `python/session_utils.py` 的移植。
//!
//! 判定逻辑（探活养成教育 SSO 页面，不跟随重定向，并确认页面返回短 JWT）：
//! - 3xx 且 Location 含 login/oauth2/zaixiaosheng 关键字 → 已过期
//! - 401/403 → 已过期
//! - 200 但 body 前 2000 字符含 "call 110" 桩响应 → 已过期
//! - 200 但 SSO 页面没有返回 Authorization 短 JWT → 已过期
//! - 只有返回可用的 Authorization 短 JWT 才判定为有效

use regex::Regex;
use reqwest::Client;
use std::sync::OnceLock;

use crate::error::{read_body_limited, AppError, AppResult, ErrorCode};

pub const PROBE_URL: &str = "https://pass.qlit.edu.cn/student/mobile/sso_pt_yangchengjy/index.jsp";

/// 与旧版 session_utils.UA 一致（微信移动版 UA）。
pub const PROBE_UA: &str = "Mozilla/5.0 (Linux; Android 16; RMX5010 Build/BP2A.250605.015; wv) \
AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/146.0.7680.177 \
Mobile Safari/537.36 XWEB/1460055 MMWEBSDK/20260201 MicroMessenger/8.0.69.3040 \
WeChat/arm64 Language/zh_CN";

const EXPIRED_URL_KEYWORDS: [&str; 4] =
    ["login", "oauth2/authorize", "zaixiaosheng.htm", "110.baidu"];

fn short_jwt_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"setItem\(\s*["']Authorization["']\s*,\s*["']eyJ[^"']+["']\s*\)"#)
            .expect("short jwt regex")
    })
}

/// 纯函数形式的探活响应判定 —— 移植 `classify_session_response`，不接触网络。
pub fn classify_session_response(
    status_code: u16,
    location: &str,
    final_url: &str,
    body: &str,
) -> (bool, String) {
    let urls = [location.to_lowercase(), final_url.to_lowercase()];
    let redirected = urls.iter().any(|url| {
        EXPIRED_URL_KEYWORDS
            .iter()
            .any(|kw| url.contains(&kw.to_lowercase()))
    });
    if redirected {
        return (false, "已过期（重定向到登录页）".into());
    }
    if status_code == 401 || status_code == 403 {
        return (false, format!("已过期（HTTP {}）", status_code));
    }

    // 服务器对无效/过期 session 有时返回 200 + "call 110" 的桩响应。
    let body_head: String = body.chars().take(2000).collect::<String>().to_lowercase();
    if body_head.contains("call 110") {
        return (false, "已过期（服务器返回 call 110）".into());
    }

    // SSO 页即使 HTTP 200，也只有真正生成短 JWT 才代表 student session
    // 通过了平台鉴权。登录页、错误页或空壳页都不能再当成有效 session。
    if status_code == 200 && !short_jwt_pattern().is_match(body) {
        return (false, "已过期（SSO 未返回 Authorization）".into());
    }

    if status_code >= 400 {
        return (false, format!("无法验证（HTTP {}）", status_code));
    }
    (true, "有效".into())
}

/// 构造校园请求客户端：默认校验证书；不覆盖系统/环境代理设置。
pub fn campus_client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .use_rustls_tls()
        .timeout(std::time::Duration::from_secs(20))
        .connect_timeout(std::time::Duration::from_secs(10))
}

fn build_shared(builder: reqwest::ClientBuilder) -> AppResult<Client> {
    builder.build().map_err(|err| {
        AppError::new(
            ErrorCode::Internal,
            format!("HTTP 客户端初始化失败：{}", err),
        )
    })
}

/// 复用的校园客户端（连接池）。
pub fn shared_client() -> AppResult<Client> {
    static CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = build_shared(campus_client_builder())?;
    let _ = CLIENT.set(client.clone());
    Ok(client)
}

/// 探活专用：不跟随重定向。
pub fn probe_client() -> AppResult<Client> {
    static CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = build_shared(campus_client_builder().redirect(reqwest::redirect::Policy::none()))?;
    let _ = CLIENT.set(client.clone());
    Ok(client)
}

/// 检测 session 是否有效。网络失败返回 Err，session 无效返回 Ok((false, 原因))。
pub async fn check_session(jsessionid: &str) -> AppResult<(bool, String)> {
    if jsessionid.trim().is_empty() {
        return Ok((false, "无 session".into()));
    }
    let client = probe_client()?;

    let response = client
        .get(PROBE_URL)
        .header("User-Agent", PROBE_UA)
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .header("Accept-Language", "zh-CN,zh;q=0.9")
        .header("Cookie", format!("JSESSIONID={}", jsessionid))
        .send()
        .await?;

    let status = response.status().as_u16();
    let location = response
        .headers()
        .get("Location")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let final_url = response.url().to_string();
    let body = read_body_limited(
        response,
        5 * 1024 * 1024,
        ErrorCode::CampusProtocol,
        "SSO 探活页面",
    )
    .await?;

    Ok(classify_session_response(
        status, &location, &final_url, &body,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_redirect_is_expired_case_insensitively() {
        let (valid, detail) = classify_session_response(
            302,
            "https://example.invalid/OAUTH2/AUTHORIZE?next=student",
            "",
            "",
        );
        assert!(!valid);
        assert!(detail.contains("登录页"));
    }

    #[test]
    fn unauthorized_status_is_expired() {
        assert_eq!(
            classify_session_response(401, "", "", ""),
            (false, "已过期（HTTP 401）".to_string())
        );
        assert_eq!(
            classify_session_response(403, "", "", ""),
            (false, "已过期（HTTP 403）".to_string())
        );
    }

    #[test]
    fn call_110_stub_is_expired() {
        let (valid, detail) =
            classify_session_response(200, "", "", "<script>window.location='call 110'</script>");
        assert!(!valid);
        assert!(detail.contains("call 110"));
    }

    #[test]
    fn normal_business_response_is_valid() {
        let (valid, detail) = classify_session_response(
            200,
            "",
            PROBE_URL,
            r#"setItem("Authorization", "eyJunit-test-token");"#,
        );
        assert!(valid);
        assert_eq!(detail, "有效");
    }

    #[test]
    fn single_quoted_jwt_is_valid() {
        let (valid, _) = classify_session_response(
            200,
            "",
            PROBE_URL,
            "setItem( 'Authorization' , 'eyJabc.def.ghi' )",
        );
        assert!(valid);
    }

    #[test]
    fn http_200_without_sso_authorization_is_expired() {
        let (valid, detail) = classify_session_response(
            200,
            "",
            PROBE_URL,
            "<html><title>登录</title><form>请登录</form></html>",
        );
        assert!(!valid);
        assert!(detail.contains("SSO"));
    }

    #[test]
    fn server_error_is_unverifiable() {
        let (valid, detail) = classify_session_response(500, "", "", "err");
        assert!(!valid);
        assert!(detail.contains("500"));
    }

    #[test]
    fn zaixiaosheng_redirect_is_expired() {
        let (valid, _) = classify_session_response(
            302,
            "https://pass.qlit.edu.cn/weChat/wxMobile/zaixiaosheng.htm",
            "",
            "",
        );
        assert!(!valid);
    }
}
