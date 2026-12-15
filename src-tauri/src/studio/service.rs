//! 工作台服务：五阶段状态机（计划→生成→审阅→提交→结果）、快照加载
//! （真实校园 / 示例模式）、后台生成与提交任务。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::{Datelike, NaiveDate};
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

use crate::auth::service::AuthService;
use crate::campus;
use crate::dto::{AppSettings, CampusRecord};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::logging::redact;
use crate::secrets::SecretVault;
use crate::studio::engine::{
    build_plan, enrich_plan, history_from_records, summarize_term, PlanItem, PlanStrategy, TermStat,
};
use crate::studio::generate::{
    generate_all, regenerate_one, EntryFn, HistoryEntry, LogFn, ProgressFn, RealAiCaller,
};
use crate::studio::pyrand::PyRandom;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Config,
    Generating,
    Review,
    Submitting,
    Done,
}

impl Stage {
    pub fn key(self) -> &'static str {
        match self {
            Stage::Config => "config",
            Stage::Generating => "generating",
            Stage::Review => "review",
            Stage::Submitting => "submitting",
            Stage::Done => "done",
        }
    }
}

#[derive(Debug, Clone)]
pub struct InternalSnapshot {
    pub student_name: String,
    pub term_id: String,
    pub term_name: String,
    pub categories: Vec<String>,
    pub records: Vec<CampusRecord>,
    pub history: Vec<HistoryEntry>,
    pub stats: Vec<TermStat>,
    pub demo: bool,
}

#[derive(Debug, Clone)]
pub struct StudioSummary {
    pub ok: usize,
    pub fail: usize,
    pub skip: usize,
}

#[derive(Debug, Clone)]
pub struct StudioInputs {
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub skip_weekend: bool,
    pub override_existing: bool,
    pub strategy: PlanStrategy,
    pub chosen: Vec<String>,
    pub manual_overrides: HashMap<String, String>,
    pub excluded: HashSet<String>,
    pub reseed: u32,
}

/// 工作台状态代际：每次新建 StudioState（切换账号/示例模式/重置）递增。
/// 后台任务开始时记下当前代际，每次写回前比对；代际不一致说明状态已被新账号
/// 的状态替换（cancel_all 只停任务、不阻止其收尾写回），必须丢弃旧任务结果，
/// 防止旧账号生成/提交内容灌进新账号条目、把阶段切到 Review/Done。
static NEXT_STUDIO_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub struct StudioState {
    pub epoch: u64,
    pub stage: Stage,
    pub inputs: StudioInputs,
    pub plan: Vec<PlanItem>,
    pub entries: Vec<crate::studio::Entry>,
    pub edited: Vec<bool>,
    pub submit_status: Vec<String>,
    pub submit_errors: Vec<String>,
    pub rewriting: HashSet<usize>,
    pub summary: Option<StudioSummary>,
    pub snapshot: Option<InternalSnapshot>,
    pub snapshot_error: String,
    pub gen_token: Option<CancellationToken>,
    pub sub_token: Option<CancellationToken>,
    pub demo_submit_count: usize,
}

impl StudioState {
    pub fn new(settings: &AppSettings) -> Self {
        let today = chrono::Local::now().date_naive();
        Self {
            epoch: NEXT_STUDIO_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            stage: Stage::Config,
            inputs: StudioInputs {
                start: today - chrono::Duration::days(13),
                end: today,
                skip_weekend: settings.skip_weekend,
                override_existing: false,
                strategy: PlanStrategy::Balance,
                chosen: Vec::new(),
                manual_overrides: HashMap::new(),
                excluded: HashSet::new(),
                reseed: 0,
            },
            plan: Vec::new(),
            entries: Vec::new(),
            edited: Vec::new(),
            submit_status: Vec::new(),
            submit_errors: Vec::new(),
            rewriting: HashSet::new(),
            summary: None,
            snapshot: None,
            snapshot_error: String::new(),
            gen_token: None,
            sub_token: None,
            demo_submit_count: 0,
        }
    }

    /// 取消进行中的生成/提交（账号切换、重置状态前调用，防止旧任务继续写旧账号）。
    pub fn cancel_all(&mut self) {
        if let Some(token) = self.gen_token.take() {
            token.cancel();
        }
        if let Some(token) = self.sub_token.take() {
            token.cancel();
        }
    }

    pub fn seed(&self) -> u64 {
        let base = format!(
            "{}|{}|{}|{}",
            self.inputs.start,
            self.inputs.end,
            self.inputs.strategy.key(),
            self.inputs.reseed
        );
        let mut h: u64 = 0;
        for ch in base.chars() {
            h = (h.wrapping_mul(131).wrapping_add(ch as u64)) & 0x7fff_ffff;
        }
        h
    }

    pub fn filled_map(&self) -> HashMap<String, CampusRecord> {
        let mut out = HashMap::new();
        if let Some(snap) = &self.snapshot {
            for rec in &snap.records {
                if !rec.rq.is_empty() && !out.contains_key(&rec.rq) {
                    out.insert(rec.rq.clone(), rec.clone());
                }
            }
        }
        out
    }

    pub fn compute_days(&self) -> Vec<NaiveDate> {
        let filled = self.filled_map();
        let mut days = Vec::new();
        let mut d = self.inputs.start;
        while d <= self.inputs.end {
            let iso = d.format("%Y-%m-%d").to_string();
            if self.inputs.excluded.contains(&iso) {
                d += chrono::Duration::days(1);
                continue;
            }
            if !self.inputs.override_existing && filled.contains_key(&iso) {
                d += chrono::Duration::days(1);
                continue;
            }
            if self.inputs.skip_weekend && d.weekday().num_days_from_monday() >= 5 {
                d += chrono::Duration::days(1);
                continue;
            }
            days.push(d);
            d += chrono::Duration::days(1);
        }
        days
    }

    pub fn validation_error(&self) -> Option<String> {
        let today = chrono::Local::now().date_naive();
        if self.inputs.start > self.inputs.end {
            return Some("开始日期不能晚于结束日期".into());
        }
        if self.inputs.end > today {
            return Some("结束日期不能晚于今天".into());
        }
        if self.inputs.start > today {
            return Some("开始日期不能晚于今天".into());
        }
        if matches!(
            self.inputs.strategy,
            PlanStrategy::Fixed | PlanStrategy::Subset
        ) && self.inputs.chosen.is_empty()
        {
            return Some("先选至少一个类别".into());
        }
        if self.compute_days().is_empty() {
            return Some("这段时间没有需要填的日子".into());
        }
        None
    }

    /// Config 阶段按当前计划重置条目，保证计划与条目同序同长。
    fn reset_entries_for_plan(&mut self) {
        if self.stage != Stage::Config {
            return;
        }
        self.entries = self
            .plan
            .iter()
            .map(|p| crate::studio::Entry::new(p.date.clone(), p.category.clone()))
            .collect();
        self.edited = vec![false; self.plan.len()];
        self.submit_status = vec![String::new(); self.plan.len()];
        self.submit_errors = vec![String::new(); self.plan.len()];
        self.summary = None;
    }

    pub fn build_plan(&mut self) {
        let Some(snap) = &self.snapshot else {
            self.plan = Vec::new();
            self.reset_entries_for_plan();
            return;
        };
        let days = self.compute_days();
        if days.is_empty() || snap.categories.is_empty() {
            self.plan = Vec::new();
            self.reset_entries_for_plan();
            return;
        }
        let existing: HashMap<String, i64> = snap
            .stats
            .iter()
            .map(|s| (s.category.clone(), s.count as i64))
            .collect();
        let mut plan = build_plan(
            &days,
            &snap.categories,
            &existing,
            self.inputs.strategy,
            Some(&self.inputs.chosen),
            Some(self.seed()),
        );
        for item in plan.iter_mut() {
            if let Some(cat) = self.inputs.manual_overrides.get(&item.date) {
                item.category = cat.clone();
                item.manual_category = true;
            }
        }
        self.plan = plan;
        self.reset_entries_for_plan();
    }

    pub fn attention_indices(&self, threshold: f64) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            if !e.ok() || e.source == "template" || !e.notes.is_empty() || e.similarity >= threshold
            {
                out.push(i);
            }
        }
        out
    }
}

#[derive(Clone)]
pub struct SvcCtx {
    pub auth: AuthService,
    pub vault: SecretVault,
    pub settings: AppSettings,
    pub demo: bool,
    pub state: Arc<tokio::sync::Mutex<StudioState>>,
}

pub fn emit_studio(app: &AppHandle, event: &crate::dto::StudioEvent) {
    let _ = app.emit("qlit://studio", event);
}

fn stage_event(stage: Stage) -> crate::dto::StudioEvent {
    crate::dto::StudioEvent {
        event_type: "stage".into(),
        stage: Some(stage.key().to_string()),
        index: None,
        done: None,
        total: None,
        text: None,
        error: None,
        summary: None,
    }
}

/// 同步清理错误文本（对齐原版 sanitize_error：去 HTML、压空白、脱敏、截断）。
pub fn sanitize_error(text: &str) -> String {
    let without_tags = strip_html_tags(text);
    redact(
        without_tags
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim(),
    )
    .chars()
    .take(160)
    .collect()
}

fn strip_html_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for ch in text.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ => {
                if !in_tag {
                    out.push(ch);
                }
            }
        }
    }
    out
}

pub fn is_auth_error(msg: &str) -> bool {
    let m = msg.to_lowercase();
    if m.starts_with("网络") {
        return false;
    }
    [
        "session", "鉴权", "过期", "登录", "auth", "401", "403", "sso", "短 jwt", "长 jwt",
    ]
    .iter()
    .any(|k| m.contains(k))
}

// ──────────────────────── 快照加载 ────────────────────────

pub async fn load_internal_snapshot(ctx: &SvcCtx) -> AppResult<InternalSnapshot> {
    if ctx.demo {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        return Ok(demo_snapshot());
    }
    let session = ctx.auth.session()?;
    let (client, snap) = campus::load_snapshot(&session).await?;
    let pairs: Vec<(String, String, String, String)> = snap
        .records
        .iter()
        .map(|r| {
            (
                r.rq.clone(),
                r.category.clone(),
                r.xwjl.clone(),
                r.zjfs.clone(),
            )
        })
        .collect();
    let mut history = history_from_records(&pairs);
    // 列表不含正文时补最近 6 条详情（语感参考 + 查重），失败静默。
    let mut need: Vec<usize> = snap
        .records
        .iter()
        .enumerate()
        .filter(|(i, r)| history[*i].xwjl.is_empty() && !r.id.is_empty())
        .map(|(i, _)| i)
        .collect();
    need.sort_by(|a, b| snap.records[*b].rq.cmp(&snap.records[*a].rq));
    for i in need.into_iter().take(6) {
        let id = snap.records[i].id.clone();
        if let Ok(detail) = client.get_record_detail(&id).await {
            history[i].xwjl = detail
                .get("XWJL")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            history[i].zjfs = detail
                .get("ZJFS")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
        }
    }
    let stats = summarize_term(
        &snap.categories,
        &pairs
            .iter()
            .map(|(d, c, _, _)| (c.clone(), d.clone()))
            .collect::<Vec<_>>(),
    );
    Ok(InternalSnapshot {
        student_name: if snap.student.is_empty() {
            "同学".into()
        } else {
            snap.student
        },
        term_id: client.xn.clone(),
        term_name: snap.term.clone(),
        categories: snap.categories,
        records: snap.records,
        history,
        stats,
        demo: false,
    })
}

// ──────────────────────── 示例数据（与原版 DemoBackend 同算法） ────────────────────────

pub const DEMO_CATEGORIES: &[&str] = &[
    "爱国守法",
    "诚实守信",
    "勤奋学习",
    "文明礼貌",
    "勤俭节约",
    "团结友爱",
    "孝亲敬老",
    "自强自立",
];

const DEMO_X: &[&str] = &[
    "晚饭后把宿舍的桌子收拾了一遍，课本码整齐，顺手把地上的垃圾带下楼扔了",
    "课间帮老师擦了黑板，下课把讲台上的粉笔头收进盒子里",
    "在图书馆自习到闭馆，走之前把座位上别人落下的草稿纸一起带走扔了",
    "食堂吃完饭把餐盘送回回收处，只打了够吃的量没有浪费",
    "室友感冒了，帮他打了壶热水，顺便去药店帮他买了含片",
    "操场跑完步把歪倒的共享单车一辆辆扶起来摆好",
    "给家里打了个电话，听妈妈说了半个多小时家里的事",
    "周末把攒了一周的衣服洗了，床单被罩也一起换了",
    "小组作业碰头，把分工表整理好发到群里，大家各领一段",
    "晚自习手机放在包里没拿出来，效率确实比平时高不少",
];
const DEMO_Z: &[&str] = &[
    "小事虽小，做完心里踏实，以后想坚持下去",
    "发现自己主动性还是不够，很多时候要人提醒，得改",
    "这种顺手的事做惯了也就不觉得麻烦",
    "比起来以前有进步，但坚持才是难点",
    "没什么大道理，做了总比不做强",
    "家里人不容易，以后多打电话",
];

pub fn demo_term_name(today: NaiveDate) -> String {
    let y = today.year();
    if today.month() >= 9 {
        format!("{}-{}学年第一学期", y, y + 1)
    } else if today.month() <= 1 {
        format!("{}-{}学年第一学期", y - 1, y)
    } else {
        format!("{}-{}学年第二学期", y - 1, y)
    }
}

pub fn demo_records(today: NaiveDate) -> Vec<CampusRecord> {
    let mut rnd = PyRandom::new(20260301);
    let end = today - chrono::Duration::days(12);
    let start = today - chrono::Duration::days(100);
    let mut chosen: HashSet<NaiveDate> = HashSet::new();
    let mut d = start;
    while chosen.len() < 28 && d <= end {
        let gap = *rnd.choice(&[1i64, 1, 2, 2, 3, 5, 7]);
        d += chrono::Duration::days(gap);
        if d > end {
            break;
        }
        chosen.insert(d);
        if rnd.random() < 0.3 {
            chosen.insert((d + chrono::Duration::days(1)).min(end));
        }
    }
    let cat_weights = [5usize, 4, 6, 3, 2, 4, 2, 2];
    let mut cats: Vec<String> = Vec::new();
    for (c, w) in DEMO_CATEGORIES.iter().zip(cat_weights.iter()) {
        for _ in 0..*w {
            cats.push(c.to_string());
        }
    }
    let mut sorted: Vec<NaiveDate> = chosen.into_iter().collect();
    sorted.sort();
    sorted.truncate(28);
    sorted
        .into_iter()
        .enumerate()
        .map(|(i, day)| {
            let cat = cats[rnd.randrange(cats.len(), None)].clone();
            let x = format!("{}。", rnd.choice(DEMO_X));
            let z = format!("{}。", rnd.choice(DEMO_Z));
            CampusRecord {
                id: format!("demo-{}", i + 1),
                rq: day.format("%Y-%m-%d").to_string(),
                category: cat,
                xwjl: x,
                zjfs: z,
            }
        })
        .collect()
}

pub fn demo_snapshot() -> InternalSnapshot {
    let today = chrono::Local::now().date_naive();
    let records = demo_records(today);
    let pairs: Vec<(String, String, String, String)> = records
        .iter()
        .map(|r| {
            (
                r.rq.clone(),
                r.category.clone(),
                r.xwjl.clone(),
                r.zjfs.clone(),
            )
        })
        .collect();
    let categories: Vec<String> = DEMO_CATEGORIES.iter().map(|s| s.to_string()).collect();
    let stats = summarize_term(
        &categories,
        &pairs
            .iter()
            .map(|(d, c, _, _)| (c.clone(), d.clone()))
            .collect::<Vec<_>>(),
    );
    InternalSnapshot {
        student_name: "示例同学".into(),
        term_id: "demo-term".into(),
        term_name: demo_term_name(today),
        categories,
        history: history_from_records(&pairs),
        records,
        stats,
        demo: true,
    }
}

// ──────────────────────── 生成配置 ────────────────────────

pub fn make_gen_config(
    settings: &AppSettings,
    key: &str,
    demo: bool,
    seed: u64,
) -> crate::studio::GenConfig {
    crate::studio::GenConfig {
        ai_key: if demo { String::new() } else { key.to_string() },
        xwjl_range: (settings.xwjl_min, settings.xwjl_max),
        zjfs_range: (settings.zjfs_min, settings.zjfs_max),
        persona: settings.persona.clone(),
        extra_rules: settings.extra_rules.clone(),
        creativity: settings.creativity,
        batch_size: settings.batch_size.max(1) as usize,
        workers: settings.workers.max(1) as usize,
        max_retries: 2,
        sim_threshold: settings.sim_threshold,
        timeout_secs: 120,
        seed: Some(seed),
    }
}

pub fn runtime_ai(settings: &AppSettings, key: &str) -> crate::dto::AiConfig {
    crate::dto::AiConfig::from_settings(settings, key)
}

// ──────────────────────── 生成任务 ────────────────────────

pub async fn run_generate(app: AppHandle, ctx: SvcCtx) {
    // 取出本次要用的计划/历史/配置（锁外执行生成）。
    let (plan, history, cfg, term_name, ai_caller, epoch) = {
        let mut guard = ctx.state.lock().await;
        if guard.stage != Stage::Config {
            return;
        }
        if guard.plan.is_empty() {
            guard.build_plan();
        }
        if guard.plan.is_empty() {
            return;
        }
        let enrich_seed = guard.seed();
        let enrich_cfg = make_gen_config(&ctx.settings, "", ctx.demo, enrich_seed);
        enrich_plan(&mut guard.plan, &enrich_cfg, Some(enrich_seed));
        guard.entries = guard
            .plan
            .iter()
            .map(|p| crate::studio::Entry::new(p.date.clone(), p.category.clone()))
            .collect();
        guard.edited = vec![false; guard.plan.len()];
        guard.submit_status = vec![String::new(); guard.plan.len()];
        guard.submit_errors = vec![String::new(); guard.plan.len()];
        guard.summary = None;
        let token = CancellationToken::new();
        guard.gen_token = Some(token.clone());
        guard.stage = Stage::Generating;
        let key = if ctx.demo {
            String::new()
        } else {
            ctx.vault.ai_key().unwrap_or_default()
        };
        let cfg = make_gen_config(&ctx.settings, &key, ctx.demo, guard.seed());
        let ai_caller: Option<Arc<dyn crate::studio::AiBatchCaller>> =
            if cfg.ai_enabled(&ctx.settings.ai_base, &ctx.settings.ai_model) && !key.is_empty() {
                Some(Arc::new(RealAiCaller {
                    ai: runtime_ai(&ctx.settings, &key),
                }))
            } else {
                None
            };
        let history = guard
            .snapshot
            .as_ref()
            .map(|s| s.history.clone())
            .unwrap_or_default();
        let term_name = guard
            .snapshot
            .as_ref()
            .map(|s| s.term_name.clone())
            .unwrap_or_default();
        (
            guard.plan.clone(),
            history,
            cfg,
            term_name,
            ai_caller,
            guard.epoch,
        )
    };
    emit_studio(&app, &stage_event(Stage::Generating));

    let token = {
        let guard = ctx.state.lock().await;
        guard.gen_token.clone().unwrap_or_default()
    };
    let app_for_log = app.clone();
    let on_log: LogFn = Arc::new(move |msg: String| {
        emit_studio(
            &app_for_log,
            &crate::dto::StudioEvent {
                event_type: "gen_log".into(),
                stage: None,
                index: None,
                done: None,
                total: None,
                text: Some(msg),
                error: None,
                summary: None,
            },
        );
    });
    let app_for_entry = app.clone();
    let state_for_entry = ctx.state.clone();
    let on_entry: EntryFn = Arc::new(move |index, entry| {
        let state = state_for_entry.clone();
        let app = app_for_entry.clone();
        tokio::spawn(async move {
            {
                let mut guard = state.lock().await;
                // 代际已变（账号切换清空了状态）时丢弃旧任务结果，不写新状态。
                if guard.epoch == epoch && index < guard.entries.len() {
                    guard.entries[index] = entry.clone();
                }
            }
            emit_studio(
                &app,
                &crate::dto::StudioEvent {
                    event_type: "gen_entry".into(),
                    stage: None,
                    index: Some(index),
                    done: None,
                    total: None,
                    text: None,
                    error: None,
                    summary: None,
                },
            );
        });
    });
    let app_for_progress = app.clone();
    let on_progress: ProgressFn = Arc::new(move |done, total| {
        emit_studio(
            &app_for_progress,
            &crate::dto::StudioEvent {
                event_type: "gen_progress".into(),
                stage: None,
                index: None,
                done: Some(done),
                total: Some(total),
                text: None,
                error: None,
                summary: None,
            },
        );
    });

    let result = generate_all(
        &plan,
        &history,
        &cfg,
        &term_name,
        ai_caller,
        &token,
        &on_log,
        &on_entry,
        &on_progress,
    )
    .await;

    {
        let mut guard = ctx.state.lock().await;
        if guard.epoch != epoch {
            // 状态已被新账号替换：旧生成结果全部丢弃（cancel_all 只停任务，收尾仍会走到这里）。
            return;
        }
        for (i, e) in result.into_iter().enumerate() {
            if i < guard.entries.len() && !guard.entries[i].ok() {
                guard.entries[i] = e;
            }
        }
        guard.stage = Stage::Review;
        guard.gen_token = None;
    }
    emit_studio(&app, &stage_event(Stage::Review));
    emit_studio(
        &app,
        &crate::dto::StudioEvent {
            event_type: "gen_done".into(),
            stage: None,
            index: None,
            done: None,
            total: None,
            text: None,
            error: None,
            summary: None,
        },
    );
}

// ──────────────────────── 重生成 ────────────────────────

pub async fn run_regenerate(app: AppHandle, ctx: SvcCtx, index: usize, hint: String) {
    let (mut plan, entries, history, cfg, term_name, ai_caller, epoch) = {
        let mut guard = ctx.state.lock().await;
        if guard.stage != Stage::Review || index >= guard.plan.len() {
            return;
        }
        guard.rewriting.insert(index);
        let key = if ctx.demo {
            String::new()
        } else {
            ctx.vault.ai_key().unwrap_or_default()
        };
        let cfg = make_gen_config(&ctx.settings, &key, ctx.demo, guard.seed());
        let ai_caller: Option<Arc<dyn crate::studio::AiBatchCaller>> =
            if !key.is_empty() && cfg.ai_enabled(&ctx.settings.ai_base, &ctx.settings.ai_model) {
                Some(Arc::new(RealAiCaller {
                    ai: runtime_ai(&ctx.settings, &key),
                }))
            } else {
                None
            };
        (
            guard.plan.clone(),
            guard.entries.clone(),
            guard
                .snapshot
                .as_ref()
                .map(|s| s.history.clone())
                .unwrap_or_default(),
            cfg,
            guard
                .snapshot
                .as_ref()
                .map(|s| s.term_name.clone())
                .unwrap_or_default(),
            ai_caller,
            guard.epoch,
        )
    };
    emit_studio(
        &app,
        &crate::dto::StudioEvent {
            event_type: "regen_start".into(),
            stage: None,
            index: Some(index),
            done: None,
            total: None,
            text: None,
            error: None,
            summary: None,
        },
    );

    let token = CancellationToken::new();
    let entry = regenerate_one(
        index,
        &mut plan,
        &entries,
        &history,
        &cfg,
        &term_name,
        &hint,
        ai_caller.as_deref(),
        &token,
    )
    .await;

    {
        let mut guard = ctx.state.lock().await;
        guard.rewriting.remove(&index);
        // 仅当计划项仍是重生成开始时的那一天才写回：期间计划若已被重建
        // （日期/顺序变了），旧结果按下标写回会与新计划错位，直接丢弃。
        let expected_date = plan.get(index).map(|p| p.date.clone());
        let still_same = guard.epoch == epoch
            && match (&expected_date, guard.plan.get(index)) {
                (Some(date), Some(current)) => &current.date == date,
                _ => false,
            };
        if still_same {
            if index < guard.entries.len() {
                guard.entries[index] = entry;
            }
            if index < guard.edited.len() {
                guard.edited[index] = false;
            }
            if index < guard.plan.len() {
                guard.plan[index] = plan[index].clone();
            }
        }
    }
    emit_studio(
        &app,
        &crate::dto::StudioEvent {
            event_type: "regen_done".into(),
            stage: None,
            index: Some(index),
            done: None,
            total: None,
            text: None,
            error: None,
            summary: None,
        },
    );
}

// ──────────────────────── 提交 ────────────────────────

async fn sleep_interruptible(token: &CancellationToken, secs: f64) {
    if secs <= 0.0 {
        return;
    }
    tokio::select! {
        _ = token.cancelled() => {}
        _ = tokio::time::sleep(Duration::from_secs_f64(secs)) => {}
    }
}

/// 选择本次提交的条目下标：越界下标丢弃、重复下标去重，
/// 跳过已标记跳过与内容不完整（取消生成留下的空条目）的条目，
/// 避免前端列表过期时 panic 或把空内容提交到校园系统。
pub fn select_todo(entries: &[crate::studio::Entry], indices: Option<&[usize]>) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push_if_submittable = |out: &mut Vec<usize>, i: usize| {
        if i < entries.len() && seen.insert(i) {
            let entry = &entries[i];
            if !entry.skip && entry.ok() {
                out.push(i);
            }
        }
    };
    match indices {
        Some(list) => {
            for &i in list {
                push_if_submittable(&mut out, i);
            }
        }
        None => {
            for i in 0..entries.len() {
                push_if_submittable(&mut out, i);
            }
        }
    }
    out
}

pub async fn run_submit(
    app: AppHandle,
    ctx: SvcCtx,
    indices: Option<Vec<usize>>,
    interval: f64,
    retry: u32,
) {
    let (todo, entries_snapshot, filled, override_existing, epoch) = {
        let mut guard = ctx.state.lock().await;
        if !matches!(guard.stage, Stage::Review | Stage::Done) {
            return;
        }
        // 已有提交在跑时拒绝第二轮（防双击重试产生两个提交循环、令牌被覆盖）。
        if guard.sub_token.is_some() {
            return;
        }
        let todo = select_todo(&guard.entries, indices.as_deref());
        if todo.is_empty() {
            return;
        }
        guard.summary = None;
        for &i in &todo {
            if i < guard.submit_status.len() {
                guard.submit_status[i] = "queued".into();
                guard.submit_errors[i] = String::new();
            }
        }
        guard.stage = Stage::Submitting;
        let token = CancellationToken::new();
        guard.sub_token = Some(token);
        (
            todo,
            guard.entries.clone(),
            guard.filled_map(),
            guard.inputs.override_existing,
            guard.epoch,
        )
    };
    emit_studio(&app, &stage_event(Stage::Submitting));

    let token = {
        let guard = ctx.state.lock().await;
        guard.sub_token.clone().unwrap_or_default()
    };

    // 真实模式整批用一个鉴权客户端。
    let mut real_client: Option<crate::campus::client::YangchengClient> = None;
    if !ctx.demo {
        if let Ok(session) = ctx.auth.session() {
            if let Ok(client) = campus::authenticate(&session).await {
                real_client = Some(client);
            }
        }
    }

    let mut ok_n = 0usize;
    let mut fail_n = 0usize;
    let mut auth_emitted = false;
    let total_todo = todo.len();

    for (pos, &i) in todo.iter().enumerate() {
        // 状态已换代（切换账号/示例模式）：立即停，别把旧任务结果写进新状态，
        // 也别再往任何账号继续提交（cancel_all 已取消令牌，这里再兜一层）。
        {
            let guard = ctx.state.lock().await;
            if guard.epoch != epoch {
                return;
            }
        }
        if token.is_cancelled() {
            let mut guard = ctx.state.lock().await;
            for &j in &todo {
                if guard.submit_status.get(j).map(|s| s.as_str()) == Some("queued") {
                    guard.submit_status[j] = String::new();
                }
            }
            break;
        }
        // select_todo 已过滤越界，这里再防御性取用，避免任何路径下 panic（release 为 abort）。
        let Some(entry) = entries_snapshot.get(i) else {
            continue;
        };
        {
            let mut guard = ctx.state.lock().await;
            if guard.epoch != epoch {
                return;
            }
            if i < guard.submit_status.len() {
                guard.submit_status[i] = "running".into();
            }
        }
        emit_studio(
            &app,
            &crate::dto::StudioEvent {
                event_type: "sub_status".into(),
                stage: None,
                index: Some(i),
                done: None,
                total: None,
                text: Some("running".into()),
                error: None,
                summary: None,
            },
        );

        let existing_id: Option<String> = if override_existing {
            filled.get(&entry.date).and_then(|rec| {
                if rec.id.is_empty() {
                    None
                } else {
                    Some(rec.id.clone())
                }
            })
        } else {
            None
        };

        let mut success = false;
        let mut reason = String::new();
        for attempt in 0..=retry {
            if token.is_cancelled() {
                break;
            }
            let outcome: AppResult<(bool, String)> = if ctx.demo {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let mut guard = ctx.state.lock().await;
                if guard.epoch != epoch {
                    return;
                }
                guard.demo_submit_count += 1;
                let count = guard.demo_submit_count;
                drop(guard);
                if count % 7 == 0 {
                    Ok((false, "服务器繁忙，请稍后重试（演示失败态）".into()))
                } else {
                    Ok((true, String::new()))
                }
            } else {
                match &mut real_client {
                    Some(client) => match &existing_id {
                        Some(id) => {
                            client
                                .update_record(
                                    id,
                                    &entry.date,
                                    &entry.category,
                                    &entry.xwjl,
                                    &entry.zjfs,
                                )
                                .await
                        }
                        None => {
                            client
                                .submit(&entry.date, &entry.category, &entry.xwjl, &entry.zjfs)
                                .await
                        }
                    },
                    None => Err(AppError::auth_required()),
                }
            };
            match outcome {
                Ok((ok, msg)) => {
                    success = ok;
                    reason = msg;
                }
                Err(err) => {
                    success = false;
                    reason = err.message.clone();
                    if err.code == ErrorCode::AuthExpired && !ctx.demo {
                        ctx.auth.clear_if_expired(&err);
                        if !auth_emitted {
                            auth_emitted = true;
                            emit_studio(
                                &app,
                                &crate::dto::StudioEvent {
                                    event_type: "auth_expired".into(),
                                    stage: None,
                                    index: None,
                                    done: None,
                                    total: None,
                                    text: None,
                                    error: None,
                                    summary: None,
                                },
                            );
                        }
                        // 鉴权失效后整批停止：其余条目保持未提交。
                        {
                            let mut guard = ctx.state.lock().await;
                            if guard.epoch != epoch {
                                return;
                            }
                            if i < guard.submit_status.len() {
                                guard.submit_status[i] = "fail".into();
                                guard.submit_errors[i] = reason.clone();
                            }
                        }
                        fail_n += 1;
                        break;
                    }
                }
            }
            if success {
                break;
            }
            if attempt < retry {
                sleep_interruptible(&token, 0.4).await;
            }
        }

        {
            let mut guard = ctx.state.lock().await;
            if guard.epoch != epoch {
                return;
            }
            if i < guard.submit_status.len() {
                // 取消时中断的条目可能已在上面被标记为 fail（auth 路径），其余按结果落定。
                if guard.submit_status[i] != "fail" || success {
                    guard.submit_status[i] = if success { "ok" } else { "fail" }.into();
                    guard.submit_errors[i] = if success {
                        String::new()
                    } else {
                        reason.clone()
                    };
                }
            }
        }
        if !auth_emitted || success {
            if success {
                ok_n += 1;
            } else {
                fail_n += 1;
            }
        }
        emit_studio(
            &app,
            &crate::dto::StudioEvent {
                event_type: "sub_status".into(),
                stage: None,
                index: Some(i),
                done: None,
                total: None,
                text: Some(if success { "ok".into() } else { "fail".into() }),
                error: if success { None } else { Some(reason.clone()) },
                summary: None,
            },
        );

        if pos + 1 < total_todo && !token.is_cancelled() {
            let jitter = 0.8 + rand::random::<f64>() * 0.4;
            sleep_interruptible(&token, interval.max(0.0) * jitter).await;
        }
        if auth_emitted && !success {
            break;
        }
    }

    let skip_n = {
        let guard = ctx.state.lock().await;
        if guard.epoch != epoch {
            return;
        }
        guard.entries.iter().filter(|e| e.skip).count()
    };
    let summary = StudioSummary {
        ok: ok_n,
        fail: fail_n,
        skip: skip_n,
    };
    {
        let mut guard = ctx.state.lock().await;
        if guard.epoch != epoch {
            return;
        }
        guard.summary = Some(summary.clone());
        guard.stage = Stage::Done;
        guard.sub_token = None;
        if !ctx.demo {
            // 提交后让下一次进入配置时重新拉快照。
            guard.snapshot = None;
        }
    }
    emit_studio(&app, &stage_event(Stage::Done));
    emit_studio(
        &app,
        &crate::dto::StudioEvent {
            event_type: "sub_done".into(),
            stage: None,
            index: None,
            done: None,
            total: None,
            text: None,
            error: None,
            summary: Some(crate::dto::StudioSummaryDto {
                ok: summary.ok,
                fail: summary.fail,
                skip: summary.skip,
            }),
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_records_are_deterministic_and_plausible() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let a = demo_records(today);
        let b = demo_records(today);
        assert_eq!(a.len(), b.len());
        assert!(a.len() >= 20 && a.len() <= 28, "demo records={}", a.len());
        assert!(a.iter().all(|r| !r.xwjl.is_empty() && !r.zjfs.is_empty()));
        assert_eq!(a[0].rq, b[0].rq);
        assert_eq!(a[0].category, b[0].category);
    }

    #[test]
    fn sanitize_strips_html_and_redacts() {
        let out = sanitize_error("<b>登录</b>  已过期\n sk-abcdefghijklmnopqrstuvwxyz1234");
        assert!(!out.contains('<'));
        assert!(!out.contains("abcdefghijklmnopqrstuvwxyz"));
        assert!(out.len() <= 160);
    }

    #[test]
    fn seed_is_stable() {
        let settings = AppSettings::default();
        let mut state = StudioState::new(&settings);
        state.inputs.start = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();
        state.inputs.end = NaiveDate::from_ymd_opt(2026, 11, 29).unwrap();
        let s1 = state.seed();
        let s2 = state.seed();
        assert_eq!(s1, s2);
        state.inputs.reseed += 1;
        assert_ne!(state.seed(), s1);
    }
    #[test]
    fn select_todo_filters_bounds_skip_empty_and_dupes() {
        fn entry(skip: bool, ok: bool) -> crate::studio::Entry {
            let mut e = crate::studio::Entry::new("2026-12-01".into(), "类别".into());
            if ok {
                e.xwjl = "行为".into();
                e.zjfs = "总结".into();
            }
            e.skip = skip;
            e
        }
        let entries = vec![entry(false, true), entry(true, true), entry(false, false)];
        // 越界、跳过、空内容、重复下标全部剔除
        assert_eq!(select_todo(&entries, Some(&[0, 1, 2, 99, 0])), vec![0]);
        // 全部提交：仅可提交条目
        assert_eq!(select_todo(&entries, None), vec![0]);
        assert!(select_todo(&[], None).is_empty());
    }

    #[test]
    fn cancel_all_cancels_tokens() {
        let settings = AppSettings::default();
        let mut state = StudioState::new(&settings);
        let gen = CancellationToken::new();
        let sub = CancellationToken::new();
        state.gen_token = Some(gen.clone());
        state.sub_token = Some(sub.clone());
        state.cancel_all();
        assert!(gen.is_cancelled());
        assert!(sub.is_cancelled());
        assert!(state.gen_token.is_none() && state.sub_token.is_none());
    }
    #[test]
    fn new_states_get_distinct_epochs() {
        let settings = AppSettings::default();
        let a = StudioState::new(&settings);
        let b = StudioState::new(&settings);
        assert_ne!(a.epoch, b.epoch);
        assert!(b.epoch > a.epoch);
    }
}
