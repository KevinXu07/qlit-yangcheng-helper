//! 异步生成流程（移植 `generate_all` / `regenerate_one` / `_call_batch`）。

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::json;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::ai::client::post_ai_completion_at;
use crate::ai::parse::{ai_response_content, clean_generated_field, parse_ai_json_content};
use crate::dto::AiConfig as RuntimeAiConfig;
use crate::error::{preview, AppError, AppResult, ErrorCode};
use crate::studio::engine::{
    build_batch_prompt, quality_check, template_entry, Entry, GenConfig, PlanItem, SYSTEM_PROMPT,
};
use crate::studio::pyrand::PyRandom;

#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub date: String,
    pub category: String,
    pub xwjl: String,
    pub zjfs: String,
}

pub type LogFn = Arc<dyn Fn(String) + Send + Sync>;
pub type EntryFn = Arc<dyn Fn(usize, Entry) + Send + Sync>;
pub type ProgressFn = Arc<dyn Fn(usize, usize) + Send + Sync>;

/// 批次调用抽象：真实实现走 AI Client；测试注入假实现（不访问网络）。
pub type BatchFuture<'a> =
    Pin<Box<dyn Future<Output = AppResult<Vec<(String, String)>>> + Send + 'a>>;

#[allow(clippy::too_many_arguments)]
pub trait AiBatchCaller: Send + Sync {
    fn call_batch<'a>(
        &'a self,
        items: &'a [PlanItem],
        category: &'a str,
        term_name: &'a str,
        cfg: &'a GenConfig,
        history: &'a [HistoryEntry],
        prior_digest: &'a [String],
        avoid_texts: &'a [String],
        hint: &'a str,
        temp_boost: f64,
        token: &'a CancellationToken,
    ) -> BatchFuture<'a>;
}

pub struct RealAiCaller {
    pub ai: RuntimeAiConfig,
}

fn parse_row_id(row: &serde_json::Value, fallback: usize) -> usize {
    match row.get("id") {
        Some(serde_json::Value::Number(n)) => n
            .as_i64()
            .filter(|v| *v >= 1)
            .map(|v| v as usize)
            .unwrap_or(fallback),
        Some(serde_json::Value::String(s)) => s.trim().parse::<usize>().unwrap_or(fallback),
        _ => fallback,
    }
}

impl AiBatchCaller for RealAiCaller {
    fn call_batch<'a>(
        &'a self,
        items: &'a [PlanItem],
        category: &'a str,
        term_name: &'a str,
        cfg: &'a GenConfig,
        history: &'a [HistoryEntry],
        prior_digest: &'a [String],
        avoid_texts: &'a [String],
        hint: &'a str,
        temp_boost: f64,
        token: &'a CancellationToken,
    ) -> Pin<Box<dyn Future<Output = AppResult<Vec<(String, String)>>> + Send + 'a>> {
        Box::pin(async move {
            let prompt = build_batch_prompt(
                items,
                category,
                term_name,
                cfg,
                history,
                prior_digest,
                avoid_texts,
                hint,
            );
            let messages = vec![
                json!({"role": "system", "content": SYSTEM_PROMPT}),
                json!({"role": "user", "content": prompt}),
            ];
            let temperature = (cfg.temperature() + temp_boost).min(1.15);
            let response = post_ai_completion_at(
                &self.ai,
                &messages,
                cfg.timeout_secs,
                None,
                temperature,
                token,
            )
            .await?;
            let content = ai_response_content(&response.body);
            if content.trim().is_empty() {
                let previewed = preview(&response.body, 100);
                return Err(AppError::ai(
                    ErrorCode::AiInvalidOutput,
                    format!("AI 返回缺少 entries：{}", previewed),
                ));
            }
            let data = parse_ai_json_content(&content)?;
            let rows_value = data
                .get("entries")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let rows: Vec<serde_json::Value> = if rows_value.is_array() {
                rows_value.as_array().cloned().unwrap_or_default()
            } else if data.get("XWJL").is_some() || data.get("xwjl").is_some() {
                vec![data.clone()]
            } else {
                Vec::new()
            };
            if rows.is_empty() {
                return Err(AppError::ai(
                    ErrorCode::AiInvalidOutput,
                    format!("AI 返回缺少 entries：{}", preview(&content, 100)),
                ));
            }
            let mut by_id: HashMap<usize, serde_json::Value> = HashMap::new();
            for (idx, row) in rows.iter().enumerate() {
                if row.is_object() {
                    by_id.insert(parse_row_id(row, idx + 1), row.clone());
                }
            }
            let field = |row: &serde_json::Value, keys: &[&str]| -> String {
                for key in keys {
                    if let Some(v) = row.get(*key).and_then(|v| v.as_str()) {
                        return clean_generated_field(v);
                    }
                }
                String::new()
            };
            let mut out = Vec::with_capacity(items.len());
            for i in 1..=items.len() {
                let row = by_id.get(&i).cloned().unwrap_or(serde_json::Value::Null);
                let x = field(&row, &["XWJL", "xwjl", "行为记录"]);
                let z = field(&row, &["ZJFS", "zjfs", "总结反思"]);
                out.push((x, z));
            }
            Ok(out)
        })
    }
}

fn group_by_category(plan: &[PlanItem]) -> Vec<(String, Vec<usize>)> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, item) in plan.iter().enumerate() {
        if !groups.contains_key(&item.category) {
            order.push(item.category.clone());
        }
        groups.entry(item.category.clone()).or_default().push(i);
    }
    order
        .into_iter()
        .map(|cat| {
            let idxs = groups.remove(&cat).unwrap_or_default();
            (cat, idxs)
        })
        .collect()
}

struct Shared {
    entries: Mutex<Vec<Option<Entry>>>,
    done: AtomicUsize,
}

impl Shared {
    fn others_for(
        &self,
        except: usize,
        history_pairs: &[(String, String)],
    ) -> Vec<(String, String)> {
        let guard = self.entries.lock();
        let mut out: Vec<(String, String)> = history_pairs.to_vec();
        for (j, maybe) in guard.iter().enumerate() {
            if j == except {
                continue;
            }
            if let Some(e) = maybe {
                if e.ok() {
                    out.push((e.xwjl.clone(), e.zjfs.clone()));
                }
            }
        }
        out
    }

    fn finish(
        &self,
        index: usize,
        entry: Entry,
        on_entry: &EntryFn,
        on_progress: &ProgressFn,
        total: usize,
    ) {
        {
            let mut guard = self.entries.lock();
            guard[index] = Some(entry.clone());
        }
        let done = self.done.fetch_add(1, Ordering::SeqCst) + 1;
        on_entry(index, entry);
        on_progress(done, total);
    }
}

fn make_template(plan: &[PlanItem], index: usize, why: &str, rnd: &Arc<Mutex<PyRandom>>) -> Entry {
    let mut guard = rnd.lock();
    let (x, z) = template_entry(&plan[index], &mut guard);
    drop(guard);
    Entry {
        date: plan[index].date.clone(),
        category: plan[index].category.clone(),
        xwjl: x,
        zjfs: z,
        source: "template".into(),
        similarity: 0.0,
        notes: vec![why.to_string()],
        scene: plan[index].scene.clone(),
        skip: false,
    }
}

/// 为计划逐天生成内容，返回与 plan 同序的 Entry 列表（取消时未完成条目为空或模板）。
#[allow(clippy::too_many_arguments)]
pub async fn generate_all(
    plan: &[PlanItem],
    history: &[HistoryEntry],
    cfg: &GenConfig,
    term_name: &str,
    ai: Option<Arc<dyn AiBatchCaller>>,
    token: &CancellationToken,
    on_log: &LogFn,
    on_entry: &EntryFn,
    on_progress: &ProgressFn,
) -> Vec<Entry> {
    let total = plan.len();
    let shared = Arc::new(Shared {
        entries: Mutex::new(vec![None; total]),
        done: AtomicUsize::new(0),
    });
    let rnd = Arc::new(Mutex::new(PyRandom::new(cfg.seed.unwrap_or(0))));
    let history_pairs: Vec<(String, String)> = history
        .iter()
        .filter(|h| !h.xwjl.is_empty())
        .map(|h| (h.xwjl.clone(), h.zjfs.clone()))
        .collect();

    let ai_enabled = ai.is_some();
    if !ai_enabled {
        on_log("⚠ 未配置 AI，全部使用本地模板（内容会比较朴素）".into());
        for i in 0..total {
            let e = make_template(plan, i, "未配置 AI，使用模板", &rnd);
            shared.finish(i, e, on_entry, on_progress, total);
        }
        return take_entries(&shared, plan, token, &rnd);
    }

    let ai_caller: Arc<dyn AiBatchCaller> = ai.expect("ai checked");
    let semaphore = Arc::new(Semaphore::new(cfg.workers.max(1)));
    let groups = group_by_category(plan);
    let mut handles = Vec::new();

    for (cat, idxs) in groups {
        let semaphore = semaphore.clone();
        let shared = shared.clone();
        let rnd = rnd.clone();
        let on_log = on_log.clone();
        let on_entry = on_entry.clone();
        let on_progress = on_progress.clone();
        let history_pairs = history_pairs.clone();
        let token = token.clone();
        let cfg_owned = cfg.clone();
        let term_name_owned = term_name.to_string();
        let plan_owned: Vec<PlanItem> = plan.to_vec();
        let history_owned: Vec<HistoryEntry> = history.to_vec();
        // SAFETY: ai_caller 的生命周期由调用方保证覆盖本函数（同一 async 栈内 join）。
        let ai_caller = ai_caller.clone();
        handles.push(tokio::spawn(async move {
            let _permit = semaphore.acquire().await;
            run_group(
                &cat,
                &idxs,
                &plan_owned,
                &history_owned,
                &history_pairs,
                &cfg_owned,
                &term_name_owned,
                ai_caller.as_ref(),
                &token,
                &shared,
                &rnd,
                &on_log,
                &on_entry,
                &on_progress,
            )
            .await;
        }));
    }
    for handle in handles {
        let _ = handle.await;
    }
    take_entries(&shared, plan, token, &rnd)
}

fn take_entries(
    shared: &Shared,
    plan: &[PlanItem],
    token: &CancellationToken,
    rnd: &Arc<Mutex<PyRandom>>,
) -> Vec<Entry> {
    let mut guard = shared.entries.lock();
    let mut out: Vec<Entry> = Vec::with_capacity(plan.len());
    for (i, item) in plan.iter().enumerate() {
        match guard[i].take() {
            Some(e) => out.push(e),
            None => {
                if token.is_cancelled() {
                    out.push(Entry::new(item.date.clone(), item.category.clone()));
                } else {
                    out.push(make_template(plan, i, "已取消或未生成", rnd));
                }
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
async fn run_group(
    cat: &str,
    idxs: &[usize],
    plan: &[PlanItem],
    history: &[HistoryEntry],
    history_pairs: &[(String, String)],
    cfg: &GenConfig,
    term_name: &str,
    ai: &dyn AiBatchCaller,
    token: &CancellationToken,
    shared: &Arc<Shared>,
    rnd: &Arc<Mutex<PyRandom>>,
    on_log: &LogFn,
    on_entry: &EntryFn,
    on_progress: &ProgressFn,
) {
    let total = plan.len();
    let mut prior: Vec<String> = Vec::new();
    let mut start = 0;
    while start < idxs.len() {
        if token.is_cancelled() {
            return;
        }
        let end = (start + cfg.batch_size.max(1)).min(idxs.len());
        let chunk = &idxs[start..end];
        let items: Vec<PlanItem> = chunk.iter().map(|i| plan[*i].clone()).collect();
        if chunk.len() > 1 {
            on_log(format!(
                "「{}」生成 {} 天：{} … {}",
                cat,
                chunk.len(),
                items[0].date,
                items[items.len() - 1].date
            ));
        } else {
            on_log(format!("「{}」生成 1 天：{}", cat, items[0].date));
        }

        let pairs = match ai
            .call_batch(
                &items,
                cat,
                term_name,
                cfg,
                history,
                &prior,
                &[],
                "",
                0.0,
                token,
            )
            .await
        {
            Ok(pairs) => pairs,
            Err(err) => {
                if err.code == ErrorCode::Cancelled {
                    return;
                }
                let msg = preview(&err.message, 180);
                on_log(format!("  ⚠ 「{}」本批失败：{}", cat, msg));
                for &i in chunk {
                    if token.is_cancelled() {
                        return;
                    }
                    let e = make_template(plan, i, &format!("AI 失败，使用模板：{}", msg), rnd);
                    shared.finish(i, e, on_entry, on_progress, total);
                }
                start = end;
                continue;
            }
        };

        for (k, &i) in chunk.iter().enumerate() {
            if token.is_cancelled() {
                return;
            }
            let (x, z) = pairs.get(k).cloned().unwrap_or_default();
            let mut best = Entry {
                xwjl: x,
                zjfs: z,
                scene: plan[i].scene.clone(),
                ..Entry::new(plan[i].date.clone(), plan[i].category.clone())
            };
            let mut avoid: Vec<String>;
            let mut rewrite_failed = false;
            for attempt in 0..=cfg.max_retries {
                let others = shared.others_for(i, history_pairs);
                let (hard, soft) = quality_check(&mut best, &plan[i], cfg, &others);
                if hard.is_empty() {
                    best.notes = soft;
                    break;
                }
                if attempt == cfg.max_retries || token.is_cancelled() {
                    let mut notes = vec![format!("仍有问题：{}", hard.join("；"))];
                    notes.extend(soft);
                    best.notes = notes;
                    break;
                }
                on_log(format!(
                    "  ↻ {} 重写（{}）",
                    plan[i].date,
                    preview(&hard.join("；"), 40)
                ));
                avoid = if best.xwjl.is_empty() {
                    Vec::new()
                } else {
                    vec![best.xwjl.chars().take(80).collect()]
                };
                let single = vec![plan[i].clone()];
                match ai
                    .call_batch(
                        &single,
                        cat,
                        term_name,
                        cfg,
                        history,
                        &prior,
                        &avoid,
                        "",
                        0.1 * (attempt as f64 + 1.0),
                        token,
                    )
                    .await
                {
                    Ok(mut rows) => {
                        let (nx, nz) = rows.pop().unwrap_or_default();
                        let mut cand = Entry {
                            xwjl: nx,
                            zjfs: nz,
                            scene: plan[i].scene.clone(),
                            ..Entry::new(plan[i].date.clone(), plan[i].category.clone())
                        };
                        let others2 = shared.others_for(i, history_pairs);
                        let (ch, _) = quality_check(&mut cand, &plan[i], cfg, &others2);
                        if ch.len() <= hard.len() || cand.similarity < best.similarity {
                            best = cand;
                        }
                    }
                    Err(err) => {
                        on_log(format!("    重写失败：{}", preview(&err.message, 120)));
                        rewrite_failed = true;
                        break;
                    }
                }
            }
            if rewrite_failed {
                // 重写请求失败且保留的是带硬伤的旧稿：必须标注，否则不会进「需留意」。
                best.notes
                    .insert(0, "重写失败，已保留上一版内容".to_string());
            }
            if !best.ok() {
                best = make_template(plan, i, "AI 返回内容为空，使用模板", rnd);
            }
            prior.push(best.xwjl.clone());
            shared.finish(i, best, on_entry, on_progress, total);
        }
        start = end;
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn regenerate_one(
    index: usize,
    plan: &mut [PlanItem],
    entries: &[Entry],
    history: &[HistoryEntry],
    cfg: &GenConfig,
    term_name: &str,
    hint: &str,
    ai: Option<&dyn AiBatchCaller>,
    token: &CancellationToken,
) -> Entry {
    let Some(item) = plan.get_mut(index) else {
        return Entry::new(String::new(), String::new());
    };
    item.scene.clear();
    item.voice.clear();
    item.opener.clear();
    item.angle.clear();
    let reroll_seed = {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        now_ms & 0xFF_FFFF
    };
    let single = vec![item.clone()];
    let mut rerolled = single;
    crate::studio::engine::enrich_plan(&mut rerolled, cfg, Some(reroll_seed));
    plan[index] = rerolled.into_iter().next().expect("single item");
    let item = plan[index].clone();

    let mut others: Vec<(String, String)> = history
        .iter()
        .filter(|h| !h.xwjl.is_empty())
        .map(|h| (h.xwjl.clone(), h.zjfs.clone()))
        .collect();
    for (j, e) in entries.iter().enumerate() {
        if j != index && e.ok() {
            others.push((e.xwjl.clone(), e.zjfs.clone()));
        }
    }
    let avoid: Vec<String> = match entries.get(index) {
        Some(e) if e.ok() => vec![e.xwjl.chars().take(80).collect()],
        _ => Vec::new(),
    };
    let digest: Vec<String> = entries
        .iter()
        .enumerate()
        .filter(|(j, e)| *j != index && e.ok() && e.category == item.category)
        .map(|(_, e)| e.xwjl.clone())
        .collect();

    let template_fallback = |last_err: &str| -> Entry {
        let mut rnd = PyRandom::new(reroll_seed.wrapping_add(1));
        let (x, z) = template_entry(&item, &mut rnd);
        let notes = if last_err.is_empty() {
            vec!["使用模板".to_string()]
        } else {
            vec![format!("AI 失败，使用模板：{}", last_err)]
        };
        Entry {
            xwjl: x,
            zjfs: z,
            source: "template".into(),
            scene: item.scene.clone(),
            notes,
            ..Entry::new(item.date.clone(), item.category.clone())
        }
    };

    let Some(ai) = ai else {
        return template_fallback("");
    };

    let mut best: Option<Entry> = None;
    let mut last_err = String::new();
    for attempt in 0..=cfg.max_retries {
        if token.is_cancelled() {
            break;
        }
        let single = vec![item.clone()];
        let result = ai
            .call_batch(
                &single,
                &item.category,
                term_name,
                cfg,
                history,
                &digest,
                &avoid,
                hint,
                0.05 * attempt as f64,
                token,
            )
            .await;
        let (nx, nz) = match result {
            Ok(mut rows) => rows.pop().unwrap_or_default(),
            Err(err) => {
                last_err = preview(&err.message, 180);
                continue;
            }
        };
        let mut cand = Entry {
            xwjl: nx,
            zjfs: nz,
            scene: item.scene.clone(),
            ..Entry::new(item.date.clone(), item.category.clone())
        };
        let (hard, soft) = quality_check(&mut cand, &item, cfg, &others);
        let mut notes: Vec<String> = Vec::new();
        if !hard.is_empty() {
            notes.push(format!("仍有问题：{}", hard.join("；")));
        }
        notes.extend(soft);
        cand.notes = notes;
        let replace = match &best {
            None => true,
            Some(current) => hard.is_empty() || cand.similarity < current.similarity,
        };
        if replace {
            best = Some(cand);
        }
        if hard.is_empty() {
            break;
        }
    }
    match best {
        Some(entry) if entry.ok() => entry,
        _ => template_fallback(&last_err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::engine::{build_plan as engine_build_plan, enrich_plan, PlanStrategy};

    struct FakeCaller {
        counter: std::sync::Mutex<usize>,
        calls: std::sync::Mutex<usize>,
    }

    fn fake_texts(idx: usize) -> (String, String) {
        let topics = [
            "擦黑板",
            "整理图书馆座位",
            "帮同学带早餐",
            "宿舍扫地",
            "扶正共享单车",
            "给室友打热水",
            "洗衣服换床单",
            "整理书架",
            "食堂回收餐盘",
            "慢跑锻炼",
        ];
        let topic = topics[idx % topics.len()];
        let x = format!(
            "第{}天我{}，过程里有点小插曲但还是认真做完了，之后又回头检查了一遍，顺手把周围也收拾干净，大家都觉得挺好。",
            idx, topic
        );
        let z = format!("第{}次做这件事，我发现自己还有些小毛病，后续要继续改进，做得更自然一些，心里也踏实不少。", idx);
        (x.repeat(2), z.repeat(2))
    }

    impl AiBatchCaller for FakeCaller {
        fn call_batch<'a>(
            &'a self,
            items: &'a [PlanItem],
            _category: &'a str,
            _term_name: &'a str,
            _cfg: &'a GenConfig,
            _history: &'a [HistoryEntry],
            _prior_digest: &'a [String],
            _avoid_texts: &'a [String],
            _hint: &'a str,
            _temp_boost: f64,
            _token: &'a CancellationToken,
        ) -> Pin<Box<dyn Future<Output = AppResult<Vec<(String, String)>>> + Send + 'a>> {
            Box::pin(async move {
                *self.calls.lock().unwrap() += 1;
                let mut out = Vec::new();
                for _ in items {
                    let idx = {
                        let mut guard = self.counter.lock().unwrap();
                        let v = *guard;
                        *guard += 1;
                        v
                    };
                    out.push(fake_texts(idx));
                }
                Ok(out)
            })
        }
    }

    fn enriched_plan() -> Vec<PlanItem> {
        let cfg = GenConfig::default();
        let mut dates = Vec::new();
        let start = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        for i in 0..8 {
            dates.push(start + chrono::Duration::days(i));
        }
        let mut plan = engine_build_plan(
            &dates,
            &["A".into(), "B".into(), "C".into()],
            &std::collections::HashMap::new(),
            PlanStrategy::Rotate,
            None,
            Some(2),
        );
        enrich_plan(&mut plan, &cfg, Some(11));
        plan
    }

    #[tokio::test]
    async fn generate_all_happy_path() {
        let cfg = GenConfig {
            batch_size: 3,
            workers: 2,
            ..GenConfig::default()
        };
        let plan = enriched_plan();
        let fake = FakeCaller {
            counter: std::sync::Mutex::new(0),
            calls: std::sync::Mutex::new(0),
        };
        let token = CancellationToken::new();
        let entries_seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen_clone = entries_seen.clone();
        let on_entry: EntryFn = Arc::new(move |_, _| {
            seen_clone.fetch_add(1, Ordering::SeqCst);
        });
        let on_log: LogFn = Arc::new(|_| {});
        let on_progress: ProgressFn = Arc::new(|_, _| {});
        let result = generate_all(
            &plan,
            &[],
            &cfg,
            "2026秋",
            Some(Arc::new(fake)),
            &token,
            &on_log,
            &on_entry,
            &on_progress,
        )
        .await;
        assert_eq!(result.len(), 8);
        assert_eq!(entries_seen.load(Ordering::SeqCst), 8);
        assert!(result.iter().all(|e| e.ok()));
        assert!(result.iter().all(|e| e.source == "ai"));
    }

    #[tokio::test]
    async fn generate_all_without_ai_uses_template() {
        let cfg = GenConfig::default();
        let plan = enriched_plan();
        let token = CancellationToken::new();
        let on_log: LogFn = Arc::new(|_| {});
        let on_entry: EntryFn = Arc::new(|_, _| {});
        let on_progress: ProgressFn = Arc::new(|_, _| {});
        let result = generate_all(
            &plan,
            &[],
            &cfg,
            "",
            None,
            &token,
            &on_log,
            &on_entry,
            &on_progress,
        )
        .await;
        assert_eq!(result.len(), 8);
        assert!(result.iter().all(|e| e.source == "template"));
        assert!(result.iter().all(|e| e.ok()));
    }
}
