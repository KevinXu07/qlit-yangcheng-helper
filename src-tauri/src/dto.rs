use serde::{Deserialize, Serialize};

// ──────────────────────── 设置（非敏感） ────────────────────────

/// 非敏感应用设置。AI Key 与 session 永远不进入该结构。
/// 字段命名沿用旧版 settings.json 的 snake_case，便于迁移兼容。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme_mode: String, // light / dark / system
    pub ai_base: String,
    pub ai_model: String,
    pub ai_style: String,
    pub xwjl_min: u32,
    pub xwjl_max: u32,
    pub zjfs_min: u32,
    pub zjfs_max: u32,
    pub prompt_template: String,
    pub skip_weekend: bool,
    pub force_override: bool,
    pub confirm_each: bool,
    pub exclude_dates: String,
    pub interval: f64,
    pub retry: u32,
    pub category_mode: String, // rotate-all / fixed / rotate-subset
    pub category_text: String, // fixed 时为单个类别；subset 时逗号分隔
    pub remember_ai_key: bool,
    /// 自定义更新清单地址；空表示使用编译期配置。
    pub update_endpoint: String,
    // 济南版新增设置（工作台内容引擎用）
    pub persona: String,
    pub extra_rules: String,
    pub creativity: f64,
    pub batch_size: u32,
    pub workers: u32,
    pub sim_threshold: f64,
    pub auto_goto_studio: bool,
    pub reduce_motion: bool,
    pub ai_preset: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme_mode: "system".into(),
            ai_base: String::new(),
            ai_model: String::new(),
            ai_style: "正式".into(),
            xwjl_min: 120,
            xwjl_max: 220,
            zjfs_min: 80,
            zjfs_max: 160,
            prompt_template: String::new(),
            skip_weekend: true,
            force_override: false,
            confirm_each: true,
            exclude_dates: String::new(),
            interval: 2.0,
            retry: 2,
            category_mode: "rotate-all".into(),
            category_text: String::new(),
            remember_ai_key: true,
            update_endpoint: String::new(),
            persona: String::new(),
            extra_rules: String::new(),
            creativity: 0.5,
            batch_size: 4,
            workers: 2,
            sim_threshold: 0.34,
            auto_goto_studio: true,
            reduce_motion: false,
            ai_preset: "智谱 GLM".into(),
        }
    }
}

/// AI 运行时配置（含 key，只在进程内存里传递，绝不序列化到前端/磁盘）。
#[derive(Clone)]
pub struct AiConfig {
    pub base: String,
    pub key: String,
    pub model: String,
    pub style: String,
    pub xwjl_min: u32,
    pub xwjl_max: u32,
    pub zjfs_min: u32,
    pub zjfs_max: u32,
    pub prompt_template: String,
}

impl std::fmt::Debug for AiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiConfig")
            .field("base", &self.base)
            .field(
                "key",
                &format!("[REDACTED，{} 字符]", self.key.chars().count()),
            )
            .field("model", &self.model)
            .field("style", &self.style)
            .field("xwjl_min", &self.xwjl_min)
            .field("xwjl_max", &self.xwjl_max)
            .field("zjfs_min", &self.zjfs_min)
            .field("zjfs_max", &self.zjfs_max)
            .field("prompt_template_len", &self.prompt_template.chars().count())
            .finish()
    }
}

impl AiConfig {
    pub fn from_settings(settings: &AppSettings, key: &str) -> Self {
        Self {
            base: settings.ai_base.trim().to_string(),
            key: key.trim().to_string(),
            model: settings.ai_model.trim().to_string(),
            style: if settings.ai_style.trim().is_empty() {
                "正式".into()
            } else {
                settings.ai_style.trim().to_string()
            },
            xwjl_min: settings.xwjl_min,
            xwjl_max: settings.xwjl_max,
            zjfs_min: settings.zjfs_min,
            zjfs_max: settings.zjfs_max,
            prompt_template: settings.prompt_template.clone(),
        }
    }

    pub fn enabled(&self) -> bool {
        !self.key.is_empty() && !self.base.is_empty() && !self.model.is_empty()
    }

    pub fn validate(&self) -> Result<(), crate::error::AppError> {
        if self.base.is_empty() {
            return Err(crate::error::AppError::validation(
                "ai_base",
                "请填写 API Base（例如 https://api.openai.com/v1）",
            ));
        }
        let parsed: url::Url = url::Url::parse(&self.base)
            .map_err(|_| crate::error::AppError::validation("ai_base", "API Base 不是合法 URL"))?;
        if parsed.query().is_some() || parsed.fragment().is_some() {
            return Err(crate::error::AppError::validation(
                "ai_base",
                "API Base 不能包含查询参数或片段（?/#）",
            ));
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(crate::error::AppError::validation(
                "ai_base",
                "API Base 不能包含用户名或密码",
            ));
        }
        let is_local = matches!(
            parsed.host_str(),
            Some("127.0.0.1") | Some("localhost") | Some("::1") | Some("[::1]")
        );
        let scheme_ok = parsed.scheme() == "https" || (parsed.scheme() == "http" && is_local);
        if !scheme_ok {
            return Err(crate::error::AppError::validation(
                "ai_base",
                "API Base 必须使用 HTTPS（本机调试可用 http://localhost）",
            ));
        }
        if self.key.is_empty() {
            return Err(crate::error::AppError::new(
                crate::error::ErrorCode::AiNotConfigured,
                "请填写 API Key",
            ));
        }
        if self.model.is_empty() {
            return Err(crate::error::AppError::validation(
                "ai_model",
                "请填写模型名称",
            ));
        }
        Ok(())
    }
}

// ──────────────────────── 填写请求 ────────────────────────

/// 某一天的用户素材覆盖。所有字段都是用户真实提供的内容。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DateMaterial {
    /// YYYY-MM-DD
    pub date: String,
    pub notes: String,
    pub reflection: String,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FillOptions {
    pub start: String,
    pub end: String,
    pub category_mode: String,
    pub fixed_category: String,
    pub categories: Vec<String>,
    pub skip_weekend: bool,
    pub force_override: bool,
    pub confirm_each: bool,
    pub exclude_dates: Vec<String>,
    pub submit_interval: f64,
    pub retry: u32,
    /// 共享素材：用户真实活动记录，逐日套用（可被 per_date 覆盖）。
    pub notes: String,
    /// 共享反思素材；AI 未启用时必须提供，否则当天无法出稿。
    pub reflections: String,
    /// 按日期覆盖的素材。
    pub per_date: Vec<DateMaterial>,
    /// 本次任务临时使用的 AI Key（仅内存，不落盘）。为空则读取钥匙串。
    pub ai_key: String,
}

impl Default for FillOptions {
    fn default() -> Self {
        Self {
            start: String::new(),
            end: String::new(),
            category_mode: "rotate-all".into(),
            fixed_category: String::new(),
            categories: vec![],
            skip_weekend: false,
            force_override: false,
            confirm_each: true,
            exclude_dates: vec![],
            submit_interval: 0.0,
            retry: 0,
            notes: String::new(),
            reflections: String::new(),
            per_date: vec![],
            ai_key: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FillRequest {
    pub options: FillOptions,
}

// ──────────────────────── 任务与事件 ────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskKind {
    Fill,
    Capture,
    CheckSession,
    TestAi,
    ListModels,
    PreviewAi,
    SessionInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskState {
    Running,
    Cancelling,
    Cancelled,
    Done,
    Error,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskEvent {
    pub task_id: String,
    pub kind: TaskKind,
    pub state: TaskState,
    pub done: u32,
    pub total: u32,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogEvent {
    pub ts: String,
    pub level: String, // TRACE / DEBUG / INFO / WARN / ERROR
    pub message: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FillPreviewEvent {
    pub task_id: String,
    pub seq: u64,
    pub rq: String,
    pub category: String,
    pub xwjl: String,
    pub zjfs: String,
    pub source: String, // ai / material
}

// ──────────────────────── 结果载荷 ────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct SessionStatus {
    pub stored: bool,
    pub masked: Option<String>,
    /// 是否成功写入系统安全存储；false 表示仅本次运行有效。
    pub persisted: bool,
    pub backend: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionCheckResult {
    pub valid: bool,
    pub detail: String,
    pub persisted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CampusRecord {
    pub id: String,
    pub rq: String,
    pub category: String,
    pub xwjl: String,
    pub zjfs: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CampusSnapshot {
    pub student: String,
    pub term: String,
    #[serde(default = "default_term_name")]
    pub term_name: String,
    pub categories: Vec<String>,
    pub records: Vec<CampusRecord>,
    #[serde(default)]
    pub stats: Vec<TermStatDto>,
}

#[allow(dead_code)]
fn default_term_name() -> String {
    String::new()
}

#[derive(Debug, Clone, Serialize)]
pub struct TermStatDto {
    pub category: String,
    pub count: u32,
    pub dates: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiTestResult {
    pub connected: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiModelsResult {
    pub models: Vec<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StudioSummaryDto {
    pub ok: usize,
    pub fail: usize,
    pub skip: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioInputsDto {
    pub start: String,
    pub end: String,
    pub skip_weekend: bool,
    pub override_existing: bool,
    pub strategy: String,
    pub chosen: Vec<String>,
    pub manual_overrides: std::collections::HashMap<String, String>,
    pub excluded: Vec<String>,
    pub reseed: u32,
}

impl Default for StudioInputsDto {
    fn default() -> Self {
        Self {
            start: String::new(),
            end: String::new(),
            skip_weekend: true,
            override_existing: false,
            strategy: "balance".into(),
            chosen: Vec::new(),
            manual_overrides: std::collections::HashMap::new(),
            excluded: Vec::new(),
            reseed: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StudioPlanDto {
    pub date: String,
    pub category: String,
    pub weekday: String,
    pub manual_category: bool,
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StudioEntryDto {
    pub index: usize,
    pub date: String,
    pub category: String,
    pub xwjl: String,
    pub zjfs: String,
    pub source: String,
    pub similarity: f64,
    pub notes: Vec<String>,
    pub skip: bool,
    pub edited: bool,
    pub status: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StudioView {
    pub stage: String,
    pub demo: bool,
    pub inputs: StudioInputsDto,
    pub validation_error: Option<String>,
    pub plan: Vec<StudioPlanDto>,
    pub entries: Vec<StudioEntryDto>,
    pub summary: Option<StudioSummaryDto>,
    pub attention: Vec<usize>,
    pub has_api_key: bool,
    pub rewriting: Vec<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StudioEvent {
    #[serde(rename = "type")]
    pub event_type: String,
    pub stage: Option<String>,
    pub index: Option<usize>,
    pub done: Option<usize>,
    pub total: Option<usize>,
    pub text: Option<String>,
    pub error: Option<String>,
    pub summary: Option<StudioSummaryDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GeneratedContent {
    pub xwjl: String,
    pub zjfs: String,
    /// ai = AI 润色；material = 用户原始素材
    pub source: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FillDayResult {
    pub rq: String,
    pub category: String,
    pub status: String, // ok / fail / skip
    pub action: String, // submit / update / none
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FillSummary {
    pub ok: u32,
    pub fail: u32,
    pub skip: u32,
    pub total: u32,
    pub cancelled: bool,
    pub days: Vec<FillDayResult>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiKeyStatus {
    pub stored: bool,
    pub masked: Option<String>,
    pub persisted: bool,
    pub backend: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BlockedFeatureStatus {
    pub feature: String,
    /// true 表示该功能在当前平台不可用。
    pub blocked: bool,
    pub reason: String,
    pub alternatives: Vec<String>,
    /// 本地抓取 CA 证书文件是否存在（证书可能仍在系统信任库中）。
    pub ca_installed: bool,
}

/// 自动抓取结果（仅状态，不含凭据内容）。
#[derive(Debug, Clone, Serialize)]
pub struct CaptureResult {
    pub captured: bool,
    pub valid: bool,
    pub detail: String,
    pub persisted: bool,
    /// 本次抓取到且校验通过的凭据原文，仅用于前端连接页自动填入输入框确认；
    /// 不进入日志、配置文件或持久化存储（落盘走安全存储）。
    #[serde(default)]
    pub session: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct MigrationReport {
    /// 是否检测过旧版目录。
    pub checked: bool,
    /// 旧版明文 session 是否存在（不会自动导入/删除）。
    pub legacy_session_present: bool,
    /// 旧版明文 AI Key 是否存在。
    pub legacy_ai_key_present: bool,
    /// Windows DPAPI 凭据文件是否存在（无法解密）。
    pub dpapi_present: bool,
    /// 已合并的非敏感设置键。
    pub settings_merged: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BootstrapInfo {
    pub version: String,
    pub os: String,
    pub arch: String,
    pub secure_store: String,
    pub data_dir: String,
    pub log_dir: String,
    pub settings: AppSettings,
    pub session: SessionStatus,
    pub ai_key: AiKeyStatus,
    pub migration: MigrationReport,
    pub auth_capture: BlockedFeatureStatus,
    pub demo: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    /// not_configured / up_to_date / available / error
    pub status: String,
    pub current_version: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub date: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateProgressEvent {
    pub downloaded: u64,
    pub total: Option<u64>,
    pub phase: String, // downloading / installing / done
}

#[derive(Debug, Clone, Serialize)]
pub struct StartFillResult {
    pub task_id: String,
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiKeyInput {
    pub key: String,
    pub remember: bool,
}

impl Default for AiKeyInput {
    fn default() -> Self {
        Self {
            key: String::new(),
            remember: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AiPreviewInput {
    pub category: String,
    pub rq: String,
    pub material: String,
    pub reflection: String,
    /// 本次临时使用的 Key（仅内存）。
    pub ai_key: String,
}

/// 编辑并更新一条已存在的记录。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordUpdateInput {
    pub record_id: String,
    pub rq: String,
    pub category: String,
    pub xwjl: String,
    pub zjfs: String,
}

// ──────────────────────── 养成教育线上模块（制定计划/养成活动/学生自评/养成成绩） ────────────────────────

/// 制定计划记录（lk=65160245）。字段名对齐服务端（XNXQ=学期名称、CREATETIME、SCORE）。
#[derive(Debug, Clone, Serialize)]
pub struct GrowthPlan {
    pub id: String,
    pub term_name: String,
    pub created_at: String,
    pub score: String,
    /// 服务端若在列表内返回计划正文则带出；不返回时为空。
    pub content: String,
}

/// AI 填写计划的草稿结果。只回填前端输入框，不提交到校园平台。
#[derive(Debug, Clone, Serialize)]
pub struct GrowthPlanFillResult {
    pub content: String,
    /// `habits`：仅自选好习惯；`habits_and_records`：好习惯 + 行为记录。
    pub source: String,
    pub habit_count: u32,
    pub record_count: u32,
    pub warnings: Vec<String>,
}

/// 养成活动记录（lk=90538554）：每学期一条汇总，NUM=参加活动篇数。
#[derive(Debug, Clone, Serialize)]
pub struct GrowthActivity {
    pub id: String,
    pub term_name: String,
    pub count: String,
    pub score: String,
    /// 原页面在 FLAG 为假时显示提示角标；保持同一语义。
    pub flag: bool,
}

/// 新增养成活动请求（lk=01737731）。ID 由前端生成并在图片上传时复用。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GrowthActivityInput {
    pub activity_id: String,
    pub content_html: String,
    pub images: Vec<String>,
}

/// 养成页提交目标学期：与写入时使用的学期同源。
/// is_current=false 表示服务端未标记当前学期，写入会被拒绝。
#[derive(Debug, Clone, Serialize)]
pub struct GrowthContext {
    pub term_id: String,
    pub term_name: String,
    pub is_current: bool,
}

/// 活动图片上传结果（POST /yangchengjiaoyu/uploadHuoDongImg）。
#[derive(Debug, Clone, Serialize)]
pub struct GrowthUploadedImage {
    pub url: String,
    pub name: String,
}

/// 养成成绩学期汇总（lk=55672714）。
#[derive(Debug, Clone, Serialize)]
pub struct GrowthScoreRecord {
    pub id: String,
    pub term_id: String,
    pub term_name: String,
    pub score: String,
}

/// 养成成绩明细项（lk=03520278）：XH 为指标编号 1..9，NAME/SCORE 由服务端给出。
#[derive(Debug, Clone, Serialize)]
pub struct GrowthScoreItem {
    pub code: String,
    pub name: String,
    pub score: String,
}

/// 养成成绩明细 + 合计。
#[derive(Debug, Clone, Serialize)]
pub struct GrowthScoreDetail {
    pub term_id: String,
    pub items: Vec<GrowthScoreItem>,
    pub total: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_are_sane() {
        let s = AppSettings::default();
        assert_eq!(s.theme_mode, "system");
        assert!(s.ai_base.is_empty(), "默认不指向任何第三方服务");
        assert!(s.xwjl_min < s.xwjl_max);
        assert!(s.zjfs_min < s.zjfs_max);
    }

    #[test]
    fn ai_config_requires_https_or_local() {
        let insecure = AppSettings {
            ai_base: "http://example.com/v1".into(),
            ai_model: "m".into(),
            ..Default::default()
        };
        let ai = AiConfig::from_settings(&insecure, "sk-test");
        assert!(ai.validate().is_err());

        let secure = AppSettings {
            ai_base: "https://api.example.com/v1".into(),
            ai_model: "m".into(),
            ..Default::default()
        };
        let ai = AiConfig::from_settings(&secure, "sk-test");
        assert!(ai.validate().is_ok());
    }

    #[test]
    fn ai_config_rejects_localhost_lookalike_hosts() {
        for base in [
            "http://localhost.evil.com/v1",
            "http://127.0.0.1.evil.com/v1",
            "http://localhost.attacker.io:8080/v1",
            "https://api.example.com/v1?token=abc",
            "https://user:pass@api.example.com/v1",
        ] {
            let settings = AppSettings {
                ai_base: base.into(),
                ai_model: "m".into(),
                ..Default::default()
            };
            let ai = AiConfig::from_settings(&settings, "sk-test");
            assert!(ai.validate().is_err(), "应拒绝：{base}");
        }
        for base in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:11434/v1",
            "http://[::1]:11434/v1",
            "HTTPS://API.EXAMPLE.COM/V1",
        ] {
            let settings = AppSettings {
                ai_base: base.into(),
                ai_model: "m".into(),
                ..Default::default()
            };
            let ai = AiConfig::from_settings(&settings, "sk-test");
            assert!(ai.validate().is_ok(), "应接受：{base}");
        }
    }

    #[test]
    fn ai_config_debug_never_leaks_key() {
        let settings = AppSettings {
            ai_base: "https://api.example.com/v1".into(),
            ai_model: "m".into(),
            ..Default::default()
        };
        let ai = AiConfig::from_settings(&settings, "sk-super-secret-value-1234");
        let rendered = format!("{:?}", ai);
        assert!(!rendered.contains("super-secret"));
        assert!(rendered.contains("[REDACTED"));
    }

    #[test]
    fn fill_options_are_backward_serializable() {
        // 旧前端可能只发部分字段，serde(default) 必须补齐。
        let value = serde_json::json!({"start": "2026-01-01", "end": "2026-01-02"});
        let opts: FillOptions = serde_json::from_value(value).unwrap();
        assert_eq!(opts.start, "2026-01-01");
        assert!(opts.notes.is_empty());
        assert!(opts.confirm_each);
    }
}
