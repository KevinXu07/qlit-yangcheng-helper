//! Windows 平台差异：凭据存储为当前用户 Credential Manager。

pub fn secure_store() -> &'static str {
    "Windows Credential Manager"
}

/// Credential Manager 在所有受支持的 Windows 版本均可用。
pub fn secure_store_available() -> bool {
    true
}

pub fn notes() -> Vec<String> {
    vec!["凭据保存在当前 Windows 用户的 Credential Manager 中".to_string()]
}
