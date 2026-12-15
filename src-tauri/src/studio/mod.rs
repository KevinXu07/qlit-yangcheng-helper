pub mod engine;
pub mod generate;
pub mod pyrand;
pub mod service;

pub use engine::{
    build_batch_prompt, build_plan, calendar_hint, day_kind, enrich_plan, history_from_records,
    quality_check, summarize_term, template_entry, DayKind, Entry, GenConfig, PlanItem,
    PlanStrategy, TermStat,
};
pub use generate::{generate_all, regenerate_one, AiBatchCaller, HistoryEntry};
pub use pyrand::PyRandom;
