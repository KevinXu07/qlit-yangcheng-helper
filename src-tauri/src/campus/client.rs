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

use crate::campus::growth;
use crate::campus::session::shared_client;
use crate::dto::{
    CampusRecord, GrowthActivity, GrowthActivityInput, GrowthPlan, GrowthScoreDetail,
    GrowthScoreRecord, GrowthUploadedImage,
};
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
    // 养成教育线上模块（制定计划 / 养成活动 / 学生自评 / 养成成绩）
    pub const PLAN_LIST: &str = "65160245";
    pub const PLAN_CREATE: &str = "08667586";
    pub const ACTIVITY_LIST: &str = "90538554";
    pub const ACTIVITY_CREATE: &str = "01737731";
    pub const SELF_EVAL_SUBMIT: &str = "79654066";
    pub const SCORE_LIST: &str = "55672714";
    pub const SCORE_DETAIL: &str = "03520278";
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
    /// 服务端是否明确标记了当前学期（ISDQ=="T"）；false 表示退回了列表第一项。
    pub xn_is_current: bool,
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
            xn_is_current: false,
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
        let flagged = list
            .iter()
            .find(|t| t.get("ISDQ").and_then(Value::as_str) == Some("T"));
        // 未标记当前学期时读数据退回第一项；写入由调用方按 xn_is_current 拦截。
        let Some(current) = flagged.or_else(|| list.first()) else {
            return Err(AppError::campus("没有可用的学期"));
        };
        self.xn_is_current = flagged.is_some();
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

    // ──────────────────────── 养成教育线上模块 ────────────────────────

    /// 列表类接口签名：`sign(now)`。
    fn list_signature(&self) -> String {
        let now = now_str();
        sign(&[&now])
    }

    /// 写入类接口签名：`sign(当前学期, now)`。
    fn write_signature(&self) -> String {
        let now = now_str();
        sign(&[&self.xn, &now])
    }

    fn ensure_submit_ok(resp: &Value, label: &str) -> AppResult<()> {
        let (ok, reason) = evaluate_submit_response(resp);
        if ok {
            Ok(())
        } else {
            Err(AppError::campus(format!("{}失败：{}", label, reason)))
        }
    }

    /// 制定计划列表（lk=65160245）。
    pub async fn growth_plans(&self) -> AppResult<Vec<GrowthPlan>> {
        let a = self.list_signature();
        let resp = self.post_lk(lk::PLAN_LIST, &json!({"A": a})).await?;
        let value = resolve_message(&resp, "计划记录")?;
        growth::parse_plans(&value)
    }

    /// 新增制定计划（lk=08667586）：CONTENT + A + XNXQID。
    pub async fn growth_create_plan(&self, content: &str) -> AppResult<()> {
        let content = growth::validate_plan_content(content)?;
        let a = self.write_signature();
        let resp = self
            .post_lk(
                lk::PLAN_CREATE,
                &json!({"CONTENT": content, "A": a, "XNXQID": self.xn}),
            )
            .await?;
        Self::ensure_submit_ok(&resp, "保存计划")
    }

    /// 养成活动记录列表（lk=90538554）。
    pub async fn growth_activities(&self) -> AppResult<Vec<GrowthActivity>> {
        let a = self.list_signature();
        let resp = self.post_lk(lk::ACTIVITY_LIST, &json!({"A": a})).await?;
        let value = resolve_message(&resp, "活动记录")?;
        growth::parse_activities(&value)
    }

    /// 新增养成活动（lk=01737731）：INFO{XNXQID,HDXQ,IMGS,ID} + A + z。
    pub async fn growth_create_activity(&self, input: &GrowthActivityInput) -> AppResult<()> {
        let id = growth::validate_activity_id(&input.activity_id)?;
        let (html, images) = growth::validate_activity_content(&input.content_html, &input.images)?;
        let a = self.write_signature();
        let info = json!({
            "XNXQID": self.xn,
            "HDXQ": html,
            "IMGS": images.join(","),
            "ID": id,
        });
        let resp = self
            .post_lk(
                lk::ACTIVITY_CREATE,
                &json!({"INFO": info, "A": a, "z": self.xn}),
            )
            .await?;
        Self::ensure_submit_ok(&resp, "保存活动")
    }

    /// 上传活动图片（multipart：XNXQID、ID、file）。返回 (服务器 URL, 文件名)。
    pub async fn growth_upload_activity_image(
        &self,
        activity_id: &str,
        file_name: &str,
        data_base64: &str,
    ) -> AppResult<GrowthUploadedImage> {
        let activity_id = growth::validate_activity_id(activity_id)?;
        let (safe_name, bytes, mime) =
            growth::prepare_image_upload(&activity_id, file_name, data_base64)?;
        let boundary = format!("----qlit{:016x}", rand::random::<u64>());
        let body = growth::build_image_multipart(
            &boundary,
            &self.xn,
            &activity_id,
            &safe_name,
            mime,
            &bytes,
        );
        let response = self
            .http
            .post(format!("{}/yangchengjiaoyu/uploadHuoDongImg", self.base))
            // 图片最大 10 MB，共享客户端的 20 秒总超时在校园上行带宽下不够用。
            .timeout(std::time::Duration::from_secs(120))
            .header("User-Agent", UA)
            .header("Authorization", &self.jwt_long)
            .header("Access", &self.access)
            .header(
                "Cookie",
                format!("JSESSIONID={}; HHMM=18", self.ycj_jsession),
            )
            .header("Origin", &self.base)
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={}", boundary),
            )
            .body(body)
            .send()
            .await?;
        let payload = Self::parse_json_response(response, "活动图片上传").await?;
        if !growth::truthy(payload.get("success")) {
            let msg = payload
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let reason = if msg.is_empty() {
                preview(&payload.to_string(), 180)
            } else {
                preview(&msg, 180)
            };
            return Err(AppError::campus(format!("图片上传失败：{}", reason)));
        }
        let path = payload
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if path.is_empty() {
            return Err(AppError::campus_protocol("活动图片上传未返回路径"));
        }
        let clean_path = path.split(['?', '#']).next().unwrap_or(&path);
        let name = clean_path.rsplit('/').next().unwrap_or("").to_string();
        if name.is_empty() {
            return Err(AppError::campus_protocol(format!(
                "活动图片上传返回路径异常：{}",
                preview(&path, 120)
            )));
        }
        let url = if path.starts_with("http://") || path.starts_with("https://") {
            path.clone()
        } else if path.starts_with('/') {
            format!("{}{}", self.base, path)
        } else {
            format!("{}/{}", self.base, path)
        };
        Ok(GrowthUploadedImage { url, name })
    }

    /// 学生自评成绩提交（lk=79654066）：SCORE + A + XNXQID。
    pub async fn growth_submit_self_eval(&self, score: &str) -> AppResult<()> {
        let score = growth::validate_self_eval_score(score)?;
        let a = self.write_signature();
        let resp = self
            .post_lk(
                lk::SELF_EVAL_SUBMIT,
                &json!({"SCORE": score, "A": a, "XNXQID": self.xn}),
            )
            .await?;
        Self::ensure_submit_ok(&resp, "保存自评成绩")
    }

    /// 养成成绩学期汇总列表（lk=55672714）。
    pub async fn growth_score_records(&self) -> AppResult<Vec<GrowthScoreRecord>> {
        let a = self.list_signature();
        let resp = self.post_lk(lk::SCORE_LIST, &json!({"A": a})).await?;
        let value = resolve_message(&resp, "养成成绩列表")?;
        growth::parse_score_records(&value)
    }

    /// 养成成绩明细（lk=03520278）：XNXQID + A（sign(term_id, now)）。
    pub async fn growth_score_detail(&self, term_id: &str) -> AppResult<GrowthScoreDetail> {
        let term_id = term_id.trim();
        if term_id.is_empty()
            || term_id.chars().count() > 128
            || !term_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(AppError::validation("term_id", "学期编号格式异常"));
        }
        let now = now_str();
        let a = sign(&[term_id, &now]);
        let resp = self
            .post_lk(lk::SCORE_DETAIL, &json!({"XNXQID": term_id, "A": a}))
            .await?;
        let value = resolve_message(&resp, "养成成绩明细")?;
        growth::parse_score_detail(&value, term_id)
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

/// 把记录详情响应解析为 `CampusRecord`：优先按列表结构解析，缺日期/类别时回退到详情字段。
pub fn parse_record_detail(record_id: &str, value: &Value) -> CampusRecord {
    let mut rec = parse_record(value).unwrap_or(CampusRecord {
        id: record_id.to_string(),
        rq: String::new(),
        category: String::new(),
        xwjl: String::new(),
        zjfs: String::new(),
    });
    if rec.id.is_empty() {
        rec.id = record_id.to_string();
    }
    if rec.rq.is_empty() {
        let rq = value_string(value.get("RQ"));
        let date: String = rq.chars().take(10).collect();
        if date.chars().count() == 10 && date.chars().all(|c| c.is_ascii_digit() || c == '-') {
            rec.rq = date;
        }
    }
    if rec.category.is_empty() {
        rec.category = value_string(value.get("HXG"));
    }
    if rec.xwjl.is_empty() {
        rec.xwjl = value_string(value.get("XWJL"));
    }
    if rec.zjfs.is_empty() {
        rec.zjfs = value_string(value.get("ZJFS"));
    }
    rec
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
    fn parse_record_detail_fills_missing_fields() {
        let full = parse_record_detail(
            "r1",
            &json!({"ID": "r1", "RQ": "2026-12-01 00:00:00", "HXG": "勤奋学习", "XWJL": "正文", "ZJFS": "反思"}),
        );
        assert_eq!(full.id, "r1");
        assert_eq!(full.rq, "2026-12-01");
        assert_eq!(full.category, "勤奋学习");
        assert_eq!(full.xwjl, "正文");

        // 详情缺 RQ 时仍保留 id 并读取正文
        let partial = parse_record_detail(
            "fallback-id",
            &json!({"XWJL": "只有正文", "ZJFS": "只有反思"}),
        );
        assert_eq!(partial.id, "fallback-id");
        assert_eq!(partial.rq, "");
        assert_eq!(partial.xwjl, "只有正文");
        assert_eq!(partial.zjfs, "只有反思");
    }

    #[test]
    fn duplicate_reason_detection() {
        assert!(looks_like_duplicate("当天已填写"));
        assert!(looks_like_duplicate("请勿重复提交"));
        assert!(!looks_like_duplicate("服务器忙"));
    }
}
