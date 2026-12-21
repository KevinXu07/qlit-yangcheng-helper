//! 根据自选好习惯（及已填行为记录）生成学期养成计划草稿。
//!
//! 与日常记录润色不同：使用独立提示词，不读取用户自定义的 `prompt_template`。
//! 无行为记录时写前瞻计划；有记录时只引用真实 `XWJL`/`ZJFS`，禁止虚构已发生事件。

use std::collections::BTreeMap;

use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::ai::client::post_ai_completion;
use crate::ai::parse::{
    ai_response_content, clean_generated_field, has_meta_leak, is_placeholder_text,
    is_refusal_text, json_field, parse_ai_json_content,
};
use crate::campus::client::{parse_record_detail, YangchengClient};
use crate::campus::growth::{validate_plan_content, MAX_PLAN_CHARS};
use crate::dto::{AiConfig, CampusRecord, GrowthPlanFillResult};
use crate::error::{preview, AppError, AppResult, ErrorCode};

/// 列表缺正文时，最多补拉这么多条最近记录的详情。
pub const DETAIL_HYDRATE_LIMIT: usize = 20;
/// 写入提示词的行为记录上限；超出部分只保留分类计数。
pub const PROMPT_RECORD_LIMIT: usize = 20;
/// 单条行为记录 / 总结反思写入提示词时的截断长度。
const RECORD_FIELD_CHARS: usize = 80;
/// 提示词建议篇幅下限（汉字，含标点按 chars 计）。
pub const PLAN_TARGET_MIN: usize = 180;
/// 提示词建议篇幅上限，低于表单硬上限，给模型留余量。
pub const PLAN_TARGET_MAX: usize = 400;

pub const PLAN_SYSTEM_PROMPT: &str = "你是大学生养成教育计划助手。\
请根据用户本学期自选好习惯，以及（如有）已填写的真实行为记录，起草一份学期养成计划。\
使用第一人称、具体可执行的行动，不要空话套话。\
不得编造未出现在素材中的已发生事件、人物、地点、分数、奖项或活动名称。\
只输出 JSON 对象，不要输出思考过程、字数说明或任何元评论。";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanFillSource {
    Habits,
    HabitsAndRecords,
}

impl PlanFillSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Habits => "habits",
            Self::HabitsAndRecords => "habits_and_records",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlanPromptInput<'a> {
    pub term_name: &'a str,
    pub habits: &'a [String],
    pub records: &'a [CampusRecord],
    pub total_records: usize,
    pub style: &'a str,
    pub draft: &'a str,
}

fn clip_chars(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    let count = trimmed.chars().count();
    if count <= max {
        return trimmed.to_string();
    }
    trimmed.chars().take(max).collect::<String>() + "…"
}

fn record_has_body(record: &CampusRecord) -> bool {
    !record.xwjl.trim().is_empty() || !record.zjfs.trim().is_empty()
}

/// 选出写入提示词的记录：按日期从新到旧，最多 [`PROMPT_RECORD_LIMIT`] 条。
pub fn select_prompt_records(records: &[CampusRecord]) -> Vec<CampusRecord> {
    let mut ordered = records.to_vec();
    ordered.sort_by(|a, b| b.rq.cmp(&a.rq).then_with(|| b.id.cmp(&a.id)));
    ordered.truncate(PROMPT_RECORD_LIMIT);
    ordered
}

/// 超出提示词上限时，按类别汇总未展开的记录条数。
pub fn overflow_category_counts(records: &[CampusRecord]) -> Vec<(String, usize)> {
    if records.len() <= PROMPT_RECORD_LIMIT {
        return Vec::new();
    }
    let selected: std::collections::HashSet<(String, String, String)> =
        select_prompt_records(records)
            .into_iter()
            .map(|r| (r.id, r.rq, r.category))
            .collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for record in records {
        let key = (
            record.id.clone(),
            record.rq.clone(),
            record.category.clone(),
        );
        if selected.contains(&key) {
            continue;
        }
        let category = if record.category.trim().is_empty() {
            "未分类".to_string()
        } else {
            record.category.trim().to_string()
        };
        *counts.entry(category).or_insert(0) += 1;
    }
    counts.into_iter().collect()
}

pub fn plan_fill_source(record_count: usize) -> PlanFillSource {
    if record_count == 0 {
        PlanFillSource::Habits
    } else {
        PlanFillSource::HabitsAndRecords
    }
}

/// 构造计划填写提示词。`retry_shorten` 为 true 时追加强制 ≤500 字要求。
pub fn build_plan_prompt(input: &PlanPromptInput<'_>, retry_shorten: bool) -> String {
    let source = plan_fill_source(input.total_records);
    let mut lines: Vec<String> = Vec::new();
    if !input.term_name.trim().is_empty() {
        lines.push(format!("【学期】{}", input.term_name.trim()));
    }
    let style = if input.style.trim().is_empty() {
        "正式"
    } else {
        input.style.trim()
    };
    lines.push(format!("【语言风格】{style}"));
    lines.push("【本学期自选好习惯】".into());
    for habit in input.habits {
        let name = habit.trim();
        if !name.is_empty() {
            lines.push(format!("- {name}"));
        }
    }

    match source {
        PlanFillSource::Habits => {
            lines.push(String::new());
            lines.push(
                "当前还没有本学期行为记录。请围绕上述自选好习惯，写一份前瞻性的学期养成计划。"
                    .into(),
            );
            lines.push(
                "计划应包含可执行的日常行动与检查方式；不要把尚未发生的事情写成已经完成。".into(),
            );
        }
        PlanFillSource::HabitsAndRecords => {
            lines.push(String::new());
            lines.push(format!(
                "【本学期已填行为记录】共 {} 条。下列内容来自真实记录，写计划时可以概括其中的做法与反思，但不要整句照抄，也不要补充记录中没有的已发生事件。",
                input.total_records
            ));
            let selected = select_prompt_records(input.records);
            for record in &selected {
                let category = if record.category.trim().is_empty() {
                    "未分类"
                } else {
                    record.category.trim()
                };
                let xwjl = clip_chars(&record.xwjl, RECORD_FIELD_CHARS);
                let zjfs = clip_chars(&record.zjfs, RECORD_FIELD_CHARS);
                let body = match (xwjl.is_empty(), zjfs.is_empty()) {
                    (true, true) => "（正文暂缺，仅保留日期与类别）".to_string(),
                    (false, true) => format!("行为记录：{xwjl}"),
                    (true, false) => format!("总结反思：{zjfs}"),
                    (false, false) => format!("行为记录：{xwjl}；总结反思：{zjfs}"),
                };
                lines.push(format!("- {}｜{}｜{}", record.rq, category, body));
            }
            let overflow = overflow_category_counts(input.records);
            if !overflow.is_empty() {
                lines.push("【其余未展开记录的类别计数】".into());
                for (category, count) in overflow {
                    lines.push(format!("- {category}：{count} 条"));
                }
            }
            lines.push(
                "请结合自选好习惯与上述真实记录，写一份学期养成计划：已有实践可简要承接，后续行动要具体。"
                    .into(),
            );
        }
    }

    if !input.draft.trim().is_empty() {
        lines.push(String::new());
        lines.push("【用户当前草稿（可保留其意图，但须改写成完整计划）】".into());
        lines.push(clip_chars(input.draft, MAX_PLAN_CHARS));
    }

    lines.push(String::new());
    lines.push(format!(
        "篇幅约 {PLAN_TARGET_MIN}-{PLAN_TARGET_MAX} 字，且不得超过 {MAX_PLAN_CHARS} 字。"
    ));
    lines.push("第一人称，写具体行动，避免「新时代大学生」「综合素质」「知行合一」等套话。".into());
    lines.push("严格只输出 JSON，字段必须是完整中文计划正文。".into());
    lines.push("输出格式：{\"CONTENT\":\"本学期计划正文\"}".into());
    if retry_shorten {
        lines.push(format!(
            "上一次输出超过 {MAX_PLAN_CHARS} 字。请压缩到 {MAX_PLAN_CHARS} 字以内，保持完整句子，不要截成半句。"
        ));
    }
    lines.join("\n")
}

#[derive(Debug)]
pub enum PlanOutputCheck {
    Ok(String),
    TooLong(usize),
    Invalid(AppError),
}

fn invalid_output(message: impl Into<String>) -> AppError {
    AppError::ai(ErrorCode::AiInvalidOutput, message)
}

/// 从模型文本中提取计划正文并做质量检查。超长单独返回，便于重试。
pub fn check_plan_output(raw: &str) -> PlanOutputCheck {
    let content = match extract_plan_content(raw) {
        Ok(text) => text,
        Err(err) => return PlanOutputCheck::Invalid(err),
    };
    if is_placeholder_text(&content) {
        return PlanOutputCheck::Invalid(invalid_output("AI 返回了省略号或占位内容"));
    }
    if is_refusal_text(&content) || is_refusal_text(raw) {
        return PlanOutputCheck::Invalid(invalid_output("AI 返回了拒答或说明文字"));
    }
    if has_meta_leak(&content) {
        return PlanOutputCheck::Invalid(invalid_output("AI 返回混入了思考过程或说明文字"));
    }
    let chars = content.chars().count();
    if chars > MAX_PLAN_CHARS {
        return PlanOutputCheck::TooLong(chars);
    }
    match validate_plan_content(&content) {
        Ok(text) => PlanOutputCheck::Ok(text),
        Err(_) => PlanOutputCheck::Invalid(invalid_output("AI 返回的计划内容为空或超出字数限制")),
    }
}

pub fn extract_plan_content(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(invalid_output("AI 返回为空"));
    }
    if let Ok(data) = parse_ai_json_content(trimmed) {
        let field = json_field(
            &data,
            &["CONTENT", "content", "计划", "计划内容", "JH", "JHNR"],
        );
        let cleaned = clean_generated_field(&field);
        if !cleaned.is_empty() {
            return Ok(cleaned);
        }
    }
    let cleaned = clean_generated_field(trimmed);
    if cleaned.is_empty() {
        return Err(invalid_output("AI 返回的计划内容为空"));
    }
    // 纯文本兜底：去掉可能的字段前缀后若仍像 JSON 失败说明，则判无效。
    if cleaned.starts_with('{') {
        return Err(invalid_output(format!(
            "AI 返回不是有效计划 JSON：{}",
            preview(&cleaned, 120)
        )));
    }
    Ok(cleaned)
}

/// 列表缺正文时补最近若干条详情；失败记入 warnings，不中断填写。
pub async fn hydrate_record_details(
    client: &YangchengClient,
    records: &mut [CampusRecord],
) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut need: Vec<usize> = records
        .iter()
        .enumerate()
        .filter(|(_, record)| !record.id.is_empty() && !record_has_body(record))
        .map(|(index, _)| index)
        .collect();
    need.sort_by(|&a, &b| records[b].rq.cmp(&records[a].rq));
    let mut failed = 0usize;
    for index in need.into_iter().take(DETAIL_HYDRATE_LIMIT) {
        let id = records[index].id.clone();
        match client.get_record_detail(&id).await {
            Ok(value) => {
                records[index] = parse_record_detail(&id, &value);
            }
            Err(_) => failed += 1,
        }
    }
    if failed > 0 {
        warnings.push(format!(
            "有 {failed} 条行为记录详情未能加载，计划将主要依据日期与类别"
        ));
    }
    warnings
}

async fn request_plan_text(
    ai: &AiConfig,
    prompt: &str,
    token: &CancellationToken,
) -> AppResult<String> {
    let messages = vec![
        json!({"role": "system", "content": PLAN_SYSTEM_PROMPT}),
        json!({"role": "user", "content": prompt}),
    ];
    let response = post_ai_completion(ai, &messages, 120, None, token).await?;
    let content = ai_response_content(&response.body);
    if content.trim().is_empty() {
        return Err(invalid_output("AI 返回为空或无法识别响应格式"));
    }
    Ok(content)
}

/// 调用 AI 生成计划草稿。超长时重试一次；仍超长则失败，不截断。
pub async fn generate_plan_draft(
    ai: &AiConfig,
    input: PlanPromptInput<'_>,
    token: &CancellationToken,
) -> AppResult<(String, Vec<String>)> {
    if input.habits.iter().all(|habit| habit.trim().is_empty()) {
        return Err(AppError::ai(
            ErrorCode::AiNoMaterial,
            "未获取到自选好习惯，无法填写计划",
        ));
    }
    ai.validate()?;

    let mut warnings = Vec::new();
    if input.total_records > PROMPT_RECORD_LIMIT {
        warnings.push(format!(
            "行为记录共 {} 条，提示词仅展开最近 {} 条，其余按类别计数",
            input.total_records, PROMPT_RECORD_LIMIT
        ));
    }

    let first_prompt = build_plan_prompt(&input, false);
    let first = request_plan_text(ai, &first_prompt, token).await?;
    match check_plan_output(&first) {
        PlanOutputCheck::Ok(content) => Ok((content, warnings)),
        PlanOutputCheck::Invalid(err) => Err(err),
        PlanOutputCheck::TooLong(chars) => {
            tracing::warn!(
                target: "ai",
                "计划草稿约 {} 字，超过 {} 字上限，正在重试压缩",
                chars,
                MAX_PLAN_CHARS
            );
            let retry_prompt = build_plan_prompt(&input, true);
            let second = request_plan_text(ai, &retry_prompt, token).await?;
            match check_plan_output(&second) {
                PlanOutputCheck::Ok(content) => {
                    warnings.push("首次生成超出 500 字，已重新压缩".into());
                    Ok((content, warnings))
                }
                PlanOutputCheck::TooLong(again) => Err(invalid_output(format!(
                    "AI 返回的计划超过 {MAX_PLAN_CHARS} 字（约 {again} 字），请重试"
                ))),
                PlanOutputCheck::Invalid(err) => Err(err),
            }
        }
    }
}

pub fn fill_result(
    content: String,
    habits: &[String],
    record_count: usize,
    warnings: Vec<String>,
) -> GrowthPlanFillResult {
    GrowthPlanFillResult {
        content,
        source: plan_fill_source(record_count).as_str().to_string(),
        habit_count: habits.iter().filter(|h| !h.trim().is_empty()).count() as u32,
        record_count: record_count as u32,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn habits() -> Vec<String> {
        vec!["阅读经典".into(), "体育锻炼".into()]
    }

    fn record(id: &str, rq: &str, category: &str, xwjl: &str, zjfs: &str) -> CampusRecord {
        CampusRecord {
            id: id.into(),
            rq: rq.into(),
            category: category.into(),
            xwjl: xwjl.into(),
            zjfs: zjfs.into(),
        }
    }

    #[test]
    fn habits_only_prompt_is_forward_looking() {
        let habits = habits();
        let prompt = build_plan_prompt(
            &PlanPromptInput {
                term_name: "2026-2027学年第一学期",
                habits: &habits,
                records: &[],
                total_records: 0,
                style: "正式",
                draft: "",
            },
            false,
        );
        assert!(prompt.contains("阅读经典"));
        assert!(prompt.contains("体育锻炼"));
        assert!(prompt.contains("还没有本学期行为记录"));
        assert!(prompt.contains("不要把尚未发生的事情写成已经完成"));
        assert!(prompt.contains("{\"CONTENT\":\"本学期计划正文\"}"));
        assert!(!prompt.contains("【本学期已填行为记录】"));
        assert!(!prompt.contains("{material}"));
    }

    #[test]
    fn records_prompt_includes_real_bodies_and_habit_names() {
        let habits = habits();
        let records = vec![record(
            "r1",
            "2026-12-01",
            "阅读经典",
            "晚上读了二十页《论语》并做了摘抄",
            "读书后更能静下心来",
        )];
        let prompt = build_plan_prompt(
            &PlanPromptInput {
                term_name: "2026-2027学年第一学期",
                habits: &habits,
                records: &records,
                total_records: 1,
                style: "自然",
                draft: "我想每天跑步",
            },
            false,
        );
        assert!(prompt.contains("共 1 条"));
        assert!(prompt.contains("晚上读了二十页《论语》并做了摘抄"));
        assert!(prompt.contains("读书后更能静下心来"));
        assert!(prompt.contains("不要整句照抄"));
        assert!(prompt.contains("我想每天跑步"));
        assert!(prompt.contains("语言风格】自然"));
    }

    #[test]
    fn overflow_records_are_counted_by_category() {
        let mut records = Vec::new();
        for i in 0..22 {
            records.push(record(
                &format!("r{i}"),
                &format!("2026-12-{:02}", (i % 28) + 1),
                if i % 2 == 0 {
                    "阅读经典"
                } else {
                    "体育锻炼"
                },
                "正文",
                "反思",
            ));
        }
        let selected = select_prompt_records(&records);
        assert_eq!(selected.len(), PROMPT_RECORD_LIMIT);
        let overflow = overflow_category_counts(&records);
        let total_overflow: usize = overflow.iter().map(|(_, n)| n).sum();
        assert_eq!(total_overflow, 2);
        let habits = habits();
        let prompt = build_plan_prompt(
            &PlanPromptInput {
                term_name: "学期",
                habits: &habits,
                records: &records,
                total_records: records.len(),
                style: "",
                draft: "",
            },
            true,
        );
        assert!(prompt.contains("其余未展开记录的类别计数"));
        assert!(prompt.contains("请压缩到 500 字以内"));
    }

    #[test]
    fn extracts_json_content_and_plain_text() {
        let json =
            check_plan_output("```json\n{\"CONTENT\":\"本学期坚持晨读并每周跑步三次。\"}\n```");
        match json {
            PlanOutputCheck::Ok(text) => assert_eq!(text, "本学期坚持晨读并每周跑步三次。"),
            other => panic!("unexpected {other:?}"),
        }
        let plain = check_plan_output("本学期每天整理书桌，周末去操场跑步。");
        match plain {
            PlanOutputCheck::Ok(text) => assert!(text.contains("整理书桌")),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn rejects_placeholder_refusal_and_overlength() {
        assert!(matches!(
            check_plan_output("{\"CONTENT\":\"待补充\"}"),
            PlanOutputCheck::Invalid(_)
        ));
        assert!(matches!(
            check_plan_output("{\"CONTENT\":\"抱歉，我无法生成该计划\"}"),
            PlanOutputCheck::Invalid(_)
        ));
        let long = "字".repeat(MAX_PLAN_CHARS + 1);
        match check_plan_output(&format!("{{\"CONTENT\":\"{long}\"}}")) {
            PlanOutputCheck::TooLong(n) => assert_eq!(n, MAX_PLAN_CHARS + 1),
            other => panic!("unexpected {other:?}"),
        }
        let exact = "字".repeat(MAX_PLAN_CHARS);
        assert!(matches!(
            check_plan_output(&format!("{{\"CONTENT\":\"{exact}\"}}")),
            PlanOutputCheck::Ok(_)
        ));
    }

    #[test]
    fn fill_result_marks_source_from_record_count() {
        let habits = habits();
        let only = fill_result("计划".into(), &habits, 0, vec![]);
        assert_eq!(only.source, "habits");
        assert_eq!(only.habit_count, 2);
        assert_eq!(only.record_count, 0);
        let with = fill_result("计划".into(), &habits, 3, vec!["提示".into()]);
        assert_eq!(with.source, "habits_and_records");
        assert_eq!(with.record_count, 3);
        assert_eq!(with.warnings, vec!["提示"]);
    }
}
