//! 内容引擎（移植自济南版 `content_engine.py`，行为逐项对齐）。
//!
//! - `summarize_term`：每类已填篇数与日期；
//! - `build_plan`：四种策略（balance/rotate/fixed/subset）分配类别，种子可复现；
//! - `enrich_plan`：场景/风格/开头/反思角度/字数目标，尽量不重复；
//! - `quality_check`：占位/拒答/元评论/长度/套话/相似度检查；
//! - 本地模板兜底（`template_entry`）：AI 不可用时多段拼装。

use std::collections::{HashMap, HashSet};

use chrono::{Datelike, NaiveDate};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

use crate::dto::AiConfig as RuntimeAiConfig;
use crate::error::preview;
use crate::studio::pyrand::PyRandom;

#[derive(Debug, Clone)]
pub struct GenConfig {
    pub ai_key: String,
    pub xwjl_range: (u32, u32),
    pub zjfs_range: (u32, u32),
    pub persona: String,
    pub extra_rules: String,
    pub creativity: f64,
    pub batch_size: usize,
    pub workers: usize,
    pub max_retries: usize,
    pub sim_threshold: f64,
    pub timeout_secs: u64,
    pub seed: Option<u64>,
}

impl Default for GenConfig {
    fn default() -> Self {
        Self {
            ai_key: String::new(),
            xwjl_range: (120, 220),
            zjfs_range: (80, 160),
            persona: String::new(),
            extra_rules: String::new(),
            creativity: 0.5,
            batch_size: 4,
            workers: 2,
            max_retries: 2,
            sim_threshold: 0.34,
            timeout_secs: 120,
            seed: None,
        }
    }
}

impl GenConfig {
    pub fn temperature(&self) -> f64 {
        // 0.75（稳妥）～1.05（多变），先线性再四舍五入到两位小数。
        ((0.75 + 0.30 * self.creativity.clamp(0.0, 1.0)) * 100.0).round() / 100.0
    }

    pub fn ai_enabled(&self, base: &str, model: &str) -> bool {
        !self.ai_key.trim().is_empty() && !base.trim().is_empty() && !model.trim().is_empty()
    }

    pub fn runtime_ai(&self, base: &str, model: &str) -> RuntimeAiConfig {
        RuntimeAiConfig {
            base: base.trim().to_string(),
            key: self.ai_key.trim().to_string(),
            model: model.trim().to_string(),
            style: "正式".into(),
            xwjl_min: self.xwjl_range.0,
            xwjl_max: self.xwjl_range.1,
            zjfs_min: self.zjfs_range.0,
            zjfs_max: self.zjfs_range.1,
            prompt_template: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlanItem {
    pub date: String,
    pub category: String,
    #[serde(default)]
    pub weekday: String,
    #[serde(default)]
    pub calendar: String,
    #[serde(default)]
    pub scene: String,
    #[serde(default)]
    pub voice: String,
    #[serde(default)]
    pub opener: String,
    #[serde(default)]
    pub angle: String,
    #[serde(default = "default_xwjl_target")]
    pub xwjl_target: u32,
    #[serde(default = "default_zjfs_target")]
    pub zjfs_target: u32,
    #[serde(default)]
    pub manual_category: bool,
}

fn default_xwjl_target() -> u32 {
    160
}
fn default_zjfs_target() -> u32 {
    110
}

impl PlanItem {
    pub fn new(date: String, category: String) -> Self {
        Self {
            date,
            category,
            weekday: String::new(),
            calendar: String::new(),
            scene: String::new(),
            voice: String::new(),
            opener: String::new(),
            angle: String::new(),
            xwjl_target: 160,
            zjfs_target: 110,
            manual_category: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub date: String,
    pub category: String,
    pub xwjl: String,
    pub zjfs: String,
    /// ai | template
    pub source: String,
    pub similarity: f64,
    pub notes: Vec<String>,
    pub scene: String,
    pub skip: bool,
}

impl Entry {
    pub fn new(date: String, category: String) -> Self {
        Self {
            date,
            category,
            xwjl: String::new(),
            zjfs: String::new(),
            source: "ai".into(),
            similarity: 0.0,
            notes: Vec::new(),
            scene: String::new(),
            skip: false,
        }
    }

    pub fn ok(&self) -> bool {
        !self.xwjl.is_empty() && !self.zjfs.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TermStat {
    pub category: String,
    pub count: u32,
    pub dates: Vec<String>,
}

/// 学期概览：包含服务器返回但一条没填的类别，以及记录中出现但清单没有的类别。
pub fn summarize_term(
    categories: &[String],
    records: &[(String, String)], // (category, date)
) -> Vec<TermStat> {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, TermStat> = HashMap::new();
    for c in categories {
        if !map.contains_key(c) {
            map.insert(
                c.clone(),
                TermStat {
                    category: c.clone(),
                    count: 0,
                    dates: Vec::new(),
                },
            );
            order.push(c.clone());
        }
    }
    for (cat, date) in records {
        let category = if cat.trim().is_empty() {
            "（未标注类别）".to_string()
        } else {
            cat.clone()
        };
        map.entry(category.clone()).or_insert_with(|| TermStat {
            category: category.clone(),
            count: 0,
            dates: Vec::new(),
        });
        if !order.iter().any(|c| c == &category) {
            order.push(category.clone());
        }
        let slot = map.get_mut(&category).expect("slot exists");
        slot.count += 1;
        if !date.is_empty() {
            slot.dates.push(date.clone());
        }
    }
    let mut out: Vec<TermStat> = order.iter().filter_map(|c| map.remove(c)).collect();
    for slot in &mut out {
        slot.dates.sort();
    }
    out
}

/// 把服务器记录规整为历史条目，仅保留有正文的由调用方过滤。
pub fn history_from_records(
    records: &[(String, String, String, String)], // (date, category, xwjl, zjfs)
) -> Vec<crate::studio::HistoryEntry> {
    records
        .iter()
        .map(|(date, category, xwjl, zjfs)| crate::studio::HistoryEntry {
            date: date.clone(),
            category: category.clone(),
            xwjl: xwjl.trim().to_string(),
            zjfs: zjfs.trim().to_string(),
        })
        .collect()
}

// ──────────────────────── 素材库（与原版逐字一致） ────────────────────────

pub const WEEKDAYS: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayKind {
    Weekday,
    Weekend,
    Holiday,
}

pub const SCENES: &[(&str, &str)] = &[
    ("wd", "早八课前提前到教室，把前排的座位和讲台桌面收拾了一下"),
    ("wd", "课间帮任课老师擦黑板、拷课件，顺手把投影设备关好"),
    ("wd", "小组作业碰头会，为分工和进度和组员商量到下课"),
    (
        "wd",
        "在图书馆自习到闭馆，走之前把同桌别人落下的纸巾和草稿纸一起带去扔了",
    ),
    (
        "wd",
        "中午在食堂排队打饭，只打了够吃的量，吃完把餐盘送回回收处",
    ),
    ("wd", "晚上宿舍熄灯前后，放轻动作洗漱，没打扰已经睡下的室友"),
    ("wd", "实验课结束后留下来帮同学一起清点和归位器材"),
    (
        "wd",
        "班会上辅导员布置了几件事，我负责把通知转达给请假没来的同学",
    ),
    (
        "wd",
        "社团例会上认领了一项很小的任务，会后把资料整理好发到群里",
    ),
    (
        "wd",
        "体育课跑完圈之后和同学练了会儿球，主动把器材送回体育室",
    ),
    ("wd", "替忙着赶作业的室友去快递点取了件，顺便带了份饭"),
    (
        "wd",
        "有节课没听懂，下课后去办公室请教老师，记了满满一页笔记",
    ),
    (
        "wd",
        "路过教学楼走廊，看到地上有垃圾，弯腰捡起来扔进了垃圾桶",
    ),
    (
        "wd",
        "选修课上轮到我做展示，前一晚改了好几遍PPT，上台时还是有点紧张",
    ),
    ("wd", "考试周和同学互相抽问，把各自没弄明白的知识点讲了一遍"),
    (
        "wd",
        "晚饭后去操场慢跑了几圈，回来顺路在楼下把共享单车摆整齐",
    ),
    (
        "wd",
        "上课时手机一直放在包里没拿出来，课后发现效率确实高一些",
    ),
    ("wd", "有同学借了我的笔记，我把之前整理的重点补了几页再给他"),
    (
        "we",
        "周末把宿舍的桌面、地面和阳台彻底打扫了一遍，和室友分工把垃圾清了",
    ),
    ("we", "周末睡到自然醒后洗了积攒的衣服，床单也一起换了"),
    ("we", "去超市买日用品，列好清单再买，没有被促销带着多买"),
    ("we", "参加了一次校内的志愿服务，主要负责引导和整理"),
    ("we", "周末去图书馆泡了大半天，复习四六级／专业课的内容"),
    ("we", "周末在校内做勤工助学，一直站到结束，腿有点酸"),
    (
        "we",
        "和家里视频了一会儿，听妈妈念叨最近的天气和饮食，我也聊了聊学校的事",
    ),
    ("we", "整理电脑里零散的文件和课堂笔记，分好了文件夹"),
    ("we", "周末和同学打了场球，结账时大家AA，各付各的"),
    ("we", "去听了一场校内讲座，散场后主动把座位附近的垃圾带走"),
    (
        "we",
        "周日晚上把下周要用的课本和资料提前整理好，列了个简单的计划表",
    ),
    ("hol", "回家后帮爸妈做了顿饭，洗碗拖地也包了"),
    ("hol", "假期里给很久没联系的老同学和长辈打了电话问候"),
    ("hol", "假期在家复习和预习，给自己定了每天固定的学习时段"),
    ("hol", "陪家里老人去附近散步，听他们讲了不少以前的事"),
    (
        "hol",
        "假期里在小区做了几个小时的社区志愿，帮忙登记和发放物资",
    ),
    ("any", "地铁／公交上给身边有需要的人让了座"),
    ("any", "网购前先对比了几家，最后只买了真正需要的东西"),
    ("any", "有意识地控制了刷手机的时间，晚上把手机放在了床尾"),
    ("any", "随手关了教室／宿舍里没人用的灯和空调，也提醒了室友"),
    (
        "any",
        "按分类把宿舍垃圾分开投放，顺便纠正了自己之前的一个习惯",
    ),
    ("any", "发现同学落下的东西，主动联系到本人还了回去"),
    ("any", "答应了同学的事情，哪怕有点麻烦也按时做完了"),
    (
        "any",
        "遇到之前有点小矛盾的同学，主动打了招呼，气氛缓和了不少",
    ),
    ("any", "有一次想偷懒，但还是先把当天该做的事做完再休息"),
];

pub const VOICES: &[&str] = &[
    "流水账式的随手记，平实琐碎，不刻意拔高",
    "带一点自嘲和小情绪，像和朋友吐槽但不过分",
    "克制简练，句子偏短，交代清楚就行",
    "写出一两个具体的小画面（声音、动作或对话）",
    "以一句当时说的话或听到的话开头，再展开",
    "先讲起因，再讲经过，最后落到一个小结果",
    "偏口语，像写给辅导员看的日常小结，但不官腔",
    "先写一个没做好的小失误，再写后来怎么补救",
];

pub const OPENERS: &[&str] = &[
    "用具体的时间点开头（如「早上第二节课前」「晚自习下课后」）",
    "用地点开头（如「图书馆三楼」「宿舍阳台」）",
    "用人物开头（如「室友」「班长」「隔壁桌的同学」）",
    "用事件本身直接开头",
    "用一句环境或天气的描写开头",
    "用一个动作开头",
    "可以用「今天」开头，但之后要立刻写出具体的事",
];

pub const ANGLES: &[&str] = &[
    "反思：这件事让我发现自己以前习惯性忽略的一个小地方",
    "反思：坦白指出自己没做到位的一点，并写一个很小的改进打算",
    "反思：写一点真实的小收获，不拔高、不喊口号",
    "反思：联想到身边人（室友／老师／家人）给我的启发",
    "反思：对比自己刚入学时的状态，有一点点变化",
    "反思：这次只是偶然做到了，要想办法变成习惯",
    "反思：感受比较平静，简单写下为什么觉得值得",
];

pub const CLICHES: &[&str] = &[
    "新时代大学生",
    "综合素质",
    "知行合一",
    "不断提升自身",
    "落实到具体行动",
    "责任与担当",
    "意义深远",
    "深刻认识到",
    "深刻体会到",
    "思想觉悟",
    "青春的力量",
    "正能量",
    "总而言之",
    "总之",
    "首先",
    "其次",
    "最后",
    "全面发展",
    "社会主义核心价值观",
    "践行",
    "弘扬",
    "秉持",
    "彰显",
    "不仅仅是",
    "更是一种",
    "我会继续努力",
    "继续努力",
];

const FB_OPEN: &[&str] = &["{wd}这天，", "{wd}，", "那天是{wd}，", "", "说起{wd}这天，"];
const FB_MID: &[&str] = &[
    "我没有特意安排，只是顺手把这件事做了，过程里花的时间不多，心里却踏实不少。",
    "做的时候其实有点犹豫，但想想不过是举手之劳，还是照做了，旁边的同学也没多说什么。",
    "事情很小，没人专门看着，我就按自己觉得该有的样子做完，之后又回头检查了一遍。",
    "中间被别的事打断了一下，后来还是抽空把它补完，没有拖到第二天。",
    "一开始觉得有点麻烦，真动手之后发现很快就能弄好，倒是拖着不做更累。",
];
const FB_REF: &[&str] = &[
    "回头想想，这样的小事最容易被忽略，我打算以后遇到时别再犹豫。",
    "我发现真正难的是每次都愿意去做，而不是做一次，这点我还差得远。",
    "这次算是做得还可以，但也有没注意到的地方，下次想做得更自然一些。",
    "没什么特别的感想，只是觉得这样做之后心里比较舒服。",
    "以前总觉得这些事和我关系不大，现在觉得其实就在身边，随手就能做到。",
];

// ──────────────────────── 日期语境 ────────────────────────

pub fn day_kind(d: NaiveDate) -> DayKind {
    let (m, day) = (d.month(), d.day());
    if m == 7
        || (m == 8 && day <= 25)
        || (m == 2 && day <= 20)
        || (m == 1 && day >= 18)
        || (m == 10 && day <= 7)
        || (m == 5 && day <= 5)
        || (m == 4 && (4..=6).contains(&day))
    {
        return DayKind::Holiday;
    }
    if d.weekday().num_days_from_monday() >= 5 {
        DayKind::Weekend
    } else {
        DayKind::Weekday
    }
}

fn season(m: u32) -> &'static str {
    match m {
        3..=5 => "春天",
        6..=8 => "夏天",
        9..=11 => "秋天",
        _ => "冬天",
    }
}

pub fn calendar_hint(d: NaiveDate) -> String {
    let kind = day_kind(d);
    let wd = WEEKDAYS[d.weekday().num_days_from_monday() as usize];
    let mut parts = vec![
        format!("{}月{}日，{}", d.month(), d.day(), wd),
        season(d.month()).to_string(),
    ];
    match kind {
        DayKind::Holiday => {
            let mut extra = "放假期间";
            if d.month() == 10 && d.day() <= 7 {
                extra = "国庆假期";
            } else if d.month() == 5 && d.day() <= 5 {
                extra = "五一假期";
            } else if d.month() == 4 && (4..=6).contains(&d.day()) {
                extra = "清明假期";
            }
            parts.push(format!("{}（不用上课，多半在家或校外）", extra));
        }
        DayKind::Weekend => parts.push("周末（没有课程）".into()),
        DayKind::Weekday => parts.push("上课日".into()),
    }
    if matches!(d.month(), 1 | 6 | 12) && kind != DayKind::Holiday {
        parts.push("临近期末，复习周".into());
    }
    if matches!(d.month(), 2 | 9) && kind != DayKind::Holiday {
        parts.push("开学前后".into());
    }
    parts.join("，")
}

// ──────────────────────── 类别分配 ────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStrategy {
    Balance,
    Rotate,
    Fixed,
    Subset,
}

impl PlanStrategy {
    pub fn from_key(key: &str) -> Self {
        match key {
            "rotate" => Self::Rotate,
            "fixed" => Self::Fixed,
            "subset" => Self::Subset,
            _ => Self::Balance,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Balance => "balance",
            Self::Rotate => "rotate",
            Self::Fixed => "fixed",
            Self::Subset => "subset",
        }
    }
}

pub fn parse_iso_date(s: &str) -> Option<NaiveDate> {
    // 按字符截取前 10 个字符（字节切片在多字节字符边界会 panic）。
    let prefix: String = s.chars().take(10).collect();
    NaiveDate::parse_from_str(&prefix, "%Y-%m-%d").ok()
}

pub fn build_plan(
    dates: &[NaiveDate],
    categories: &[String],
    existing_counts: &HashMap<String, i64>,
    mode: PlanStrategy,
    chosen: Option<&[String]>,
    seed: Option<u64>,
) -> Vec<PlanItem> {
    let mut rnd = PyRandom::new(seed.unwrap_or(0));
    let mut sorted_dates: Vec<NaiveDate> = dates.to_vec();
    sorted_dates.sort();
    let cats: Vec<String> = categories
        .iter()
        .filter(|c| !c.is_empty())
        .cloned()
        .collect();
    let pool: Vec<String> = if matches!(mode, PlanStrategy::Fixed | PlanStrategy::Subset) {
        match chosen {
            Some(chosen) if !chosen.is_empty() => {
                chosen.iter().filter(|c| !c.is_empty()).cloned().collect()
            }
            _ => cats.clone(),
        }
    } else {
        cats.clone()
    };
    if pool.is_empty() {
        return Vec::new();
    }
    let mut counts: HashMap<String, i64> = pool
        .iter()
        .map(|c| (c.clone(), *existing_counts.get(c).unwrap_or(&0)))
        .collect();
    let start = rnd.randrange(pool.len(), None);
    let mut prev = String::new();
    let mut plan = Vec::new();
    for (i, d) in sorted_dates.iter().enumerate() {
        let cat = match mode {
            PlanStrategy::Fixed => pool[0].clone(),
            PlanStrategy::Rotate => pool[(start + i) % pool.len()].clone(),
            _ => {
                let lo = *counts.values().min().unwrap_or(&0);
                let mut cand: Vec<String> = pool
                    .iter()
                    .filter(|c| counts.get(*c).copied().unwrap_or(0) == lo)
                    .cloned()
                    .collect();
                if cand.len() == 1 && pool.len() > 1 && cand[0] == prev {
                    let mut nxt: Vec<String> =
                        pool.iter().filter(|c| **c != prev).cloned().collect();
                    nxt.sort();
                    let lo2 = nxt
                        .iter()
                        .map(|c| counts.get(c).copied().unwrap_or(0))
                        .min()
                        .unwrap_or(0);
                    cand = nxt
                        .into_iter()
                        .filter(|c| counts.get(c).copied().unwrap_or(0) == lo2)
                        .collect();
                } else if cand.len() > 1 && cand.contains(&prev) {
                    let filtered: Vec<String> =
                        cand.iter().filter(|c| **c != prev).cloned().collect();
                    if !filtered.is_empty() {
                        cand = filtered;
                    }
                }
                rnd.choice(&cand).clone()
            }
        };
        *counts.entry(cat.clone()).or_insert(0) += 1;
        prev = cat.clone();
        plan.push(PlanItem::new(d.format("%Y-%m-%d").to_string(), cat));
    }
    plan
}

// ──────────────────────── 场景/风格补齐 ────────────────────────

fn pick<'a>(
    rnd: &mut PyRandom,
    options: &[&'a str],
    used: &mut HashSet<&'a str>,
    global_use: Option<&mut HashMap<&'a str, usize>>,
) -> &'a str {
    let mut fresh: Vec<&'a str> = options
        .iter()
        .copied()
        .filter(|o| !used.contains(o))
        .collect();
    if let Some(glob) = &global_use {
        let base: Vec<&'a str> = if fresh.is_empty() {
            options.to_vec()
        } else {
            fresh.clone()
        };
        let low = base
            .iter()
            .map(|o| glob.get(o).copied().unwrap_or(0))
            .min()
            .unwrap_or(0);
        fresh = base
            .into_iter()
            .filter(|o| glob.get(o).copied().unwrap_or(0) == low)
            .collect();
    }
    let choice = if fresh.is_empty() {
        *rnd.choice(options)
    } else {
        *rnd.choice(&fresh)
    };
    used.insert(choice);
    if let Some(glob) = global_use {
        *glob.entry(choice).or_insert(0) += 1;
    }
    choice
}

pub fn enrich_plan(plan: &mut [PlanItem], cfg: &GenConfig, seed: Option<u64>) {
    let effective_seed = seed.or(cfg.seed).unwrap_or(0);
    let mut rnd = PyRandom::new(effective_seed);
    let mut used_scene: HashMap<String, HashSet<&'static str>> = HashMap::new();
    let mut used_voice: HashMap<String, HashSet<&'static str>> = HashMap::new();
    let mut used_open: HashMap<String, HashSet<&'static str>> = HashMap::new();
    let mut used_angle: HashMap<String, HashSet<&'static str>> = HashMap::new();
    let mut global_scene_use: HashMap<&'static str, usize> = HashMap::new();

    for item in plan.iter_mut() {
        let Some(d) = parse_iso_date(&item.date) else {
            continue;
        };
        item.weekday = WEEKDAYS[d.weekday().num_days_from_monday() as usize].to_string();
        item.calendar = calendar_hint(d);
        let kind = day_kind(d);
        let cat = item.category.clone();
        if item.scene.is_empty() {
            let wanted: &[&str] = match kind {
                DayKind::Weekday => &["wd", "any"],
                DayKind::Weekend => &["we", "any"],
                DayKind::Holiday => &["hol", "any"],
            };
            let pool: Vec<&'static str> = SCENES
                .iter()
                .filter(|(tag, _)| wanted.contains(tag))
                .map(|(_, text)| *text)
                .collect();
            let used = used_scene.entry(cat.clone()).or_default();
            item.scene = pick(&mut rnd, &pool, used, Some(&mut global_scene_use)).to_string();
        } else if let Some((_, text)) = SCENES.iter().find(|(_, t)| *t == item.scene) {
            used_scene.entry(cat.clone()).or_default().insert(text);
        }
        if item.voice.is_empty() {
            let used = used_voice.entry(cat.clone()).or_default();
            item.voice = pick(&mut rnd, VOICES, used, None).to_string();
        }
        if item.opener.is_empty() {
            let used = used_open.entry(cat.clone()).or_default();
            item.opener = pick(&mut rnd, OPENERS, used, None).to_string();
        }
        if item.angle.is_empty() {
            let used = used_angle.entry(cat.clone()).or_default();
            item.angle = pick(&mut rnd, ANGLES, used, None).to_string();
        }
        let (lo, hi) = cfg.xwjl_range;
        if item.xwjl_target == 0 || !(lo..=hi).contains(&item.xwjl_target) {
            item.xwjl_target = rnd.randint(lo as i64, hi as i64) as u32;
        }
        let (lo, hi) = cfg.zjfs_range;
        if item.zjfs_target == 0 || !(lo..=hi).contains(&item.zjfs_target) {
            item.zjfs_target = rnd.randint(lo as i64, hi as i64) as u32;
        }
    }
}

// ──────────────────────── 相似度 / 质检 ────────────────────────

fn strip_punct(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '，' | '。'
                        | '！'
                        | '？'
                        | '、'
                        | '；'
                        | '：'
                        | '“'
                        | '”'
                        | '‘'
                        | '’'
                        | '"'
                        | '\''
                        | '（'
                        | '）'
                        | '('
                        | ')'
                        | '【'
                        | '】'
                        | '['
                        | ']'
                        | '《'
                        | '》'
                        | '…'
                        | '—'
                        | '-'
                        | ','
                        | '.'
                        | '!'
                        | '?'
                        | ';'
                        | ':'
                        | '~'
                        | '·'
                )
        })
        .collect()
}

pub fn zh_len(s: &str) -> usize {
    strip_punct(s).chars().count()
}

fn bigrams(s: &str) -> HashSet<String> {
    let norm: Vec<char> = strip_punct(s).chars().collect();
    if norm.len() <= 1 {
        return HashSet::new();
    }
    norm.windows(2).map(|w| w.iter().collect()).collect()
}

pub fn jaccard(a: &str, b: &str) -> f64 {
    let set_a = bigrams(a);
    let set_b = bigrams(b);
    if set_a.is_empty() || set_b.is_empty() {
        return 0.0;
    }
    let inter = set_a.intersection(&set_b).count() as f64;
    let union = set_a.union(&set_b).count() as f64;
    inter / union
}

pub fn similarity(x1: &str, z1: &str, x2: &str, z2: &str) -> f64 {
    let mut s = jaccard(x1, x2);
    if !z1.is_empty() && !z2.is_empty() {
        s = s.max(jaccard(z1, z2));
    }
    let n1: Vec<char> = strip_punct(x1).chars().collect();
    let n2: Vec<char> = strip_punct(x2).chars().collect();
    if n1.len() >= 8 && n2.len() >= 8 && n1[..8] == n2[..8] {
        s = s.max(0.9);
    }
    let t1: Vec<char> = strip_punct(z1).chars().collect();
    let t2: Vec<char> = strip_punct(z2).chars().collect();
    if t1.len() >= 8 && t2.len() >= 8 && t1[t1.len() - 8..] == t2[t2.len() - 8..] {
        s = s.max(0.6);
    }
    (s * 1000.0).round() / 1000.0
}

pub fn cliche_hits(text: &str) -> Vec<&'static str> {
    CLICHES
        .iter()
        .copied()
        .filter(|w| text.contains(w))
        .collect()
}

pub fn max_similarity(xwjl: &str, zjfs: &str, others: &[(String, String)]) -> f64 {
    others
        .iter()
        .map(|(x, z)| similarity(xwjl, zjfs, x, z))
        .fold(0.0_f64, f64::max)
}

fn weekend_class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(早八|上课|课堂|教室|听课|老师讲)").expect("weekend class regex")
    })
}

fn class_time_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(早八|上课时|课上)").expect("class time regex"))
}

pub fn quality_check(
    entry: &mut Entry,
    item: &PlanItem,
    cfg: &GenConfig,
    others: &[(String, String)],
) -> (Vec<String>, Vec<String>) {
    use crate::ai::parse::{has_meta_leak, is_placeholder_text, is_refusal_text};
    let mut hard: Vec<String> = Vec::new();
    let mut soft: Vec<String> = Vec::new();
    for (name, text) in [("行为记录", &entry.xwjl), ("总结反思", &entry.zjfs)] {
        if is_placeholder_text(text) {
            hard.push(format!("{}为空或占位", name));
        }
        if is_refusal_text(text) {
            hard.push(format!("{}像拒答", name));
        }
        if has_meta_leak(text) {
            hard.push(format!("{}混入说明/思考", name));
        }
    }
    let (lo, hi) = cfg.xwjl_range;
    let n = zh_len(&entry.xwjl);
    if (n as f64) < lo as f64 * 0.7 {
        hard.push(format!("行为记录过短（{}字）", n));
    } else if (n as f64) > hi as f64 * 1.35 {
        hard.push(format!("行为记录过长（{}字）", n));
    }
    let (lo, hi) = cfg.zjfs_range;
    let n = zh_len(&entry.zjfs);
    if (n as f64) < lo as f64 * 0.7 {
        hard.push(format!("总结反思过短（{}字）", n));
    } else if (n as f64) > hi as f64 * 1.35 {
        hard.push(format!("总结反思过长（{}字）", n));
    }
    let combined = format!("{}{}", entry.xwjl, entry.zjfs);
    let hits = cliche_hits(&combined);
    if hits.len() >= 3 {
        hard.push(format!(
            "套话偏多：{}",
            hits[..hits.len().min(4)].join("、")
        ));
    } else if !hits.is_empty() {
        soft.push(format!("含套话：{}", hits[..hits.len().min(3)].join("、")));
    }
    entry.similarity = max_similarity(&entry.xwjl, &entry.zjfs, others);
    if entry.similarity >= cfg.sim_threshold {
        hard.push(format!("与已有内容过于相似（{:.2}）", entry.similarity));
    }
    if let Some(d) = parse_iso_date(&item.date) {
        let kind = day_kind(d);
        if matches!(kind, DayKind::Weekend | DayKind::Holiday)
            && weekend_class_re().is_match(&entry.xwjl)
            && (item.calendar.contains("不用上课") || item.calendar.contains("没有课程"))
            && (kind == DayKind::Holiday || class_time_re().is_match(&entry.xwjl))
        {
            soft.push("非上课日却写到上课，建议检查".into());
        }
    }
    (hard, soft)
}

// ──────────────────────── 提示词 ────────────────────────

pub const SYSTEM_PROMPT: &str = "你在帮一位真实的中国大学生写自己的「养成教育」日常记录，内容会交给辅导员查看。你写的不是作文、不是演讲稿，而是这个学生自己随手记下的一件件小事：口吻朴素、具体、有一点生活气，偶尔不那么完美。只输出合法 JSON，不要任何解释、思考过程、Markdown 或字数说明。";

pub const STYLE_RULES: &str = "写作规则（必须全部遵守）：\n1. 第一人称，写具体的小事：地点、时间段、动作、涉及的人（只用「室友」「同学」「班长」「老师」「家人」这类泛称，不编造人名、具体分数、获奖、统计数字、专有活动名称）。\n2. 事情要小、可信、符合大学生日常，不夸大、不拔高。节假日／周末不要写成在上课；季节和日期语境要吻合。\n3. 「行为记录」写做了什么、怎么做的（经过和细节）；「总结反思」写感受、不足或小打算，两段不要互相复述。\n4. 主题只需自然体现，不要把主题名当口号反复喊，最多提到一次，也可以一次都不提。\n5. 禁止套话和作文腔：不要「新时代大学生」「综合素质」「知行合一」「落实到具体行动中」「不断提升自身」「责任与担当」「深刻认识到」；不要排比、对仗、「首先其次最后」；不要每条都以「我会继续努力」收尾。\n6. 同一批里每一条必须各不相同：开头、场景、句式、转折方式、结尾句都不能一样；不同日期的事情不能是同一件事的改写。\n7. 允许轻微口语、短句、不完美的表达，避免每句都很工整。\n8. 字数按各条给定的目标上下浮动约 15%，用汉字数计算（不含标点）。";

fn persona_block(cfg: &GenConfig) -> String {
    let p = cfg.persona.trim();
    if p.is_empty() {
        "普通本科在校生，住学校宿舍，课业和生活都比较平常。".to_string()
    } else {
        p.to_string()
    }
}

fn recent_samples(history: &[crate::studio::HistoryEntry], k: usize) -> Vec<String> {
    let mut rows: Vec<&crate::studio::HistoryEntry> =
        history.iter().filter(|h| !h.xwjl.is_empty()).collect();
    rows.sort_by(|a, b| b.date.cmp(&a.date));
    rows.iter().take(k).map(|h| preview(&h.xwjl, 120)).collect()
}

fn same_category_digest(
    history: &[crate::studio::HistoryEntry],
    category: &str,
    extra: &[String],
    k: usize,
) -> Vec<String> {
    let mut out: Vec<String> = history
        .iter()
        .filter(|h| h.category == category && !h.xwjl.is_empty())
        .map(|h| preview(&h.xwjl, 34))
        .collect();
    let keep_from = out.len().saturating_sub(k);
    out = out[keep_from..].to_vec();
    out.extend(extra.iter().cloned());
    let from = out.len().saturating_sub(k + 8);
    out[from..].to_vec()
}

#[allow(clippy::too_many_arguments)]
pub fn build_batch_prompt(
    items: &[PlanItem],
    category: &str,
    term_name: &str,
    cfg: &GenConfig,
    history: &[crate::studio::HistoryEntry],
    prior_digest: &[String],
    avoid_texts: &[String],
    hint: &str,
) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("【关于我】{}", persona_block(cfg)));
    if !term_name.is_empty() {
        lines.push(format!("【学期】{}", term_name));
    }
    lines.push(format!("【本次主题（好习惯类别）】{}", category));
    let samples = recent_samples(history, 3);
    if !samples.is_empty() {
        lines.push("【我以前写过的记录（只参考口吻和长短，绝对不要复用其中的事情和句子）】".into());
        for s in &samples {
            lines.push(format!("  - {}", s));
        }
    }
    let digest = same_category_digest(history, category, prior_digest, 10);
    if !digest.is_empty() {
        lines.push("【这个主题下已经写过的事情（本次必须避开这些事和说法）】".into());
        for s in &digest {
            lines.push(format!("  - {}…", s));
        }
    }
    if !avoid_texts.is_empty() {
        lines.push("【上一次生成的内容与下面这些太像了，请换完全不同的事情和写法】".into());
        for t in avoid_texts {
            lines.push(format!("  - {}", preview(t, 60)));
        }
    }
    if !cfg.extra_rules.trim().is_empty() {
        lines.push(format!("【我的额外要求】{}", cfg.extra_rules.trim()));
    }
    if !hint.trim().is_empty() {
        lines.push(format!("【这一条的特别说明】{}", hint.trim()));
    }
    lines.push(String::new());
    lines.push(format!(
        "请一次写出 {} 条互不相同的记录，每条对应下面的一天：",
        items.len()
    ));
    for (i, it) in items.iter().enumerate() {
        lines.push(format!(
            "{}. 日期语境：{}\n   参考场景（可按主题微调，别生硬套用）：{}\n   叙述风格：{}\n   开头方式：{}\n   总结反思方向：{}\n   字数：行为记录约 {} 字，总结反思约 {} 字",
            i + 1, it.calendar, it.scene, it.voice, it.opener, it.angle, it.xwjl_target, it.zjfs_target
        ));
    }
    lines.push(String::new());
    lines.push(STYLE_RULES.to_string());
    lines.push(String::new());
    lines.push(
        "严格输出如下 JSON（entries 的顺序和编号与上面一一对应，字段必须是完整的中文内容）：\n{\"entries\":[{\"id\":1,\"XWJL\":\"行为记录正文\",\"ZJFS\":\"总结反思正文\"}]}"
            .to_string(),
    );
    lines.join("\n")
}

// ──────────────────────── 本地模板 ────────────────────────

pub fn template_entry(item: &PlanItem, rnd: &mut PyRandom) -> (String, String) {
    let opener = rnd.choice(FB_OPEN).replace("{wd}", &item.weekday);
    let scene = item.scene.trim_end_matches('。');
    let x = format!("{}{}。{}", opener, scene, rnd.choice(FB_MID));
    let z = rnd.choice(FB_REF).to_string();
    (x, z)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dates(start: &str, n: i64) -> Vec<NaiveDate> {
        let d0 = NaiveDate::parse_from_str(start, "%Y-%m-%d").unwrap();
        (0..n).map(|i| d0 + chrono::Duration::days(i)).collect()
    }

    #[test]
    fn balance_skips_full_category_and_alternates() {
        let mut counts = HashMap::new();
        counts.insert("A".to_string(), 5);
        counts.insert("B".to_string(), 0);
        counts.insert("C".to_string(), 0);
        let plan = build_plan(
            &dates("2026-12-14", 6),
            &["A".into(), "B".into(), "C".into()],
            &counts,
            PlanStrategy::Balance,
            None,
            Some(1),
        );
        let cats: Vec<&str> = plan.iter().map(|p| p.category.as_str()).collect();
        assert_eq!(cats.iter().filter(|c| **c == "A").count(), 0);
        assert_eq!(cats.iter().filter(|c| **c == "B").count(), 3);
        assert_eq!(cats.iter().filter(|c| **c == "C").count(), 3);
        for w in cats.windows(2) {
            assert_ne!(w[0], w[1]);
        }
    }

    #[test]
    fn rotate_fixed_subset_modes() {
        let cats: Vec<String> = ["A", "B", "C"].iter().map(|s| s.to_string()).collect();
        let plan = build_plan(
            &dates("2026-12-14", 8),
            &cats,
            &HashMap::new(),
            PlanStrategy::Rotate,
            None,
            Some(3),
        );
        let seq: Vec<&str> = plan.iter().map(|p| p.category.as_str()).collect();
        for w in seq.windows(2) {
            let diff = (cats.iter().position(|c| c == w[1]).unwrap() as i64
                - cats.iter().position(|c| c == w[0]).unwrap() as i64)
                .rem_euclid(3);
            assert_eq!(diff, 1);
        }
        let plan = build_plan(
            &dates("2026-12-14", 5),
            &cats,
            &HashMap::new(),
            PlanStrategy::Fixed,
            Some(&["B".into(), "C".into()]),
            Some(3),
        );
        assert!(plan.iter().all(|p| p.category == "B"));

        let cats4: Vec<String> = ["A", "B", "C", "D"].iter().map(|s| s.to_string()).collect();
        let plan = build_plan(
            &dates("2026-12-14", 8),
            &cats4,
            &HashMap::new(),
            PlanStrategy::Subset,
            Some(&["C".into(), "D".into()]),
            Some(3),
        );
        assert!(plan.iter().all(|p| p.category == "C" || p.category == "D"));
    }

    #[test]
    fn day_kind_and_hint() {
        assert_eq!(
            day_kind(NaiveDate::from_ymd_opt(2026, 12, 12).unwrap()),
            DayKind::Weekend
        );
        assert_eq!(
            day_kind(NaiveDate::from_ymd_opt(2026, 12, 14).unwrap()),
            DayKind::Weekday
        );
        assert_eq!(
            day_kind(NaiveDate::from_ymd_opt(2026, 10, 3).unwrap()),
            DayKind::Holiday
        );
        assert_eq!(
            day_kind(NaiveDate::from_ymd_opt(2026, 7, 15).unwrap()),
            DayKind::Holiday
        );
        let hint = calendar_hint(NaiveDate::from_ymd_opt(2026, 12, 12).unwrap());
        assert!(hint.contains("周六") && hint.contains("冬天"));
    }

    #[test]
    fn enrich_scene_variety_and_targets() {
        let cfg = GenConfig::default();
        let mut wd_dates: Vec<NaiveDate> = (0..5)
            .map(|i| NaiveDate::from_ymd_opt(2026, 12, 14).unwrap() + chrono::Duration::days(i))
            .collect();
        wd_dates.push(NaiveDate::from_ymd_opt(2026, 12, 21).unwrap());
        let mut plan: Vec<PlanItem> = wd_dates
            .iter()
            .map(|d| PlanItem::new(d.format("%Y-%m-%d").to_string(), "A".into()))
            .collect();
        enrich_plan(&mut plan, &cfg, Some(5));
        let scenes: Vec<&str> = plan.iter().map(|p| p.scene.as_str()).collect();
        let uniq: HashSet<&&str> = scenes.iter().collect();
        assert_eq!(uniq.len(), scenes.len(), "同类别场景应两两不同");
        for p in &plan {
            assert!((cfg.xwjl_range.0..=cfg.xwjl_range.1).contains(&p.xwjl_target));
            assert!((cfg.zjfs_range.0..=cfg.zjfs_range.1).contains(&p.zjfs_target));
        }
        // 周末场景不带 wd 标签
        let tag_of = |scene: &str| {
            SCENES
                .iter()
                .find(|(_, t)| *t == scene)
                .map(|(tag, _)| *tag)
        };
        let mut we_plan = vec![
            PlanItem::new("2026-12-12".into(), "A".into()),
            PlanItem::new("2026-12-13".into(), "A".into()),
        ];
        enrich_plan(&mut we_plan, &cfg, Some(5));
        for p in &we_plan {
            assert_ne!(tag_of(&p.scene), Some("wd"));
        }
        // 预置场景保持不变
        let mut keep = vec![PlanItem {
            scene: "早八课前提前到教室，把前排的座位和讲台桌面收拾了一下".into(),
            ..PlanItem::new("2026-12-14".into(), "A".into())
        }];
        enrich_plan(&mut keep, &cfg, Some(5));
        assert_eq!(
            keep[0].scene,
            "早八课前提前到教室，把前排的座位和讲台桌面收拾了一下"
        );
    }

    #[test]
    fn similarity_rules() {
        let a = "今天早上下雨了呀".to_string() + &"我".repeat(30);
        let b = "今天早上下雨了呀".to_string() + &"他".repeat(30);
        assert!(similarity(&a, "", &b, "") >= 0.9);
        assert_eq!(
            similarity("甲乙丙丁", "一二三四", "完全无关的内容写点别的", "别的事情"),
            0.0
        );
    }

    #[test]
    fn summarize_includes_empty_and_unknown() {
        let records = vec![
            ("A".to_string(), "2026-09-03".to_string()),
            ("A".to_string(), "2026-09-01".to_string()),
            ("未知类".to_string(), "2026-09-02".to_string()),
        ];
        let out = summarize_term(&["A".into(), "B".into()], &records);
        let get = |c: &str| out.iter().find(|s| s.category == c).unwrap();
        assert_eq!(get("B").count, 0);
        assert_eq!(get("未知类").count, 1);
        assert_eq!(get("A").dates, vec!["2026-09-01", "2026-09-03"]);
    }

    #[test]
    fn quality_check_hard_rules() {
        let cfg = GenConfig::default();
        let mut item = PlanItem::new("2026-12-14".into(), "A".into());
        item.calendar = calendar_hint(NaiveDate::from_ymd_opt(2026, 12, 14).unwrap());
        let cliche = "新时代大学生要知行合一，不断提升自身，总之要弘扬正能量，首先做好自己其次帮助别人最后共同进步。".repeat(4);
        let mut e = Entry::new("2026-12-14".into(), "A".into());
        e.xwjl = cliche.clone();
        e.zjfs = cliche;
        let (hard, _) = quality_check(&mut e, &item, &cfg, &[]);
        assert!(hard.iter().any(|h| h.contains("套话偏多")));

        let mut short = Entry::new("2026-12-14".into(), "A".into());
        short.xwjl = "今天扫地。".into();
        short.zjfs = "还可以。".into();
        let (hard, _) = quality_check(&mut short, &item, &cfg, &[]);
        assert!(hard.iter().any(|h| h.contains("过短")));
    }

    #[test]
    fn batch_prompt_contains_context() {
        let cfg = GenConfig::default();
        let mut plan: Vec<PlanItem> = dates("2026-12-14", 2)
            .iter()
            .map(|d| PlanItem::new(d.format("%Y-%m-%d").to_string(), "A".into()))
            .collect();
        enrich_plan(&mut plan, &cfg, Some(7));
        let history = vec![
            crate::studio::HistoryEntry {
                date: "2026-09-01".into(),
                category: "A".into(),
                xwjl: "同类别旧内容记录一下擦黑板的事情".into(),
                zjfs: "z".into(),
            },
            crate::studio::HistoryEntry {
                date: "2026-09-05".into(),
                category: "B".into(),
                xwjl: "清晨我把宿舍的桌子擦了一遍又帮同学带了早餐回来大家一起吃".into(),
                zjfs: "z".into(),
            },
        ];
        let prompt = build_batch_prompt(&plan, "A", "2026秋", &cfg, &history, &[], &[], "");
        assert!(prompt.contains("A"));
        for p in &plan {
            assert!(prompt.contains(&p.calendar));
        }
        assert!(prompt.contains("清晨我把宿舍的桌子擦了一遍"));
        assert!(prompt.contains("已经写过"));
        assert!(prompt.contains(STYLE_RULES.lines().next().unwrap()));
    }
}
