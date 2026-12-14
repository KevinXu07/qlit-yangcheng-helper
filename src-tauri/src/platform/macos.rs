//! macOS 平台差异：凭据存储为登录钥匙串。

pub fn secure_store() -> &'static str {
    "macOS Keychain"
}

/// Keychain 始终存在；首次写入时系统可能弹出授权对话框。
pub fn secure_store_available() -> bool {
    true
}

pub fn notes() -> Vec<String> {
    vec!["凭据保存在登录钥匙串中；首次访问可能需要在系统弹窗中允许".to_string()]
}
