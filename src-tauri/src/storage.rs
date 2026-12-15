//! 非敏感设置持久化 + 旧版数据检测。
//!
//! 设置存放于应用数据目录的 settings.json；绝不包含明文 AI Key 或 session。
//! 旧版数据只做**检测与非敏感设置合并**，不自动导入或删除凭据文件：
//! 凭据迁移必须由用户显式触发（见 `import_legacy_session`）。

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::ai::prompt::sanitize_prompt_template;
use crate::dto::{AppSettings, MigrationReport};
use crate::error::{AppError, AppResult};

pub struct Storage {
    settings_path: PathBuf,
}

impl Storage {
    pub fn new(app_data_dir: &Path) -> Self {
        Self {
            settings_path: app_data_dir.join("settings.json"),
        }
    }

    #[cfg(test)]
    pub fn with_path(path: PathBuf) -> Self {
        Self {
            settings_path: path,
        }
    }

    pub fn settings_path(&self) -> &Path {
        &self.settings_path
    }

    pub fn load_settings(&self) -> AppSettings {
        let Ok(raw) = fs::read_to_string(&self.settings_path) else {
            return AppSettings::default();
        };
        let parsed: Result<AppSettings, _> = serde_json::from_str(&raw);
        let mut settings: AppSettings = match parsed {
            Ok(value) => value,
            Err(err) => {
                // 损坏时先备份原文件再回退默认，避免静默丢弃用户设置。
                tracing::warn!(target: "storage", "settings.json 解析失败，已备份并回退默认：{}", err);
                let backup = self.settings_path.with_extension("json.bak");
                if !backup.exists() {
                    let _ = fs::copy(&self.settings_path, &backup);
                }
                AppSettings::default()
            }
        };
        settings.prompt_template = sanitize_prompt_template(&settings.prompt_template);
        settings
    }

    /// 原子写入：临时文件刷盘 + rename + 目录刷盘，避免断电留下空文件。
    pub fn save_settings(&self, settings: &AppSettings) -> AppResult<()> {
        if let Some(parent) = self.settings_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut sanitized = settings.clone();
        sanitized.prompt_template = sanitize_prompt_template(&sanitized.prompt_template);
        let body = serde_json::to_string_pretty(&sanitized)?;
        let tmp = self.settings_path.with_extension("json.tmp");
        crate::auth::platform_capture::write_synced(&tmp, body.as_bytes())?;
        fs::rename(&tmp, &self.settings_path)?;
        // 目录项刷盘（Windows 上打开目录同步不可靠，失败忽略；Unix 有效）。
        if let Some(parent) = self.settings_path.parent() {
            if let Ok(dir) = fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    }
}

// ──────────────────────── 旧版数据 ────────────────────────

/// 旧版运行时目录：`~/.campus_auth`。
pub fn legacy_dir() -> Option<PathBuf> {
    home_dir().map(|home| home.join(".campus_auth"))
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
}

/// 检测旧版数据，并把**非敏感设置**合并进新配置。
///
/// 不导入凭据、不删除任何旧文件；`legacy_session_present` 等标志交给前端提示用户
/// 选择是否导入（`import_legacy_session`）。
pub fn scan_and_merge_legacy(storage: &Storage) -> MigrationReport {
    let mut report = MigrationReport {
        checked: true,
        ..Default::default()
    };
    let Some(dir) = legacy_dir() else {
        report.notes.push("无法定位用户目录，跳过旧版检测".into());
        return report;
    };
    if !dir.exists() {
        return report;
    }

    report.legacy_session_present = dir.join("session.txt").exists();
    report.dpapi_present = dir.join("session.dpapi").exists() || dir.join("ai_key.dpapi").exists();
    if report.dpapi_present {
        report.notes.push(
            "检测到旧 Windows 版 DPAPI 凭据文件；本版不解密 DPAPI，请重新登录后手动导入 session。"
                .into(),
        );
    }
    if report.legacy_session_present {
        report.notes.push(
            "检测到旧版明文 session.txt；可手动选择导入（导入后建议自行删除该文件）。".into(),
        );
    }

    let legacy_settings_path = dir.join("settings.json");
    if !legacy_settings_path.exists() {
        return report;
    }
    let Ok(raw) = fs::read_to_string(&legacy_settings_path) else {
        report.notes.push("读取旧版 settings.json 失败".into());
        return report;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
        report
            .notes
            .push("旧版 settings.json 格式异常，未合并".into());
        return report;
    };

    if let Some(key) = map.get("ai_key").and_then(Value::as_str) {
        if !key.trim().is_empty() {
            report.legacy_ai_key_present = true;
            report.notes.push(
                "旧版 settings.json 含有明文 AI Key；出于安全考虑不会自动导入，请重新填写。".into(),
            );
        }
    }

    // 只在新版设置尚不存在时合并一次：否则每次启动都会把用户已改的新设置
    // 被旧版值覆盖回去。
    if storage.settings_path().exists() {
        report.notes.push("已存在新版设置，跳过旧版设置合并".into());
        return report;
    }
    let current = storage.load_settings();
    let mut merged = current.clone();
    merge_legacy_settings(&mut merged, &map, &mut report);
    if !report.settings_merged.is_empty() {
        if let Err(err) = storage.save_settings(&merged) {
            report.notes.push(format!(
                "旧版设置合并后保存失败：{}",
                crate::error::preview(&err.to_string(), 120)
            ));
        }
    }
    report
}

/// 读取旧版明文 session 值（不写入任何位置）。返回规范化后的 JSESSIONID。
pub fn read_legacy_session() -> AppResult<Option<String>> {
    let Some(dir) = legacy_dir() else {
        return Ok(None);
    };
    let path = dir.join("session.txt");
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| AppError::storage(format!("读取旧版 session.txt 失败：{}", e)))?;
    let normalized = crate::secrets::normalize_session_input(&raw);
    if normalized.is_empty() {
        Ok(None)
    } else {
        Ok(Some(normalized))
    }
}

/// 合并非敏感设置键；绝不合并 ai_key/session。
fn merge_legacy_settings(
    settings: &mut AppSettings,
    legacy: &serde_json::Map<String, Value>,
    report: &mut MigrationReport,
) {
    let mut merge_str = |key: &str, target: &mut String| {
        if let Some(value) = legacy.get(key).and_then(Value::as_str) {
            if !value.trim().is_empty() {
                *target = value.to_string();
                report.settings_merged.push(key.to_string());
            }
        }
    };
    merge_str("ai_base", &mut settings.ai_base);
    merge_str("ai_model", &mut settings.ai_model);
    merge_str("ai_style", &mut settings.ai_style);
    merge_str("style", &mut settings.ai_style);
    merge_str("theme_mode", &mut settings.theme_mode);
    merge_str("exclude_dates", &mut settings.exclude_dates);
    merge_str("category_text", &mut settings.category_text);
    merge_str("category_mode", &mut settings.category_mode);

    if let Some(prompt) = legacy.get("prompt_template").and_then(Value::as_str) {
        if !prompt.trim().is_empty() {
            settings.prompt_template = sanitize_prompt_template(prompt);
            report.settings_merged.push("prompt_template".into());
        }
    }
    if let Some(cat) = legacy.get("category").and_then(Value::as_str) {
        if !cat.trim().is_empty() && settings.category_text.is_empty() {
            settings.category_text = cat.to_string();
            report.settings_merged.push("category".into());
        }
    }

    let mut merge_u32 = |key: &str, target: &mut u32| {
        if let Some(value) = legacy.get(key).and_then(Value::as_u64) {
            *target = value as u32;
            report.settings_merged.push(key.to_string());
        }
    };
    merge_u32("xwjl_min", &mut settings.xwjl_min);
    merge_u32("xwjl_max", &mut settings.xwjl_max);
    merge_u32("zjfs_min", &mut settings.zjfs_min);
    merge_u32("zjfs_max", &mut settings.zjfs_max);

    // mac 版 retry/interval 以字符串形式存储
    if let Some(value) = legacy.get("retry") {
        let parsed = value
            .as_u64()
            .or_else(|| value.as_str().and_then(|s| s.trim().parse::<u64>().ok()));
        if let Some(v) = parsed {
            settings.retry = v as u32;
            report.settings_merged.push("retry".into());
        }
    }
    if let Some(value) = legacy.get("interval") {
        let parsed = value
            .as_f64()
            .or_else(|| value.as_str().and_then(|s| s.trim().parse::<f64>().ok()));
        if let Some(v) = parsed {
            settings.interval = v;
            report.settings_merged.push("interval".into());
        }
    }
    if let Some(value) = legacy.get("skip_weekend").and_then(Value::as_bool) {
        settings.skip_weekend = value;
        report.settings_merged.push("skip_weekend".into());
    }
    if let Some(value) = legacy.get("force_override").and_then(Value::as_bool) {
        settings.force_override = value;
        report.settings_merged.push("force_override".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_storage() -> (tempfile::TempDir, Storage) {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::with_path(dir.path().join("settings.json"));
        (dir, storage)
    }

    #[test]
    fn settings_roundtrip() {
        let (_dir, storage) = temp_storage();
        let settings = AppSettings {
            ai_model: "glm-4-plus".into(),
            skip_weekend: true,
            ..Default::default()
        };
        storage.save_settings(&settings).unwrap();
        let loaded = storage.load_settings();
        assert_eq!(loaded.ai_model, "glm-4-plus");
        assert!(loaded.skip_weekend);
    }

    #[test]
    fn settings_never_contain_secret_fields() {
        let json = serde_json::to_string(&AppSettings::default()).unwrap();
        assert!(!json.contains("\"ai_key\":"), "不得包含 AI Key 字段");
        assert!(!json.contains("jsession"), "不得包含 session 字段");
    }

    #[test]
    fn corrupt_settings_fall_back_to_default() {
        let (_dir, storage) = temp_storage();
        fs::write(storage.settings_path(), "{not json").unwrap();
        let loaded = storage.load_settings();
        assert!(loaded.ai_model.is_empty());
        assert_eq!(loaded.theme_mode, "system");
    }

    #[test]
    fn merge_legacy_settings_keys() {
        let mut settings = AppSettings::default();
        let mut report = MigrationReport::default();
        let legacy = serde_json::json!({
            "ai_base": "https://api.example.com/v1",
            "ai_model": "glm-4-plus",
            "ai_key": "sk-should-not-merge",
            "xwjl_min": 200,
            "retry": "2",
            "interval": "1.5",
            "skip_weekend": true,
            "prompt_template": "自定义 {category} {material}",
        })
        .as_object()
        .unwrap()
        .clone();
        merge_legacy_settings(&mut settings, &legacy, &mut report);
        assert_eq!(settings.ai_base, "https://api.example.com/v1");
        assert_eq!(settings.ai_model, "glm-4-plus");
        assert_eq!(settings.xwjl_min, 200);
        assert_eq!(settings.retry, 2);
        assert!((settings.interval - 1.5).abs() < f64::EPSILON);
        assert!(settings.skip_weekend);
        let serialized = serde_json::to_string(&settings).unwrap();
        assert!(!serialized.contains("sk-should-not-merge"));
    }
}
