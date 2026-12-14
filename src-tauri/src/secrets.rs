//! 操作系统钥匙串凭据存储。
//!
//! 取代旧版 Windows DPAPI `.dpapi` 文件和 macOS 明文 `session.txt`：
//! - Windows: Credential Manager
//! - macOS:   Keychain
//! - Linux:   Secret Service（gnome-keyring / keepassxc 等）
//!
//! 通过 [`SecretStore`] trait 抽象，单元测试与 headless CI 使用内存实现，
//! 不触碰真实钥匙串。

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use crate::error::AppError;

pub const SERVICE_NAME: &str = "qlit-yangcheng-helper";
pub const KEY_CAMPUS_SESSION: &str = "campus-session";
pub const KEY_AI_KEY: &str = "ai-key";

/// 凭据读写抽象。所有实现必须保证：写入后可读回、删除幂等。
pub trait SecretStore: Send + Sync {
    fn set(&self, key: &str, value: &str) -> Result<(), AppError>;
    fn get(&self, key: &str) -> Result<Option<String>, AppError>;
    fn delete(&self, key: &str) -> Result<(), AppError>;
    fn backend_name(&self) -> &'static str;
}

// ──────────────────────── 系统钥匙串实现 ────────────────────────

pub struct KeyringStore;

impl KeyringStore {
    fn entry(key: &str) -> Result<keyring::Entry, AppError> {
        keyring::Entry::new(SERVICE_NAME, key)
            .map_err(|e| AppError::secret(format!("无法初始化钥匙串条目：{}", preview_err(&e))))
    }
}

fn preview_err(err: &dyn fmt::Display) -> String {
    crate::error::preview(&err.to_string(), 160)
}

impl SecretStore for KeyringStore {
    fn set(&self, key: &str, value: &str) -> Result<(), AppError> {
        if value.is_empty() {
            return Err(AppError::secret("拒绝写入空凭据"));
        }
        Self::entry(key)?
            .set_password(value)
            .map_err(|e| AppError::secret(format!("写入钥匙串失败：{}", preview_err(&e))))
    }

    fn get(&self, key: &str) -> Result<Option<String>, AppError> {
        match Self::entry(key)?.get_password() {
            Ok(value) => {
                if value.trim().is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(value))
                }
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(AppError::secret(format!(
                "读取钥匙串失败：{}",
                preview_err(&err)
            ))),
        }
    }

    fn delete(&self, key: &str) -> Result<(), AppError> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(AppError::secret(format!(
                "删除钥匙串条目失败：{}",
                preview_err(&err)
            ))),
        }
    }

    fn backend_name(&self) -> &'static str {
        if cfg!(target_os = "windows") {
            "windows-credential-manager"
        } else if cfg!(target_os = "macos") {
            "macos-keychain"
        } else {
            "linux-secret-service"
        }
    }
}

// ──────────────────────── 内存实现（测试 / CI） ────────────────────────

#[derive(Default)]
pub struct MemorySecretStore {
    inner: Mutex<HashMap<String, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemorySecretStore {
    fn set(&self, key: &str, value: &str) -> Result<(), AppError> {
        if value.is_empty() {
            return Err(AppError::secret("拒绝写入空凭据"));
        }
        self.inner
            .lock()
            .map_err(|_| AppError::secret("内存锁损坏"))?
            .insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<String>, AppError> {
        Ok(self
            .inner
            .lock()
            .map_err(|_| AppError::secret("内存锁损坏"))?
            .get(key)
            .cloned())
    }

    fn delete(&self, key: &str) -> Result<(), AppError> {
        self.inner
            .lock()
            .map_err(|_| AppError::secret("内存锁损坏"))?
            .remove(key);
        Ok(())
    }

    fn backend_name(&self) -> &'static str {
        "memory"
    }
}

// ──────────────────────── 进程内保险库 ────────────────────────

/// 凭据保险库：系统钥匙串 + 进程内存。
///
/// 设计目标：
/// - 正常路径下凭据只写入系统安全存储；
/// - 安全存储不可用（如无 D-Bus 的 Linux）时，凭据仅保存在内存，
///   `persisted=false` 会通过 DTO 明确告知前端，**绝不写明文文件**；
/// - 内存缓存避免每次操作都访问系统钥匙串。
#[derive(Clone)]
pub struct SecretVault {
    store: std::sync::Arc<dyn SecretStore>,
    campus: std::sync::Arc<parking_lot::RwLock<Option<String>>>,
    ai: std::sync::Arc<parking_lot::RwLock<Option<String>>>,
    campus_persisted: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ai_persisted: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl SecretVault {
    pub fn new(store: std::sync::Arc<dyn SecretStore>) -> Self {
        Self {
            store,
            campus: Default::default(),
            ai: Default::default(),
            campus_persisted: Default::default(),
            ai_persisted: Default::default(),
        }
    }

    pub fn backend_name(&self) -> &'static str {
        self.store.backend_name()
    }

    fn set(&self, slot: &parking_lot::RwLock<Option<String>>, key: &str, value: &str) -> bool {
        let value = value.trim();
        if value.is_empty() {
            return false;
        }
        *slot.write() = Some(value.to_string());
        match self.store.set(key, value) {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!(
                    target: "secrets",
                    "系统安全存储不可用，凭据仅本次运行有效：{}",
                    err.message
                );
                false
            }
        }
    }

    fn get(
        &self,
        slot: &parking_lot::RwLock<Option<String>>,
        key: &str,
        persisted: &std::sync::atomic::AtomicBool,
    ) -> Option<String> {
        if let Some(value) = slot.read().clone() {
            return Some(value);
        }
        match self.store.get(key) {
            Ok(value) => {
                if let Some(ref found) = value {
                    *slot.write() = Some(found.clone());
                    persisted.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                value
            }
            Err(err) => {
                tracing::warn!(target: "secrets", "读取系统安全存储失败：{}", err.message);
                None
            }
        }
    }

    fn clear(&self, slot: &parking_lot::RwLock<Option<String>>, key: &str) -> Result<(), AppError> {
        // 先删安全存储再清内存：删除失败不能留下“内存已清、重启复活”的不一致状态。
        // 安全存储整体不可用（SecretUnavailable）时内存清除即视为成功。
        match self.store.delete(key) {
            Ok(()) => {
                *slot.write() = None;
                Ok(())
            }
            Err(err) if err.code == crate::error::ErrorCode::SecretUnavailable => {
                *slot.write() = None;
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    /// 写入校园 session，返回是否持久化到系统安全存储。
    pub fn set_campus_session(&self, value: &str) -> bool {
        let persisted = self.set(&self.campus, KEY_CAMPUS_SESSION, value);
        self.campus_persisted
            .store(persisted, std::sync::atomic::Ordering::Relaxed);
        persisted
    }

    pub fn campus_session(&self) -> Option<String> {
        self.get(&self.campus, KEY_CAMPUS_SESSION, &self.campus_persisted)
    }

    pub fn clear_campus_session(&self) -> Result<(), AppError> {
        self.campus_persisted
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.clear(&self.campus, KEY_CAMPUS_SESSION)
    }

    pub fn campus_session_persisted(&self) -> bool {
        self.campus_persisted
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_ai_key(&self, value: &str) -> bool {
        let persisted = self.set(&self.ai, KEY_AI_KEY, value);
        self.ai_persisted
            .store(persisted, std::sync::atomic::Ordering::Relaxed);
        persisted
    }

    /// 仅保存在内存：先删除可能存在的持久化 Key，避免旧值残留。
    pub fn set_ai_key_memory_only(&self, value: &str) {
        if let Err(err) = self.store.delete(KEY_AI_KEY) {
            tracing::warn!(
                target: "secrets",
                "删除旧 AI Key 持久化副本失败，下次启动可能仍可见：{}",
                err.message
            );
        }
        *self.ai.write() = Some(value.trim().to_string());
        self.ai_persisted
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn ai_key(&self) -> Option<String> {
        self.get(&self.ai, KEY_AI_KEY, &self.ai_persisted)
    }

    pub fn clear_ai_key(&self) -> Result<(), AppError> {
        self.ai_persisted
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.clear(&self.ai, KEY_AI_KEY)
    }

    pub fn ai_key_persisted(&self) -> bool {
        self.ai_persisted.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// 内存中是否已有值（不需要访问系统存储）。
    pub fn campus_session_in_memory(&self) -> bool {
        self.campus.read().is_some()
    }

    pub fn ai_key_in_memory(&self) -> bool {
        self.ai.read().is_some()
    }
}

// ──────────────────────── 通用辅助 ────────────────────────

/// 脱敏摘要：长度 > 12 显示前 4 后 4；否则只显示长度。绝不返回完整凭据。
pub fn mask_secret(secret: &str) -> String {
    let trimmed = secret.trim();
    let len = trimmed.chars().count();
    if len == 0 {
        return String::new();
    }
    if len > 12 {
        let prefix: String = trimmed.chars().take(4).collect();
        let suffix: String = trimmed.chars().skip(len - 4).collect();
        format!("{}…{}（{} 字符）", prefix, suffix, len)
    } else {
        format!("已存储（{} 字符）", len)
    }
}

/// 从用户粘贴内容中提取 JSESSIONID 值。
/// 兼容：纯值、`JSESSIONID=xxx`、`JSESSIONID=xxx; HHMM=18`、整段 Cookie 头。
/// 行为对齐旧 mac 版 `normalize_session`。
pub fn normalize_session_input(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(caps) = regex::Regex::new(r"(?i)JSESSIONID=([^;\s]+)")
        .ok()
        .and_then(|re| re.captures(trimmed))
    {
        return caps
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    struct FailingStore;

    impl SecretStore for FailingStore {
        fn set(&self, _key: &str, _value: &str) -> Result<(), AppError> {
            Err(AppError::secret("no secret service"))
        }
        fn get(&self, _key: &str) -> Result<Option<String>, AppError> {
            Err(AppError::secret("no secret service"))
        }
        fn delete(&self, _key: &str) -> Result<(), AppError> {
            Err(AppError::secret("no secret service"))
        }
        fn backend_name(&self) -> &'static str {
            "failing"
        }
    }

    #[test]
    fn vault_falls_back_to_memory_when_store_unavailable() {
        let vault = SecretVault::new(Arc::new(FailingStore));
        assert!(!vault.set_campus_session("ABCDEF0123456789.tomcat1"));
        assert_eq!(
            vault.campus_session().as_deref(),
            Some("ABCDEF0123456789.tomcat1")
        );
        assert!(!vault.campus_session_persisted());
    }

    #[test]
    fn memory_only_ai_key_clears_persisted_copy() {
        let vault = SecretVault::new(Arc::new(MemorySecretStore::new()));
        assert!(vault.set_ai_key("sk-persisted-key"));
        assert!(vault.ai_key_persisted());
        vault.set_ai_key_memory_only("sk-memory-key");
        assert!(!vault.ai_key_persisted());
        assert_eq!(vault.ai_key().as_deref(), Some("sk-memory-key"));
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemorySecretStore::new();
        assert!(store.get("k").unwrap().is_none());
        store.set("k", "v").unwrap();
        assert_eq!(store.get("k").unwrap().as_deref(), Some("v"));
        store.set("k", "v2").unwrap();
        assert_eq!(store.get("k").unwrap().as_deref(), Some("v2"));
        store.delete("k").unwrap();
        assert!(store.get("k").unwrap().is_none());
        // 删除幂等
        store.delete("k").unwrap();
    }

    #[test]
    fn memory_store_rejects_empty_secret() {
        let store = MemorySecretStore::new();
        assert!(store.set("k", "").is_err());
        assert!(store.get("k").unwrap().is_none());
    }

    #[test]
    fn mask_never_returns_full_secret() {
        let secret = "ABCDEF0123456789.tomlcat1node";
        let masked = mask_secret(secret);
        assert!(masked.starts_with("ABCD"));
        assert!(!masked.contains("0123456789"));
        assert!(masked.contains('…'));

        let short = "abc123";
        assert_eq!(mask_secret(short), "已存储（6 字符）");
    }

    #[test]
    fn normalize_extracts_jsessionid() {
        assert_eq!(
            normalize_session_input("  abc123.tomcat1  "),
            "abc123.tomcat1"
        );
        assert_eq!(normalize_session_input("JSESSIONID=abc123"), "abc123");
        assert_eq!(
            normalize_session_input("JSESSIONID=abc123; HHMM=18"),
            "abc123"
        );
        assert_eq!(
            normalize_session_input("cookie: JSESSIONID=xyz.tomcat9; other=1"),
            "xyz.tomcat9"
        );
        assert_eq!(normalize_session_input(""), "");
        assert_eq!(normalize_session_input("   "), "");
    }
}
