//! 运行日志：以 tracing 为唯一后端。
//!
//! - `tracing` 事件经 [`LogLayer`] 写入内存环形缓冲（最多 2000 条）、每日文件，
//!   并以前端事件 `qlit://log` 实时推送。
//! - 所有消息在落盘/发送前统一脱敏：Cookie、JSESSIONID、JWT、Bearer、
//!   常见 API Key 形态一律替换。
//! - 文件按天轮转，保留 7 天。

use std::collections::VecDeque;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use chrono::Local;
use parking_lot::Mutex;
use regex::Regex;
use tauri::{AppHandle, Emitter};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

use crate::dto::LogEvent;
use crate::error::{AppError, AppResult};

const MAX_MEMORY_ENTRIES: usize = 2000;
const RETAIN_DAYS: i64 = 7;
/// 单日单个日志文件大小上限，超限轮转到 -2/-3 后缀。
const MAX_LOG_FILE_BYTES: u64 = 16 * 1024 * 1024;

// ──────────────────────── 脱敏 ────────────────────────

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static log regex must compile")
}

fn jsession_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)(JSESSIONID=)[^;\s]+"))
}

fn cookie_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)(Cookie:\s*)[^\r\n]+"))
}

fn jwt_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b"))
}

fn api_key_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"\b(?:sk-|AIza|gsk_)[A-Za-z0-9_\-]{16,}\b"))
}

fn kv_secret_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex(
            r"(?i)\b(api[_-]?key|access[_-]?token|password|passwd|secret|token|authorization)\s*[:=]\s*[^\s,;]+",
        )
    })
}

fn bearer_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)(Bearer\s+)[A-Za-z0-9._\-]{16,}"))
}

/// 脱敏：凭据形态一律替换。宁可误伤，不可泄漏。
pub fn redact(text: &str) -> String {
    let out = jsession_re().replace_all(text, "$1[REDACTED]").to_string();
    let out = cookie_re().replace_all(&out, "$1[REDACTED]").to_string();
    let out = jwt_re().replace_all(&out, "[REDACTED-JWT]").to_string();
    let out = api_key_re().replace_all(&out, "[REDACTED-KEY]").to_string();
    let out = bearer_re().replace_all(&out, "$1[REDACTED]").to_string();
    kv_secret_re().replace_all(&out, "[REDACTED]").to_string()
}

// ──────────────────────── 日志中枢 ────────────────────────

struct LogFile {
    date: String,
    handle: File,
}

pub struct LogHub {
    entries: Mutex<VecDeque<LogEvent>>,
    file: Mutex<Option<LogFile>>,
    app: Mutex<Option<AppHandle>>,
    log_dir: Mutex<Option<PathBuf>>,
}

impl LogHub {
    fn new() -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(MAX_MEMORY_ENTRIES)),
            file: Mutex::new(None),
            app: Mutex::new(None),
            log_dir: Mutex::new(None),
        }
    }

    pub fn attach(&self, app: AppHandle, log_dir: PathBuf) {
        let _ = fs::create_dir_all(&log_dir);
        *self.app.lock() = Some(app);
        *self.log_dir.lock() = Some(log_dir.clone());
        cleanup_old_logs(&log_dir);
    }

    pub fn log_dir(&self) -> Option<PathBuf> {
        self.log_dir.lock().clone()
    }

    pub fn record(&self, level: &str, target: &str, message: &str) {
        let sanitized = redact(message);
        let event = LogEvent {
            ts: Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
            level: normalize_level(level).to_string(),
            message: sanitized,
            target: target.to_string(),
        };

        {
            let mut entries = self.entries.lock();
            if entries.len() >= MAX_MEMORY_ENTRIES {
                entries.pop_front();
            }
            entries.push_back(event.clone());
        }

        self.write_file(&event);

        // 先克隆句柄再释放锁：2021 edition 下 if-let 条件临时值会活到块尾，
        // 持锁 emit 时若接收端回头读日志会自死锁。
        let app = self.app.lock().clone();
        if let Some(app) = app {
            let _ = app.emit("qlit://log", event);
        }
    }

    fn write_file(&self, event: &LogEvent) {
        let Some(dir) = self.log_dir.lock().clone() else {
            return;
        };
        let today = Local::now().format("%Y-%m-%d").to_string();
        let mut guard = self.file.lock();
        let needs_rotate = guard.as_ref().map(|f| f.date != today).unwrap_or(true)
            || self.current_file_too_large(&dir, &guard);
        if needs_rotate {
            let path = self.rotated_path(&dir, &today);
            match OpenOptions::new().create(true).append(true).open(&path) {
                Ok(handle) => {
                    *guard = Some(LogFile {
                        date: today,
                        handle,
                    })
                }
                Err(_) => return,
            }
        }
        if let Some(current) = guard.as_mut() {
            let _ = writeln!(
                current.handle,
                "{} [{}] [{}] {}",
                event.ts, event.level, event.target, event.message
            );
            let _ = current.handle.flush();
        }
    }

    fn current_file_too_large(&self, dir: &Path, guard: &Option<LogFile>) -> bool {
        let Some(current) = guard else { return false };
        let path = dir.join(format!("qlit-{}.log", current.date));
        fs::metadata(&path)
            .map(|m| m.len() > MAX_LOG_FILE_BYTES)
            .unwrap_or(false)
    }

    /// 当天主日志已超限时返回轮转名（qlit-日期-2.log / -3.log…），否则主名。
    fn rotated_path(&self, dir: &Path, today: &str) -> PathBuf {
        let main = dir.join(format!("qlit-{}.log", today));
        let too_large = |p: &Path| {
            fs::metadata(p)
                .map(|m| m.len() > MAX_LOG_FILE_BYTES)
                .unwrap_or(false)
        };
        if !too_large(&main) {
            return main;
        }
        for n in 2..100 {
            let candidate = dir.join(format!("qlit-{}-{}.log", today, n));
            if !too_large(&candidate) {
                return candidate;
            }
        }
        main
    }

    pub fn entries(&self) -> Vec<LogEvent> {
        self.entries.lock().iter().cloned().collect()
    }

    pub fn clear(&self) {
        self.entries.lock().clear();
        // 关闭当前文件句柄并删除磁盘上的日志（含轮转文件），下次写入时重开。
        *self.file.lock() = None;
        if let Some(dir) = self.log_dir.lock().clone() {
            if let Ok(rd) = fs::read_dir(&dir) {
                for entry in rd.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with("qlit-") && name.ends_with(".log") {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }
    }

    /// 导出当前内存中的日志到带时间戳的文本文件，返回路径。
    pub fn export(&self) -> AppResult<String> {
        let Some(dir) = self.log_dir.lock().clone() else {
            return Err(AppError::storage("日志目录尚未初始化"));
        };
        let export_dir = dir.join("exports");
        fs::create_dir_all(&export_dir)?;
        let path = export_dir.join(format!(
            "qlit-log-{}.txt",
            Local::now().format("%Y%m%d-%H%M%S")
        ));
        let mut body = String::new();
        for entry in self.entries() {
            body.push_str(&format!(
                "{} [{}] [{}] {}\n",
                entry.ts, entry.level, entry.target, entry.message
            ));
        }
        fs::write(&path, body)?;
        Ok(path.display().to_string())
    }
}

impl Default for LogHub {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize_level(level: &str) -> &'static str {
    match level.to_ascii_uppercase().as_str() {
        "TRACE" => "TRACE",
        "DEBUG" => "DEBUG",
        "INFO" => "INFO",
        "WARN" => "WARN",
        "ERROR" => "ERROR",
        _ => "INFO",
    }
}

fn cleanup_old_logs(dir: &Path) {
    let cutoff = Local::now().date_naive() - chrono::Duration::days(RETAIN_DAYS);
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(stem) = name
            .strip_prefix("qlit-")
            .and_then(|s| s.strip_suffix(".log"))
        else {
            continue;
        };
        // 轮转文件 stem 为 YYYY-MM-DD-N，取日期部分判定过期。
        let stem = if stem.len() > 10 {
            stem.split('-').take(3).collect::<Vec<_>>().join("-")
        } else {
            stem.to_string()
        };
        if let Ok(date) = chrono::NaiveDate::parse_from_str(&stem, "%Y-%m-%d") {
            if date < cutoff {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

// ──────────────────────── tracing Layer ────────────────────────

pub struct LogLayer {
    hub: Arc<LogHub>,
}

impl LogLayer {
    pub fn new(hub: Arc<LogHub>) -> Self {
        Self { hub }
    }
}

impl<S> Layer<S> for LogLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        let Some(message) = visitor.message else {
            return;
        };
        if message.trim().is_empty() {
            return;
        }
        let metadata = event.metadata();
        self.hub
            .record(metadata.level().as_str(), metadata.target(), &message);
    }
}

#[derive(Default)]
struct MessageVisitor {
    message: Option<String>,
}

impl Visit for MessageVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = Some(value.to_string());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.message = Some(format!("{:?}", value));
        }
    }
}

/// 全局日志中枢（Tauri 命令与 tracing Layer 共享）。
pub fn hub() -> Arc<LogHub> {
    static HUB: OnceLock<Arc<LogHub>> = OnceLock::new();
    HUB.get_or_init(|| Arc::new(LogHub::new())).clone()
}

/// 初始化日志。若全局 subscriber 已设置（测试场景），忽略错误。
pub fn init(app: AppHandle, log_dir: PathBuf) {
    let hub = hub();
    hub.attach(app, log_dir);

    // 业务日志使用简短 target（app/fill/auth/...），因此默认级别必须是 info；
    // 第三方依赖保持 warn，避免连接池/窗口事件刷屏。
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(
            "info,hyper=warn,h2=warn,reqwest=warn,rustls=warn,tokio=warn,tao=warn,wry=warn,             qlit_yangcheng_helper_lib=debug",
        )
    });
    let registry = tracing_subscriber::registry()
        .with(filter)
        .with(LogLayer::new(hub));
    let _ = registry.try_init();
    tracing::info!(target: "app", "日志系统已初始化");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_jsessionid_values() {
        let out = redact("Cookie: JSESSIONID=ABCDEF0123456789.tomlcat1; HHMM=18");
        assert!(!out.contains("ABCDEF0123456789"));
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn redacts_jwt_and_keys() {
        let out = redact(
            "got eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJVadQssw5c key sk-abcdefghijklmnopqrstuvwxyz123456",
        );
        assert!(!out.contains("SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJVadQssw5c"));
        assert!(!out.contains("abcdefghijklmnopqrstuvwxyz123456"));
    }

    #[test]
    fn redacts_bearer_tokens() {
        let out = redact("Access Bearer abcdefghijklmnopqrstuvwxyz0123456789");
        assert!(out.contains("Bearer [REDACTED]"));
    }

    #[test]
    fn redacts_kv_secrets() {
        let out = redact("api_key=sk-plain-value-1234567890 password: hunter2 token=abc.def.ghi");
        assert!(!out.contains("plain-value"));
        assert!(!out.contains("hunter2"));
        assert!(!out.contains("abc.def.ghi"));
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn memory_buffer_is_bounded() {
        let hub = LogHub::new();
        for i in 0..(MAX_MEMORY_ENTRIES + 50) {
            hub.record("INFO", "test", &format!("entry {}", i));
        }
        let entries = hub.entries();
        assert_eq!(entries.len(), MAX_MEMORY_ENTRIES);
        assert!(entries[0].message.contains("entry 50"));
    }

    #[test]
    fn export_writes_current_entries() {
        let dir = tempfile::tempdir().unwrap();
        let hub = LogHub::new();
        *hub.log_dir.lock() = Some(dir.path().to_path_buf());
        hub.record("INFO", "test", "hello");
        let path = hub.export().unwrap();
        let body = fs::read_to_string(path).unwrap();
        assert!(body.contains("[INFO] [test] hello"));
    }
}
