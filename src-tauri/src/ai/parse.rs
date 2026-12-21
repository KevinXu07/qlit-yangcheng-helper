//! AI 响应解析与内容清洗 — `yangcheng_auto.py` 中
//! `_flatten_ai_text` / `_parse_ai_json_content` / `_extract_ai_sections` /
//! `_clean_generated_field` / `_is_placeholder_text` / `_is_refusal_text` /
//! `_has_meta_leak` 的忠实移植。

use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

use crate::error::{preview, AppError, ErrorCode};

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static regex must compile")
}

// ──────────────────────── 文本扁平化 ────────────────────────

/// 兼容字符串、OpenAI content 数组、嵌套 text 块。
pub fn flatten_ai_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(flatten_ai_text)
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
            parts.join("\n")
        }
        Value::Object(map) => {
            for key in [
                "text",
                "content",
                "value",
                "output_text",
                "reasoning_content",
                "choices",
                "message",
                "delta",
                "output",
                "data",
                "result",
                "response",
            ] {
                if let Some(inner) = map.get(key) {
                    let part = flatten_ai_text(inner).trim().to_string();
                    if !part.is_empty() {
                        return part;
                    }
                }
            }
            String::new()
        }
        other => other.to_string(),
    }
}

/// 从 JSON / SSE / 纯文本响应中提取文本。对应 `_ai_response_content`。
pub fn ai_response_content(body: &str) -> String {
    if let Ok(payload) = serde_json::from_str::<Value>(body) {
        // 合法 JSON 响应：flatten 提取到什么就是什么（可能为空），
        // 不再回退到 raw 文本处理 —— 与旧版 Python 行为一致。
        return flatten_ai_text(&payload).trim().to_string();
    }

    let raw = body.trim();
    if raw.is_empty() {
        return String::new();
    }

    // 有些网关忽略 stream=false 并返回 SSE：合并各 data 事件的增量。
    let mut streamed = String::new();
    let mut saw_stream = false;
    for line in raw.lines() {
        let line = line.trim();
        if !line.starts_with("data:") {
            continue;
        }
        let event = line[5..].trim();
        if event.is_empty() || event == "[DONE]" {
            continue;
        }
        saw_stream = true;
        let part = match serde_json::from_str::<Value>(event) {
            Ok(value) => flatten_ai_text(&value).trim().to_string(),
            Err(_) => event.to_string(),
        };
        if !part.is_empty() {
            streamed.push_str(&part);
        }
    }
    if saw_stream && !streamed.trim().is_empty() {
        return streamed.trim().to_string();
    }

    // 少数兼容网关直接返回生成的纯文本。
    if serde_json::from_str::<Value>(raw).is_err() && !raw.starts_with("data:") {
        return raw.to_string();
    }
    String::new()
}

// ──────────────────────── JSON 提取 ────────────────────────

fn strip_markdown_fences(raw: &str) -> String {
    static FENCE: OnceLock<Regex> = OnceLock::new();
    let fence = FENCE.get_or_init(|| re(r"(?i)```(?:json)?"));
    let without_open = fence.replace_all(raw, "");
    without_open.replace("```", "").trim().to_string()
}

/// 尽量从 AI 文本中提取首个 JSON 对象。
pub fn parse_ai_json_content(content: &str) -> Result<Value, AppError> {
    let raw = content.trim();
    if raw.is_empty() {
        return Err(AppError::ai(ErrorCode::AiInvalidOutput, "AI 返回为空"));
    }
    let cleaned = strip_markdown_fences(raw);

    if let Ok(value) = serde_json::from_str::<Value>(&cleaned) {
        if value.is_object() {
            return Ok(value);
        }
    }

    // 逐字符寻找 '{'，用流式反序列化容忍尾随内容（对应 JSONDecoder.raw_decode）。
    for (idx, ch) in cleaned.char_indices() {
        if ch != '{' {
            continue;
        }
        let mut stream = serde_json::Deserializer::from_str(&cleaned[idx..]).into_iter::<Value>();
        if let Some(Ok(value)) = stream.next() {
            if value.is_object() {
                return Ok(value);
            }
        }
    }

    Err(AppError::ai(
        ErrorCode::AiInvalidOutput,
        format!("AI 返回不是有效 JSON：{}", preview(raw, 120)),
    ))
}

// ──────────────────────── 字段清洗 ────────────────────────

fn think_block_open_close() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"(?is)<think\b[^>]*>.*?</think>"))
}
fn think_close_tail() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"(?is)</think>.*$"))
}
fn think_open_tail() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"(?is)<think\b[^>]*>.*$"))
}
fn char_count_paren() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        re(r"(?i)\(\s*(?:about|around|approximately|roughly)?\s*\d+\s*(?:characters?|chars?|words?)\s*[-–—][^)]+\)")
    })
}
fn english_meta_line() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        re(r"(?im)^\s*(?:let me|i will|i'll|here(?:'s| is)|now I|we need to|the answer)\b.*$")
    })
}
fn leading_numbering() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"^(?:[-*]\s*)?(?:[12][.、)]\s*)?"))
}
fn field_label_prefix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"(?i)^(?:XWJL|ZJFS|行为记录|总结反思)\s*[:：]\s*"))
}

pub fn clean_generated_field(text: &str) -> String {
    let mut cleaned = text.trim().to_string();
    cleaned = think_block_open_close()
        .replace_all(&cleaned, "")
        .to_string();
    cleaned = think_close_tail().replace_all(&cleaned, "").to_string();
    cleaned = think_open_tail().replace_all(&cleaned, "").to_string();
    cleaned = char_count_paren().replace_all(&cleaned, "").to_string();
    cleaned = english_meta_line().replace_all(&cleaned, "").to_string();
    cleaned = leading_numbering().replace(&cleaned, "").to_string();
    cleaned = field_label_prefix().replace(&cleaned, "").to_string();
    cleaned
        .trim_matches(|c: char| matches!(c, ' ' | '\t' | '\r' | '\n' | '"' | '\'' | '“' | '”'))
        .to_string()
}

// ──────────────────────── 内容校验 ────────────────────────

fn normalize_no_ws(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

pub fn is_placeholder_text(text: &str) -> bool {
    let normalized = normalize_no_ws(text);
    if normalized.is_empty() {
        return true;
    }
    let placeholders = [
        "...",
        "......",
        "…",
        "……",
        "略",
        "省略",
        "占位",
        "待填写",
        "待补充",
        "内容略",
        "暂无",
        "无",
        "n/a",
        "null",
        "undefined",
    ];
    let lowered = normalized.to_lowercase();
    if placeholders.contains(&lowered.as_str()) {
        return true;
    }
    static DOTS: OnceLock<Regex> = OnceLock::new();
    let dots = DOTS.get_or_init(|| re(r"^[.…·_\-~]{2,}$"));
    if dots.is_match(&normalized) {
        return true;
    }
    if normalized.chars().count() <= 8
        && (normalized.contains("占位") || normalized.contains("省略"))
    {
        return true;
    }
    false
}

pub fn is_refusal_text(text: &str) -> bool {
    let normalized = normalize_no_ws(text).to_lowercase();
    if normalized.is_empty() {
        return false;
    }
    let starts = [
        "抱歉",
        "对不起",
        "很抱歉",
        "作为ai",
        "作为一个ai",
        "作为语言模型",
        "作为人工智能",
    ];
    if starts.iter().any(|s| normalized.starts_with(s)) {
        return true;
    }
    let contains = [
        "无法回答",
        "不能回答",
        "无法提供",
        "不能提供",
        "无法协助",
        "不能协助",
        "无法满足",
        "不能满足",
        "无法完成",
        "不能完成",
        "不便提供",
        "无法生成",
        "不能生成",
    ];
    contains.iter().any(|token| normalized.contains(token))
}

fn meta_leak_patterns() -> &'static Vec<Regex> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        vec![
            re(r"(?i)</?think\b"),
            re(r"(?i)\b(?:let me|i will|i'll|we need to|the answer is|here is|here's)\b"),
            re(r"(?i)\b(?:characters?|chars?|words?)\s*[-–—]\s*(?:good|ok|fine|enough)"),
            re(r"(?i)\b(?:more formal|more natural|make it|rewrite|polish)\b"),
            re(r"作为(?:ai|人工智能|语言模型)"),
        ]
    })
}

pub fn has_meta_leak(text: &str) -> bool {
    let cleaned = text.to_lowercase();
    meta_leak_patterns().iter().any(|p| p.is_match(&cleaned))
}

// ──────────────────────── 段落提取 ────────────────────────

fn labeled_strict() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        re(r"(?is)(?:^|\n)(?:[12][.、)]\s*)?(?:行为记录|XWJL)\s*[:：]\s*(.+?)(?:\n+(?:[12][.、)]\s*)?(?:总结反思|ZJFS)\s*[:：]\s*)(.+)$")
    })
}
fn labeled_loose() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        re(r"(?is)(?:行为记录|XWJL)\s*[:：]\s*(.+?)(?:总结反思|ZJFS)\s*[:：]\s*(.+)$")
    })
}

pub(crate) fn json_field(data: &Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(value) = data.get(*key) {
            if let Some(s) = value.as_str() {
                if !s.trim().is_empty() {
                    return s.to_string();
                }
            }
        }
    }
    String::new()
}

/// 三级提取：JSON → 标签式纯文本 → 双段落。对应 `_extract_ai_sections`。
pub fn extract_ai_sections(content: &str) -> Result<(String, String), AppError> {
    let raw = content.trim();
    if raw.is_empty() {
        return Err(AppError::ai(ErrorCode::AiInvalidOutput, "AI 返回为空"));
    }

    // 1. JSON
    if let Ok(data) = parse_ai_json_content(raw) {
        let xwjl =
            clean_generated_field(&json_field(&data, &["XWJL", "xwjl", "行为记录", "record"]));
        let zjfs =
            clean_generated_field(&json_field(&data, &["ZJFS", "zjfs", "总结反思", "summary"]));
        if !xwjl.is_empty() && !zjfs.is_empty() {
            return Ok((xwjl, zjfs));
        }
    }

    let mut cleaned = strip_markdown_fences(raw);
    // 旧版还会再去掉一遍 ```（strip 已处理）— 保持幂等即可。
    cleaned = cleaned.trim().to_string();

    // 2. 标签式
    for pattern in [labeled_strict(), labeled_loose()] {
        if let Some(caps) = pattern.captures(&cleaned) {
            let xwjl = clean_generated_field(caps.get(1).map(|m| m.as_str()).unwrap_or(""));
            let zjfs = clean_generated_field(caps.get(2).map(|m| m.as_str()).unwrap_or(""));
            if !xwjl.is_empty() && !zjfs.is_empty() {
                return Ok((xwjl, zjfs));
            }
        }
    }

    // 3. 双段落：第一段行为记录，其余合并为总结反思。
    static PARA_SPLIT: OnceLock<Regex> = OnceLock::new();
    let split = PARA_SPLIT.get_or_init(|| re(r"\n{2,}"));
    let paragraphs: Vec<String> = split
        .split(&cleaned)
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(clean_generated_field)
        .filter(|p| !p.is_empty())
        .collect();
    if paragraphs.len() >= 2 {
        return Ok((paragraphs[0].clone(), paragraphs[1..].join("\n\n")));
    }

    Err(AppError::ai(
        ErrorCode::AiInvalidOutput,
        format!("AI 返回无法提取内容：{}", preview(raw, 120)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_json_from_markdown_fence() {
        let (xwjl, zjfs) = extract_ai_sections(
            "```json\n{\"XWJL\":\"完成晨读并整理笔记\",\"ZJFS\":\"今天执行较好，明天继续坚持\"}\n```",
        )
        .unwrap();
        assert_eq!(xwjl, "完成晨读并整理笔记");
        assert_eq!(zjfs, "今天执行较好，明天继续坚持");
    }

    #[test]
    fn extracts_labeled_plain_text() {
        let (xwjl, zjfs) = extract_ai_sections(
            "行为记录：参加班级值日并整理公共区域\n总结反思：分工前还可以沟通得更细致",
        )
        .unwrap();
        assert_eq!(xwjl, "参加班级值日并整理公共区域");
        assert_eq!(zjfs, "分工前还可以沟通得更细致");
    }

    #[test]
    fn extracts_numbered_labeled_text() {
        let (xwjl, zjfs) =
            extract_ai_sections("1. 行为记录：认真完成晨读\n2. 总结反思：继续保持").unwrap();
        assert_eq!(xwjl, "认真完成晨读");
        assert_eq!(zjfs, "继续保持");
    }

    #[test]
    fn content_arrays_are_flattened() {
        let value = json!([{"type": "text", "text": "第一段"}, {"content": "第二段"}]);
        assert_eq!(flatten_ai_text(&value), "第一段\n第二段");
    }

    #[test]
    fn nested_openai_chat_shape_is_flattened() {
        let value = json!({
            "choices": [{"message": {"content": "正文"}}]
        });
        assert_eq!(flatten_ai_text(&value), "正文");
    }

    #[test]
    fn responses_api_output_shape_is_flattened() {
        let value = json!({
            "output": [{"content": [{"text": "响应正文"}]}]
        });
        assert_eq!(flatten_ai_text(&value), "响应正文");
    }

    #[test]
    fn sse_deltas_are_combined() {
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"第一段\"}}]}\n\
                    data: {\"choices\":[{\"delta\":{\"content\":\"第二段\"}}]}\n\
                    data: [DONE]\n";
        assert_eq!(ai_response_content(body), "第一段第二段");
    }

    #[test]
    fn plain_text_response_is_accepted() {
        assert_eq!(
            ai_response_content("行为记录：完成今日学习并整理了笔记。"),
            "行为记录：完成今日学习并整理了笔记。"
        );
    }

    #[test]
    fn json_mode_full_body_preferred() {
        let body = "{\"choices\":[{\"message\":{\"content\":\"{\\\"XWJL\\\":\\\"甲\\\",\\\"ZJFS\\\":\\\"乙\\\"}\"}}]}";
        let content = ai_response_content(body);
        let (xwjl, zjfs) = extract_ai_sections(&content).unwrap();
        assert_eq!(xwjl, "甲");
        assert_eq!(zjfs, "乙");
    }

    #[test]
    fn json_extraction_tolerates_leading_prose() {
        let data =
            parse_ai_json_content("好的，以下是内容：{\"XWJL\":\"甲\",\"ZJFS\":\"乙\"} 完毕")
                .unwrap();
        assert_eq!(data.get("XWJL").unwrap(), "甲");
    }

    #[test]
    fn paragraphs_fallback() {
        let (xwjl, zjfs) =
            extract_ai_sections("第一段行为记录内容。\n\n第二段总结反思内容。").unwrap();
        assert_eq!(xwjl, "第一段行为记录内容。");
        assert_eq!(zjfs, "第二段总结反思内容。");
    }

    #[test]
    fn think_tags_are_stripped() {
        let cleaned = clean_generated_field("<think>思考一下</think>正式内容");
        assert_eq!(cleaned, "正式内容");
    }

    #[test]
    fn char_count_notes_are_stripped() {
        let cleaned = clean_generated_field("内容正文 (about 200 characters - good)");
        assert_eq!(cleaned, "内容正文");
    }

    #[test]
    fn placeholder_detection() {
        assert!(is_placeholder_text("..."));
        assert!(is_placeholder_text("……"));
        assert!(is_placeholder_text("略"));
        assert!(is_placeholder_text("内容略"));
        assert!(is_placeholder_text("n/a"));
        assert!(is_placeholder_text("...."));
        assert!(!is_placeholder_text("今天完成了晨读和笔记整理。"));
    }

    #[test]
    fn refusal_detection() {
        assert!(is_refusal_text("抱歉，我无法回答这个问题"));
        assert!(is_refusal_text("作为AI，我不能提供该内容"));
        assert!(!is_refusal_text("今天完成了晨读。"));
    }

    #[test]
    fn meta_leak_detection() {
        assert!(has_meta_leak("here is the rewritten text"));
        assert!(has_meta_leak("</think> 结果"));
        assert!(has_meta_leak("作为AI我认为"));
        assert!(!has_meta_leak("今天我在课堂上认真听讲。"));
    }
}
