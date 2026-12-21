//! 养成教育线上模块的纯逻辑：响应解析、输入校验、图片 Base64 解码与 multipart 构造。
//!
//! 协议来源：线上 web 端（uni-app）页面 JS（与 HAR 抓包一致）：
//! - 制定计划：lk=65160245（列表）、lk=08667586（新增）
//! - 养成活动：lk=90538554（列表）、lk=01737731（新增）、uploadHuoDongImg（图片）
//! - 学生自评：lk=79654066
//! - 养成成绩：lk=55672714（学期汇总）、lk=03520278（明细）
//!
//! 签名均为 `md5(concat + "md5")`：列表类为 `sign(now)`，写入类为 `sign(term_id, now)`。

use serde_json::Value;

use crate::dto::{
    GrowthActivity, GrowthPlan, GrowthScoreDetail, GrowthScoreItem, GrowthScoreRecord,
};
use crate::error::{AppError, AppResult};

/// 活动图片上限 10 MiB（解码后字节数）。
const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// 计划正文上限，与线上表单 maxlength=500 一致。
pub const MAX_PLAN_CHARS: usize = 500;
/// 活动 HTML 上限（防异常大载荷，正常使用远达不到）。
const MAX_ACTIVITY_HTML_CHARS: usize = 200_000;
/// 单次活动图片数量上限。
const MAX_ACTIVITY_IMAGES: usize = 50;

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string().trim().to_string(),
    }
}

/// 与前端 `1 == x` 的宽松真值判断对齐（bool / 数字 / 字符串）。
pub fn truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|v| v != 0.0).unwrap_or(false),
        Some(Value::String(s)) => {
            let s = s.trim();
            s.eq_ignore_ascii_case("true") || s == "1"
        }
        _ => false,
    }
}

fn require_array<'a>(value: &'a Value, label: &str) -> AppResult<&'a Vec<Value>> {
    value.as_array().ok_or_else(|| {
        AppError::campus_protocol(format!(
            "{}格式异常：{}",
            label,
            crate::error::preview(&value.to_string(), 180)
        ))
    })
}

pub fn parse_plans(value: &Value) -> AppResult<Vec<GrowthPlan>> {
    require_array(value, "计划记录")?
        .iter()
        .map(|item| {
            if !item.is_object() {
                return Err(AppError::campus_protocol(format!(
                    "计划记录项格式异常：{}",
                    crate::error::preview(&item.to_string(), 180)
                )));
            }
            let content = {
                let c = text(item.get("CONTENT"));
                if c.is_empty() {
                    let jh = text(item.get("JH"));
                    if jh.is_empty() {
                        text(item.get("JHNR"))
                    } else {
                        jh
                    }
                } else {
                    c
                }
            };
            Ok(GrowthPlan {
                id: text(item.get("ID")),
                term_name: text(item.get("XNXQ")),
                created_at: text(item.get("CREATETIME")),
                score: text(item.get("SCORE")),
                content,
            })
        })
        .collect()
}

pub fn parse_activities(value: &Value) -> AppResult<Vec<GrowthActivity>> {
    require_array(value, "活动记录")?
        .iter()
        .map(|item| {
            if !item.is_object() {
                return Err(AppError::campus_protocol(format!(
                    "活动记录项格式异常：{}",
                    crate::error::preview(&item.to_string(), 180)
                )));
            }
            Ok(GrowthActivity {
                id: text(item.get("ID")),
                term_name: text(item.get("XNXQ")),
                count: text(item.get("NUM")),
                score: text(item.get("SCORE")),
                flag: truthy(item.get("FLAG")),
            })
        })
        .collect()
}

pub fn parse_score_records(value: &Value) -> AppResult<Vec<GrowthScoreRecord>> {
    require_array(value, "养成成绩列表")?
        .iter()
        .map(|item| {
            if !item.is_object() {
                return Err(AppError::campus_protocol(format!(
                    "养成成绩项格式异常：{}",
                    crate::error::preview(&item.to_string(), 180)
                )));
            }
            Ok(GrowthScoreRecord {
                id: text(item.get("ID")),
                term_id: text(item.get("XNXQID")),
                term_name: text(item.get("XNXQ")),
                score: text(item.get("SCORE")),
            })
        })
        .collect()
}

pub fn parse_score_detail(value: &Value, term_id: &str) -> AppResult<GrowthScoreDetail> {
    let items: Vec<GrowthScoreItem> = require_array(value, "养成成绩明细")?
        .iter()
        .map(|item| {
            if !item.is_object() {
                return Err(AppError::campus_protocol(format!(
                    "养成成绩明细项格式异常：{}",
                    crate::error::preview(&item.to_string(), 180)
                )));
            }
            Ok(GrowthScoreItem {
                code: text(item.get("XH")),
                name: text(item.get("NAME")),
                score: text(item.get("SCORE")),
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let total = total_score(&items);
    Ok(GrowthScoreDetail {
        term_id: term_id.to_string(),
        items,
        total,
    })
}

/// 明细各项分值和（缺失项按 0 计），保留两位小数，对应页面 `reduce(...).toFixed(2)`。
pub fn total_score(items: &[GrowthScoreItem]) -> String {
    let sum: f64 = items
        .iter()
        .map(|item| item.score.trim().parse::<f64>().unwrap_or(0.0))
        .filter(|v| v.is_finite())
        .sum();
    format!("{:.2}", sum)
}

// ──────────────────────── 输入校验 ────────────────────────

pub fn validate_plan_content(content: &str) -> AppResult<String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("plan", "请填写计划内容"));
    }
    if trimmed.chars().count() > MAX_PLAN_CHARS {
        return Err(AppError::validation(
            "plan",
            format!("计划内容不能超过 {} 字", MAX_PLAN_CHARS),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_self_eval_score(score: &str) -> AppResult<String> {
    let trimmed = score.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("score", "请输入学生自评成绩"));
    }
    let parsed: f64 = trimmed
        .parse()
        .map_err(|_| AppError::validation("score", "自评成绩请输入 0–100 之间的数值"))?;
    if !parsed.is_finite() || !(0.0..=100.0).contains(&parsed) {
        return Err(AppError::validation(
            "score",
            "自评成绩请输入 0–100 之间的数值",
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_activity_id(activity_id: &str) -> AppResult<String> {
    let trimmed = activity_id.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(AppError::validation("activity_id", "活动编号格式异常"));
    }
    Ok(trimmed.to_string())
}

/// 判断活动富文本是否为空：无图片且去掉标签/`&nbsp;` 后无文字即视为空。
pub fn is_blank_activity_html(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    if lower.contains("<img") {
        return false;
    }
    let mut visible = String::new();
    let mut in_tag = false;
    for ch in lower.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => visible.push(c),
            _ => {}
        }
    }
    let visible = visible
        .replace("&nbsp;", " ")
        .replace("&#160;", " ")
        .replace('\u{a0}', " ");
    visible.trim().is_empty()
}

/// 校验新增活动内容与图片文件名列表，返回 (HTML, 规范化后的图片名列表)。
pub fn validate_activity_content(
    html: &str,
    images: &[String],
) -> AppResult<(String, Vec<String>)> {
    if is_blank_activity_html(html) {
        return Err(AppError::validation("activity", "活动内容不能为空"));
    }
    if html.chars().count() > MAX_ACTIVITY_HTML_CHARS {
        return Err(AppError::validation(
            "activity",
            format!("活动内容过长（最多 {} 字符）", MAX_ACTIVITY_HTML_CHARS),
        ));
    }
    let mut cleaned: Vec<String> = Vec::new();
    for raw in images {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        if name.contains([',', '\r', '\n']) || name.chars().count() > 200 {
            return Err(AppError::validation("images", "图片列表格式异常"));
        }
        if !cleaned.iter().any(|existing| existing == name) {
            cleaned.push(name.to_string());
        }
    }
    if cleaned.len() > MAX_ACTIVITY_IMAGES {
        return Err(AppError::validation(
            "images",
            format!("图片数量过多（最多 {} 张）", MAX_ACTIVITY_IMAGES),
        ));
    }
    Ok((html.to_string(), cleaned))
}

// ──────────────────────── 图片上传 ────────────────────────

fn guess_image_mime(file_name: &str) -> Option<&'static str> {
    let ext = file_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())?;
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

fn sanitize_file_name(file_name: &str) -> String {
    let base = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        // IMGS 以逗号拼接，文件名里的 , ; 会让保存活动时校验失败。
        .filter(|c| !c.is_control() && !matches!(c, '"' | ',' | ';'))
        .take(100)
        .collect::<String>();
    if base.is_empty() {
        "image.png".to_string()
    } else {
        base
    }
}

/// 标准 Base64 解码（容忍空白、URL-safe 字符与缺少尾部 `=`）。
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            break;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xFF) as u8);
            if bits == 0 {
                buffer = 0;
            } else {
                buffer &= (1 << bits) - 1;
            }
        }
    }
    Some(out)
}

/// 解析前端传来的图片（可带 `data:<mime>;base64,` 前缀），返回 (安全文件名, 字节, MIME)。
pub fn prepare_image_upload(
    activity_id: &str,
    file_name: &str,
    data_base64: &str,
) -> AppResult<(String, Vec<u8>, &'static str)> {
    validate_activity_id(activity_id)?;
    let safe_name = sanitize_file_name(file_name);
    let mime = guess_image_mime(&safe_name).ok_or_else(|| {
        AppError::validation("file_name", "仅支持 PNG / JPG / GIF / WEBP / BMP 图片")
    })?;
    let payload = if let Some(rest) = data_base64.strip_prefix("data:") {
        rest.split_once(',').map(|(_, data)| data).unwrap_or("")
    } else {
        data_base64
    };
    if payload.len() > (MAX_IMAGE_BYTES / 3 + 2) * 4 + 64 {
        return Err(AppError::validation("image", "图片过大（最多 10 MB）"));
    }
    let bytes = decode_base64(payload)
        .ok_or_else(|| AppError::validation("image", "图片数据不是有效的 Base64"))?;
    if bytes.is_empty() {
        return Err(AppError::validation("image", "图片内容为空"));
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(AppError::validation("image", "图片过大（最多 10 MB）"));
    }
    Ok((safe_name, bytes, mime))
}

/// 构造 `uploadHuoDongImg` 的 multipart/form-data 请求体：字段 XNXQID、ID、file。
pub fn build_image_multipart(
    boundary: &str,
    term_id: &str,
    activity_id: &str,
    file_name: &str,
    mime: &str,
    bytes: &[u8],
) -> Vec<u8> {
    let filename: String = file_name
        .chars()
        .map(|c| if c == '"' || c.is_control() { '_' } else { c })
        .collect();
    let mut body = Vec::with_capacity(bytes.len() + 512);
    for (name, value) in [("XNXQID", term_id), ("ID", activity_id)] {
        body.extend_from_slice(
            format!(
                "--{}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{}\r\n",
                boundary, name, value
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",
            boundary, filename, mime
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_plan_list_and_content_fallback() {
        let value = json!([
            {"ID": "p1", "XNXQ": "2026-2027秋季学期", "CREATETIME": "2026-12-01 10:00:00", "SCORE": "4.50", "CONTENT": "计划正文"},
            {"ID": "p2", "XNXQ": "2025-2026春季学期", "CREATETIME": "2026-03-01 09:00:00", "SCORE": "0", "JH": "旧字段正文"}
        ]);
        let plans = parse_plans(&value).unwrap();
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].id, "p1");
        assert_eq!(plans[0].term_name, "2026-2027秋季学期");
        assert_eq!(plans[0].score, "4.50");
        assert_eq!(plans[0].content, "计划正文");
        assert_eq!(plans[1].content, "旧字段正文");
        assert!(parse_plans(&json!({"a": 1})).is_err());
    }

    #[test]
    fn parses_activity_list_and_flag_variants() {
        let value = json!([
            {"ID": "a1", "XNXQ": "2026-2027秋季学期", "NUM": 3, "SCORE": "8.5", "FLAG": 1},
            {"ID": "a2", "XNXQ": "2025-2026春季学期", "NUM": "0", "SCORE": null, "FLAG": "0"}
        ]);
        let items = parse_activities(&value).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].count, "3");
        assert_eq!(items[0].score, "8.5");
        assert!(items[0].flag);
        assert_eq!(items[1].score, "");
        assert!(!items[1].flag);
        assert!(truthy(Some(&json!("true"))));
        assert!(truthy(Some(&json!(true))));
        assert!(!truthy(Some(&json!(0))));
    }

    #[test]
    fn parses_score_records_and_detail_total() {
        let records = parse_score_records(&json!([
            {"ID": "s1", "XNXQID": "term1", "STUID": "stu", "XNXQ": "2025-2026春季学期", "SCORE": "67.62"}
        ]))
        .unwrap();
        assert_eq!(records[0].term_id, "term1");
        assert_eq!(records[0].score, "67.62");

        let detail = parse_score_detail(
            &json!([
                {"XH": "1", "NAME": "自觉选择", "SCORE": "10.00"},
                {"XH": "4", "NAME": "行为记录", "SCORE": "20.00"},
                {"XH": "7", "NAME": "学生自评", "SCORE": "6.00"}
            ]),
            "term1",
        )
        .unwrap();
        assert_eq!(detail.term_id, "term1");
        assert_eq!(detail.items.len(), 3);
        assert_eq!(detail.total, "36.00");
    }

    #[test]
    fn validates_plan_content() {
        assert_eq!(validate_plan_content("  每天早起  ").unwrap(), "每天早起");
        assert!(validate_plan_content("   ").is_err());
        assert!(validate_plan_content(&"字".repeat(500)).is_ok());
        assert!(validate_plan_content(&"字".repeat(501)).is_err());
    }

    #[test]
    fn validates_self_eval_score() {
        assert_eq!(validate_self_eval_score(" 95 ").unwrap(), "95");
        assert!(validate_self_eval_score("0").is_ok());
        assert!(validate_self_eval_score("100").is_ok());
        assert!(validate_self_eval_score("88.5").is_ok());
        for bad in ["", "abc", "-1", "100.1", "NaN", "inf"] {
            assert!(validate_self_eval_score(bad).is_err(), "应拒绝 {bad}");
        }
    }

    #[test]
    fn detects_blank_activity_html() {
        assert!(is_blank_activity_html(""));
        assert!(is_blank_activity_html("<p><br></p>"));
        assert!(is_blank_activity_html("<p>&nbsp;</p>"));
        assert!(!is_blank_activity_html("<p>今天参加志愿活动</p>"));
        assert!(!is_blank_activity_html(r#"<p><img src="x.png"></p>"#));
    }

    #[test]
    fn validates_activity_content_and_images() {
        let (html, images) = validate_activity_content(
            "<p>活动</p>",
            &[
                "a.png".to_string(),
                " a.png ".to_string(),
                "b.jpg".to_string(),
                "".to_string(),
            ],
        )
        .unwrap();
        assert_eq!(html, "<p>活动</p>");
        assert_eq!(images, vec!["a.png", "b.jpg"]);
        assert!(validate_activity_content("<p><br></p>", &[]).is_err());
        assert!(validate_activity_content("<p>活动</p>", &["a,b.png".to_string()]).is_err());
    }

    #[test]
    fn decodes_base64_with_data_url_prefix() {
        assert_eq!(decode_base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode_base64("aGVs bG8").unwrap(), b"hello");
        assert!(decode_base64("!!!").is_none());

        let (name, bytes, mime) = prepare_image_upload(
            "act12345",
            r"C:\fakepath\photo.PNG",
            "data:image/png;base64,aGVsbG8=",
        )
        .unwrap();
        assert_eq!(name, "photo.PNG");
        assert_eq!(bytes, b"hello");
        assert_eq!(mime, "image/png");
        assert!(prepare_image_upload("act12345", "evil.exe", "aGVsbG8=").is_err());
        assert!(prepare_image_upload("act12345", "a.png", "not-base64!!!").is_err());
    }

    #[test]
    fn builds_multipart_body_with_fields_and_file() {
        let body =
            build_image_multipart("BOUND", "term1", "act1", "a.png", "image/png", b"PNGDATA");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"XNXQID\"\r\n\r\nterm1"));
        assert!(text.contains("name=\"ID\"\r\n\r\nact1"));
        assert!(text.contains("name=\"file\"; filename=\"a.png\""));
        assert!(text.contains("Content-Type: image/png"));
        assert!(text.contains("PNGDATA"));
        assert!(text.ends_with("--BOUND--\r\n"));
    }

    #[test]
    fn file_name_drops_list_separators() {
        assert_eq!(sanitize_file_name("C:\\pics\\合影,1;a.jpg"), "合影1a.jpg");
        assert_eq!(sanitize_file_name(",,;"), "image.png");
    }
}
