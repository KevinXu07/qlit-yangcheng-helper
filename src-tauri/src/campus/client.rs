//! 养成教育客户端 — `python/yangcheng_auto.py` 中 `YangchengClient` 的移植。
//!
//! 鉴权链：
//!   student JSESSIONID
//!     → SSO 页面提取短 JWT（页面内 setItem("Authorization", "eyJ...")）
//!     → lk=15461423 短 JWT 换长 JWT + 养成域 JSESSIONID（Set-Cookie）
//!     → SSOServerHelper.do?FUNNAME=getAccess 取 Bearer access
//!     → 业务接口 POST RemoteAnswer.do?lk=...
//!
//! 签名：md5(拼接参数 + "md5")，与旧版 `sign()` 完全一致。
//! 业务协议（lk 常量、字段名）不得擅自修改。

use chrono::Local;
use regex::Regex;
use reqwest::Client;
use serde_json::{json, Value};
use std::sync::OnceLock;

use crate::campus::session::shared_client;
use crate::dto::CampusRecord;
use crate::error::{preview, read_body_limited, AppError, AppResult, ErrorCode};

/// 校园响应体上限（SSO 页面 + 记录列表都有余量）。
const MAX_BODY_BYTES: usize = 5 * 1024 * 1024;

pub const BASE: &str = "https://pass.qlit.edu.cn";

/// 旧版 yangcheng_auto.UA（Mac 微信 UA），两个平台共用。
pub const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
NetType/WIFI MicroMessenger/7.0.20.1781(0x6700143B) MacWechat/3.8.7";

pub mod lk {
    pub const REFRESH: &str = "15461423";
    pub const STU: &str = "73289327";
    #[allow(dead_code)]
    pub const HIDE: &str = "46460068";
    pub const TERM: &str = "36335074";
    #[allow(dead_code)]
    pub const TERM_DATE: &str = "18059799";
    pub const ZB: &str = "07605502";
    pub const RECORDS: &str = "99877259";
    pub const SUBMIT: &str = "01321027";
    #[allow(dead_code)]
    pub const RECORD_DETAIL: &str = "68991300";
    pub const UPDATE: &str = "03180205";
}

/// `%Y-%m-%d %H:%M:%S` 本地时间，对齐旧版 `now_str()`。
pub fn now_str() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// md5(concat(parts) + "md5")，对齐旧版 `sign(*parts)`。
pub fn sign(parts: &[&str]) -> String {
    let mut input = parts.concat();
    input.push_str("md5");
    use md5::{Digest, Md5};
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

fn jwt_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // 与 session.rs 探活正则保持一致（引号/空格容忍、捕获组 1 为 JWT），
    // 避免探活判定有效而登录时取不到短 JWT 又反过来清凭据。
    RE.get_or_init(|| {
        Regex::new(r#"setItem\(\s*["']Authorization["']\s*,\s*["'](eyJ[^"']+)["']\s*\)"#)
            .expect("jwt regex")
    })
}

/// 服务端把业务数据 JSON 序列化后塞进 message 字段；对应旧版 `_resolve`。
fn resolve_message(resp: &Value, label: &str) -> AppResult<Value> {
    if !resp.is_object() {
        return Err(AppError::campus_protocol(format!(
            "{}响应格式异常：{}",
            label,
            preview(&resp.to_string(), 180)
        )));
    }
    let success_false = resp.get("success").and_then(Value::as_bool) == Some(false)
        || resp.get("success").and_then(Value::as_str) == Some("false");
    let message = resp.get("message").cloned().unwrap_or(Value::Null);
    let message_str = match &message {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    if success_false && !message_str.is_empty() {
        return Err(AppError::campus(format!(
            "{}接口返回失败：{}",
            label,
            preview(&message_str, 180)
        ))
        .with_detail(format!("lk 响应：{}", preview(&resp.to_string(), 300))));
    }
    if let Value::String(s) = &message {
        if let Ok(parsed) = serde_json::from_str::<Value>(s) {
            return Ok(parsed);
        }
    }
    Ok(message)
}

pub struct YangchengClient {
    student_jsession: String,
    http: Client,
    base: String,
    jwt_short: String,
    jwt_long: String,
    access: String,
    ycj_jsession: String,
    pub xn: String,
    pub xn_name: String,
    pub student: Value,
    pub categories: Vec<String>,
}

impl YangchengClient {
    pub fn new(student_jsession: &str) -> AppResult<Self> {
        Self::with_base(student_jsession, BASE)
    }

    /// 指定 base 便于 mock server 集成测试；业务代码应使用 [`Self::new`]。
    pub fn with_base(student_jsession: &str, base: &str) -> AppResult<Self> {
        // 共享连接池；User-Agent 在每次请求中显式设置。
        let http = shared_client()?;
        Ok(Self {
            student_jsession: student_jsession.to_string(),
            http,
            base: base.trim_end_matches('/').to_string(),
            jwt_short: String::new(),
            jwt_long: String::new(),
            access: String::new(),
            ycj_jsession: String::new(),
            xn: String::new(),
            xn_name: String::new(),
            student: Value::Null,
            categories: vec![],
        })
    }

    pub fn student_name(&self) -> String {
        self.student
            .get("XM")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    }

    async fn parse_json_response(response: reqwest::Response, label: &str) -> AppResult<Value> {
        let status = response.status().as_u16();
        let body =
            read_body_limited(response, MAX_BODY_BYTES, ErrorCode::CampusProtocol, label).await?;
        if !(200..300).contains(&status) {
            return Err(AppError::from_campus_status(status, label, &body));
        }
        serde_json::from_str(&body).map_err(|_| {
            AppError::campus_protocol(format!("{}返回非 JSON：{}", label, preview(&body, 180)))
        })
    }

    async fn post_lk(&self, lk_code: &str, body: &Value) -> AppResult<Value> {
        let url = format!(
            "{}/yangchengjiaoyu/RemoteAnswer.do?lk={}",
            self.base, lk_code
        );
        let response = self
            .http
            .post(&url)
            .header("User-Agent", UA)
            .header("Authorization", &self.jwt_long)
            .header("Access", &self.access)
            .header("Content-Type", "application/json")
            .header(
                "Cookie",
                format!("JSESSIONID={}; HHMM=18", self.ycj_jsession),
            )
            .header("Origin", &self.base)
            .json(body)
            .send()
            .await?;
        Self::parse_json_response(response, &format!("接口 lk={}", lk_code)).await
    }

    /// 完整鉴权链。session 失效返回 AUTH_EXPIRED。
    pub async fn auth(&mut self) -> AppResult<()> {
        // 1. SSO 页面 → 短 JWT
        let response = self
            .http
            .get(format!(
                "{}/student/mobile/sso_pt_yangchengjy/index.jsp",
                self.base
            ))
            .header("User-Agent", UA)
            .header("Cookie", format!("JSESSIONID={}", self.student_jsession))
            .send()
            .await?;
        let status = response.status().as_u16();
        let body = read_body_limited(
            response,
            MAX_BODY_BYTES,
            ErrorCode::CampusProtocol,
            "SSO 页面",
        )
        .await?;
        if !(200..300).contains(&status) {
            return Err(AppError::from_campus_status(status, "SSO 页面", &body));
        }
        let caps = jwt_pattern().captures(&body).ok_or_else(|| {
            AppError::auth_expired()
                .with_detail(format!("SSO 未返回短 JWT：{}", preview(&body, 200)))
        })?;
        self.jwt_short = caps
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();

        // 2. 短 JWT 换长 JWT + 养成域 JSESSIONID
        let response = self
            .http
            .get(format!(
                "{}/yangchengjiaoyu/RemoteAnswer.do?lk={}",
                self.base,
                lk::REFRESH
            ))
            .header("User-Agent", UA)
            .header("Authorization", &self.jwt_short)
            .header("Cookie", "HHMM=18")
            .send()
            .await?;

        let mut ycj = String::new();
        for value in response.headers().get_all(reqwest::header::SET_COOKIE) {
            if let Ok(text) = value.to_str() {
                for part in text.split(';') {
                    let part = part.trim();
                    if let Some(rest) = part.strip_prefix("JSESSIONID=") {
                        if !rest.is_empty() {
                            ycj = rest.to_string();
                        }
                    }
                }
            }
        }

        let payload = Self::parse_json_response(response, "长 JWT 获取").await?;
        let long = payload
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !long.starts_with("eyJ") {
            return Err(AppError::auth_expired().with_detail(format!(
                "长 JWT 获取失败：{}",
                preview(&payload.to_string(), 200)
            )));
        }
        self.jwt_long = long;
        if ycj.is_empty() {
            return Err(AppError::campus_protocol(
                "长 JWT 获取成功，但响应未返回养成教育 JSESSIONID",
            ));
        }
        self.ycj_jsession = ycj;

        // 3. 获取 access（Bearer）
        let response = self
            .http
            .get(format!(
                "{}/yangchengjiaoyu/SSOServerHelper.do?FUNNAME=getAccess",
                self.base
            ))
            .header("User-Agent", UA)
            .header("Authorization", &self.jwt_short)
            .header(
                "Cookie",
                format!("JSESSIONID={}; HHMM=18", self.ycj_jsession),
            )
            .send()
            .await?;
        let payload = Self::parse_json_response(response, "Access 获取").await?;
        let access = payload
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !access.starts_with("Bearer") {
            return Err(AppError::campus_protocol(format!(
                "access 获取失败：{}",
                preview(&access, 80)
            )));
        }
        self.access = access;
        Ok(())
    }

    pub async fn load_student(&mut self) -> AppResult<()> {
        let now = now_str();
        let a = sign(&[&now]);
        let resp = self.post_lk(lk::STU, &json!({"A": a})).await?;
        let student = resolve_message(&resp, "学生信息")?;
        if !student.is_object() {
            return Err(AppError::campus_protocol(format!(
                "学生信息格式异常：{}",
                preview(&student.to_string(), 180)
            )));
        }
        self.student = student;
        Ok(())
    }

    pub async fn load_terms(&mut self) -> AppResult<()> {
        let now = now_str();
        let a = sign(&[&now]);
        let resp = self.post_lk(lk::TERM, &json!({"A": a})).await?;
        let terms = resolve_message(&resp, "学期列表")?;
        let list = terms.as_array().ok_or_else(|| {
            AppError::campus_protocol(format!(
                "学期列表格式异常：{}",
                preview(&terms.to_string(), 180)
            ))
        })?;
        let Some(current) = list
            .iter()
            .find(|t| t.get("ISDQ").and_then(Value::as_str) == Some("T"))
            .or_else(|| list.first())
        else {
            return Err(AppError::campus("没有可用的学期"));
        };
        self.xn = value_string(current.get("ID"));
        self.xn_name = value_string(current.get("NAME"));
        if self.xn.is_empty() {
            return Err(AppError::campus_protocol("当前学期缺少 ID"));
        }
        Ok(())
    }

    pub async fn load_categories(&mut self) -> AppResult<()> {
        let now = now_str();
        let a = sign(&[&self.xn, &now]);
        let resp = self
            .post_lk(lk::ZB, &json!({"XNXQID": self.xn, "A": a}))
            .await?;
        let categories = resolve_message(&resp, "好习惯类别")?;
        let list = categories.as_array().ok_or_else(|| {
            AppError::campus_protocol(format!(
                "好习惯类别格式异常：{}",
                preview(&categories.to_string(), 180)
            ))
        })?;
        let cleaned: Vec<String> = list
            .iter()
            .map(|value| value_string(Some(value)))
            .filter(|c| !c.is_empty())
            .collect();
        if cleaned.is_empty() {
            return Err(AppError::campus(
                "官方接口未返回好习惯类别，已中断。请稍后重试或重新导入 session。",
            ));
        }
        self.categories = cleaned;
        Ok(())
    }

    async fn fetch_records(&self) -> AppResult<Vec<Value>> {
        let now = now_str();
        let a = sign(&[&self.xn, &now]);
        let resp = self
            .post_lk(lk::RECORDS, &json!({"XNXQID": self.xn, "A": a}))
            .await?;
        let records = resolve_message(&resp, "已填记录")?;
        records.as_array().cloned().ok_or_else(|| {
            AppError::campus_protocol(format!(
                "已填记录格式异常：{}",
                preview(&records.to_string(), 180)
            ))
        })
    }

    /// 完整记录列表（已解析为强类型）。
    pub async fn get_records(&self) -> AppResult<Vec<CampusRecord>> {
        let values = self.fetch_records().await?;
        Ok(values.iter().filter_map(parse_record).collect())
    }

    /// 记录详情（列表不带正文时补语感参考用）。签名 sign(record_id, now)。
    pub async fn get_record_detail(&self, record_id: &str) -> AppResult<Value> {
        let now = now_str();
        let a = sign(&[record_id, &now]);
        let resp = self
            .post_lk(lk::RECORD_DETAIL, &json!({"ID": record_id, "A": a}))
            .await?;
        let detail = resolve_message(&resp, "记录详情")?;
        if !detail.is_object() {
            return Err(AppError::campus_protocol(format!(
                "记录详情格式异常：{}",
                preview(&detail.to_string(), 180)
            )));
        }
        Ok(detail)
    }

    /// 提交成功返回 (true, "")；服务端拒绝返回 (false, 原因)。
    pub async fn submit(
        &self,
        rq: &str,
        hxg: &str,
        xwjl: &str,
        zjfs: &str,
    ) -> AppResult<(bool, String)> {
        let now = now_str();
        let a = sign(&[&self.xn, &now]);
        let info = json!({
            "XNXQID": self.xn,
            "RQ": rq,
            "HXG": hxg,
            "XWJL": xwjl,
            "ZJFS": zjfs,
        });
        let resp = self
            .post_lk(lk::SUBMIT, &json!({"INFO": info, "A": a, "z": self.xn}))
            .await?;
        Ok(evaluate_submit_response(&resp))
    }

    pub async fn update_record(
        &self,
        record_id: &str,
        rq: &str,
        hxg: &str,
        xwjl: &str,
        zjfs: &str,
    ) -> AppResult<(bool, String)> {
        let now = now_str();
        let a = sign(&[&self.xn, &now]);
        let info = json!({
            "ID": record_id,
            "XNXQID": self.xn,
            "RQ": rq,
            "HXG": hxg,
            "XWJL": xwjl,
            "ZJFS": zjfs,
        });
        let resp = self
            .post_lk(lk::UPDATE, &json!({"INFO": info, "A": a, "z": self.xn}))
            .await?;
        Ok(evaluate_submit_response(&resp))
    }
}

/// 提交/更新响应判定：success 为 true/"true" 即成功，否则提取 message/remark。
fn evaluate_submit_response(resp: &Value) -> (bool, String) {
    let success = resp.get("success").and_then(Value::as_bool) == Some(true)
        || resp.get("success").and_then(Value::as_str) == Some("true");
    if success {
        return (true, String::new());
    }
    let reason = resp
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| resp.get("remark").and_then(Value::as_str))
        .map(|s| preview(s, 180))
        .unwrap_or_else(|| preview(&resp.to_string(), 180));
    (false, reason)
}

fn value_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string().trim().to_string(),
    }
}

/// 把服务端记录对象解析为强类型；缺少日期或 ID 的记录被跳过。
pub fn parse_record(value: &Value) -> Option<CampusRecord> {
    let rq = value_string(value.get("RQ"));
    // 按字符（而非字节）取前 10 位，避免服务端返回多字节字符时在非边界处切片 panic。
    let date: String = rq.chars().take(10).collect();
    if date.chars().count() != 10 || !date.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return None;
    }
    Some(CampusRecord {
        id: value_string(value.get("ID")),
        rq: date,
        category: value_string(value.get("HXG")),
        xwjl: value_string(value.get("XWJL")),
        zjfs: value_string(value.get("ZJFS")),
    })
}

/// 业务拒绝原因是否等价于“已存在/重复提交”。用于把重复提交标记为跳过而非失败。
pub fn looks_like_duplicate(reason: &str) -> bool {
    let normalized = reason.replace(' ', "");
    ["已填写", "已存在", "重复", "当天已", "已经填写"]
        .iter()
        .any(|token| normalized.contains(token))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_matches_legacy_scheme() {
        // Python: hashlib.md5(b"md5md5").hexdigest()
        assert_eq!(sign(&["md5"]), "3062e1e11c64939824f4f249890f7157");
        assert_eq!(sign(&["ab", "cd"]), sign(&["abcd"]));
        assert_ne!(sign(&["xn", "now"]), sign(&["now"]));
        let digest = sign(&["2026-01-02 03:04:05"]);
        assert_eq!(digest.len(), 32);
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn evaluate_submit_success_variants() {
        assert_eq!(
            evaluate_submit_response(&json!({"success": true})),
            (true, String::new())
        );
        assert_eq!(
            evaluate_submit_response(&json!({"success": "true"})),
            (true, String::new())
        );
    }

    #[test]
    fn evaluate_submit_failure_extracts_message() {
        let (ok, reason) =
            evaluate_submit_response(&json!({"success": false, "message": "当天已填写"}));
        assert!(!ok);
        assert_eq!(reason, "当天已填写");
        let (ok, reason) =
            evaluate_submit_response(&json!({"success": false, "remark": "重复提交"}));
        assert!(!ok);
        assert_eq!(reason, "重复提交");
    }

    #[test]
    fn resolve_message_reparses_json_payload() {
        let resp = json!({"success": true, "message": "[{\"ID\":\"1\"}]"});
        let resolved = resolve_message(&resp, "测试").unwrap();
        assert!(resolved.is_array());
    }

    #[test]
    fn resolve_message_rejects_failure_with_coded_error() {
        let resp = json!({"success": false, "message": "鉴权过期"});
        let err = resolve_message(&resp, "测试").unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::CampusRejected);
        assert!(err.to_string().contains("鉴权过期"));
    }

    #[test]
    fn parse_record_truncates_date_and_skips_invalid() {
        let record = parse_record(&json!({
            "ID": "42",
            "RQ": "2026-06-01 00:00:00",
            "HXG": "爱党爱国",
            "XWJL": "记录",
            "ZJFS": "反思",
        }))
        .unwrap();
        assert_eq!(record.id, "42");
        assert_eq!(record.rq, "2026-06-01");
        assert!(parse_record(&json!({"ID": "1"})).is_none());
    }

    #[test]
    fn parse_record_never_panics_on_multibyte_rq() {
        // 每个汉字占 3 字节；旧实现 rq[..10] 会在字符边界内切片并 panic。
        assert!(parse_record(&json!({"ID": "1", "RQ": "一二三四五六七八"})).is_none());
        assert!(parse_record(&json!({"ID": "1", "RQ": "2026/06/01 00:00"})).is_none());
    }

    #[test]
    fn duplicate_reason_detection() {
        assert!(looks_like_duplicate("当天已填写"));
        assert!(looks_like_duplicate("请勿重复提交"));
        assert!(!looks_like_duplicate("服务器忙"));
    }
}
