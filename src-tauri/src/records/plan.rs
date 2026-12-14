//! 填写计划：日期范围、类别轮转、已填过滤、用户素材匹配。
//!
//! 全部是纯函数，便于离线测试。

use std::collections::{HashMap, HashSet};

use chrono::{Datelike, NaiveDate, Weekday};

use crate::dto::{CampusRecord, FillOptions};
use crate::error::{AppError, AppResult};

pub const MAX_RANGE_DAYS: i64 = 180;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedDay {
    pub rq: String,
    pub category: String,
    pub existing_id: Option<String>,
    pub notes: String,
    pub reflection: String,
}

fn parse_date(value: &str, field: &str) -> AppResult<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").map_err(|_| {
        AppError::validation(field, format!("日期格式应为 YYYY-MM-DD，收到：{}", value))
    })
}

/// 解析排除日期：支持逗号、分号、空格、换行分隔。
pub fn parse_exclude_dates(raw: &[String]) -> AppResult<HashSet<String>> {
    let mut out = HashSet::new();
    for chunk in raw {
        for part in chunk.split([',', ';', '，', '；', ' ', '\n', '\r', '\t']) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let date = parse_date(part, "exclude_dates")?;
            out.insert(date.format("%Y-%m-%d").to_string());
        }
    }
    Ok(out)
}

/// 仅做参数级校验（不需要访问校园服务器）。
pub fn validate_options(options: &FillOptions) -> AppResult<(NaiveDate, NaiveDate)> {
    if options.start.trim().is_empty() || options.end.trim().is_empty() {
        return Err(AppError::validation("start", "请选择开始和结束日期"));
    }
    let start = parse_date(&options.start, "start")?;
    let end = parse_date(&options.end, "end")?;
    if start > end {
        return Err(AppError::validation("start", "开始日期不能晚于结束日期"));
    }
    let days = (end - start).num_days() + 1;
    if days > MAX_RANGE_DAYS {
        return Err(AppError::validation(
            "end",
            format!("日期范围最多 {} 天，当前为 {} 天", MAX_RANGE_DAYS, days),
        ));
    }
    match options.category_mode.as_str() {
        "fixed" if options.fixed_category.trim().is_empty() => {
            return Err(AppError::validation("fixed_category", "请选择固定类别"));
        }
        "rotate-subset" if options.categories.is_empty() => {
            return Err(AppError::validation("categories", "请至少选择一个轮转类别"));
        }
        _ => {}
    }
    if !(0.0..=60.0).contains(&options.submit_interval) {
        return Err(AppError::validation(
            "submit_interval",
            "提交间隔应在 0-60 秒之间",
        ));
    }
    if options.retry > 5 {
        return Err(AppError::validation("retry", "重试次数最多 5 次"));
    }
    parse_exclude_dates(&options.exclude_dates)?;
    let mut seen: HashSet<String> = HashSet::new();
    for entry in &options.per_date {
        if entry.date.trim().is_empty() {
            return Err(AppError::validation("per_date", "按日素材缺少日期"));
        }
        let date = parse_date(&entry.date, "per_date")?;
        if date < start || date > end {
            return Err(AppError::validation(
                "per_date",
                format!(
                    "按日素材日期 {} 不在所选范围内（{} 至 {}）",
                    entry.date.trim(),
                    start,
                    end
                ),
            ));
        }
        if !seen.insert(date.format("%Y-%m-%d").to_string()) {
            return Err(AppError::validation(
                "per_date",
                format!("按日素材日期 {} 重复，请合并为一条", entry.date.trim()),
            ));
        }
    }
    Ok((start, end))
}

/// 估算总天数（不含已填记录信息，仅用于任务启动时的初始 total）。
pub fn estimate_total(options: &FillOptions) -> AppResult<u32> {
    let (start, end) = validate_options(options)?;
    let excluded = parse_exclude_dates(&options.exclude_dates)?;
    let mut count = 0u32;
    let mut cursor = start;
    while cursor <= end {
        let rq = cursor.format("%Y-%m-%d").to_string();
        let is_weekend = matches!(cursor.weekday(), Weekday::Sat | Weekday::Sun);
        if !(options.skip_weekend && is_weekend) && !excluded.contains(&rq) {
            count += 1;
        }
        cursor += chrono::Duration::days(1);
    }
    Ok(count)
}

/// 依据服务器类别与已填记录，生成待填计划。
pub fn build_plan(
    options: &FillOptions,
    server_categories: &[String],
    records: &[CampusRecord],
) -> AppResult<Vec<PlannedDay>> {
    let (start, end) = validate_options(options)?;
    let excluded = parse_exclude_dates(&options.exclude_dates)?;

    let rotation: Vec<String> = match options.category_mode.as_str() {
        "fixed" => vec![options.fixed_category.trim().to_string()],
        "rotate-subset" => options
            .categories
            .iter()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect(),
        _ => server_categories.to_vec(),
    };
    if rotation.is_empty() {
        return Err(AppError::campus("服务器未返回可用类别，无法生成计划"));
    }

    let existing: HashMap<String, &CampusRecord> = records
        .iter()
        .map(|record| (record.rq.clone(), record))
        .collect();

    let per_date: HashMap<String, &crate::dto::DateMaterial> = options
        .per_date
        .iter()
        .filter(|entry| !entry.date.trim().is_empty())
        .map(|entry| (entry.date.trim().to_string(), entry))
        .collect();

    let mut days = Vec::new();
    let mut cursor = start;
    while cursor <= end {
        let rq = cursor.format("%Y-%m-%d").to_string();
        let is_weekend = matches!(cursor.weekday(), Weekday::Sat | Weekday::Sun);
        if options.skip_weekend && is_weekend {
            cursor += chrono::Duration::days(1);
            continue;
        }
        if excluded.contains(&rq) {
            cursor += chrono::Duration::days(1);
            continue;
        }

        let record = existing.get(&rq);
        if !options.force_override && record.is_some() {
            cursor += chrono::Duration::days(1);
            continue;
        }

        let override_entry = per_date.get(&rq);
        let category = override_entry
            .map(|entry| entry.category.trim())
            .filter(|c| !c.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                // 与旧版一致：按日期序号轮转。chrono 的 num_days_from_ce 与
                // Python date.toordinal() 相同（0001-01-01 同为 1），不能再 +1。
                let ordinal = cursor.num_days_from_ce() as usize;
                rotation[ordinal % rotation.len()].clone()
            });

        let notes = override_entry
            .map(|entry| entry.notes.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(options.notes.trim())
            .to_string();
        let reflection = override_entry
            .map(|entry| entry.reflection.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(options.reflections.trim())
            .to_string();

        days.push(PlannedDay {
            rq,
            category,
            existing_id: record.map(|r| r.id.clone()).filter(|id| !id.is_empty()),
            notes,
            reflection,
        });
        cursor += chrono::Duration::days(1);
    }
    Ok(days)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(start: &str, end: &str) -> FillOptions {
        FillOptions {
            start: start.into(),
            end: end.into(),
            notes: "参加活动".into(),
            reflections: "有所收获".into(),
            ..Default::default()
        }
    }

    fn record(rq: &str, id: &str) -> CampusRecord {
        CampusRecord {
            id: id.into(),
            rq: rq.into(),
            category: "旧类别".into(),
            xwjl: "旧记录".into(),
            zjfs: "旧反思".into(),
        }
    }

    #[test]
    fn validates_range_and_order() {
        assert!(validate_options(&options("2026-06-02", "2026-06-01")).is_err());
        assert!(validate_options(&options("2026-06-01", "2026-06-01")).is_ok());
        assert!(validate_options(&options("2026-13-01", "2026-12-01")).is_err());
    }

    #[test]
    fn rejects_oversized_range() {
        let err = validate_options(&options("2025-01-01", "2026-01-01")).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Validation);
    }

    #[test]
    fn builds_daily_plan_with_categories() {
        let categories = vec!["A".to_string(), "B".to_string(), "C".to_string()];
        let plan = build_plan(&options("2026-06-01", "2026-06-03"), &categories, &[]).unwrap();
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[0].rq, "2026-06-01");
        assert!(categories.contains(&plan[0].category));
        assert_eq!(plan[0].notes, "参加活动");
    }

    #[test]
    fn skips_filled_dates_unless_override() {
        let categories = vec!["A".into()];
        let records = vec![record("2026-06-02", "42")];
        let plan = build_plan(&options("2026-06-01", "2026-06-03"), &categories, &records).unwrap();
        assert_eq!(plan.len(), 2);
        assert!(plan.iter().all(|day| day.rq != "2026-06-02"));

        let mut opts = options("2026-06-01", "2026-06-03");
        opts.force_override = true;
        let plan = build_plan(&opts, &categories, &records).unwrap();
        assert_eq!(plan.len(), 3);
        let day = plan.iter().find(|d| d.rq == "2026-06-02").unwrap();
        assert_eq!(day.existing_id.as_deref(), Some("42"));
    }

    #[test]
    fn skips_weekends_and_excluded_dates() {
        let categories = vec!["A".into()];
        let mut opts = options("2026-06-01", "2026-06-07"); // 周一..周日
        opts.skip_weekend = true;
        opts.exclude_dates = vec!["2026-06-03".into()];
        let plan = build_plan(&opts, &categories, &[]).unwrap();
        let dates: Vec<&str> = plan.iter().map(|d| d.rq.as_str()).collect();
        assert_eq!(
            dates,
            vec!["2026-06-01", "2026-06-02", "2026-06-04", "2026-06-05"]
        );
    }

    #[test]
    fn per_date_material_overrides_shared() {
        let categories = vec!["A".into()];
        let mut opts = options("2026-06-01", "2026-06-02");
        opts.per_date = vec![crate::dto::DateMaterial {
            date: "2026-06-02".into(),
            notes: "单独素材".into(),
            reflection: "单独反思".into(),
            category: "B".into(),
        }];
        let plan = build_plan(&opts, &categories, &[]).unwrap();
        let day = plan.iter().find(|d| d.rq == "2026-06-02").unwrap();
        assert_eq!(day.notes, "单独素材");
        assert_eq!(day.reflection, "单独反思");
        assert_eq!(day.category, "B");
        let first = plan.iter().find(|d| d.rq == "2026-06-01").unwrap();
        assert_eq!(first.notes, "参加活动");
    }

    #[test]
    fn fixed_category_is_used() {
        let mut opts = options("2026-06-01", "2026-06-01");
        opts.category_mode = "fixed".into();
        opts.fixed_category = "诚实守信".into();
        let plan = build_plan(&opts, &["A".into()], &[]).unwrap();
        assert_eq!(plan[0].category, "诚实守信");
    }

    #[test]
    fn rejects_duplicate_and_out_of_range_per_date() {
        let mut opts = options("2026-06-01", "2026-06-02");
        opts.per_date = vec![
            crate::dto::DateMaterial {
                date: "2026-06-01".into(),
                notes: "一".into(),
                ..Default::default()
            },
            crate::dto::DateMaterial {
                date: "2026-06-01".into(),
                notes: "二".into(),
                ..Default::default()
            },
        ];
        assert!(validate_options(&opts).is_err());

        opts.per_date = vec![crate::dto::DateMaterial {
            date: "2026-06-09".into(),
            notes: "范围外".into(),
            ..Default::default()
        }];
        assert!(validate_options(&opts).is_err());
    }

    #[test]
    fn rotation_matches_python_ordinal() {
        // Python: date(2026,6,1).toordinal() == 739768，% 3 == 1 → 第二个类别。
        let categories = vec!["A".to_string(), "B".to_string(), "C".to_string()];
        let plan = build_plan(&options("2026-06-01", "2026-06-01"), &categories, &[]).unwrap();
        assert_eq!(plan[0].category, "B");
    }

    #[test]
    fn empty_material_still_planned() {
        let mut opts = options("2026-06-01", "2026-06-01");
        opts.notes = String::new();
        let plan = build_plan(&opts, &["A".into()], &[]).unwrap();
        assert!(plan[0].notes.is_empty());
    }

    #[test]
    fn parse_exclude_dates_supports_multiple_separators() {
        let parsed =
            parse_exclude_dates(&["2026-06-01,2026-06-02，2026-06-03\n2026-06-04".into()]).unwrap();
        assert_eq!(parsed.len(), 4);
        assert!(parsed.contains("2026-06-04"));
    }
}
