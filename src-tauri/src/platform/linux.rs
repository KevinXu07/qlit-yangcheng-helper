//! Linux 平台差异：凭据存储为 Secret Service（gnome-keyring / KWallet 等）。
//!
//! Secret Service 通过 D-Bus 提供；没有用户会话总线时不可用。
//! 此情况下应用**不会**回退到明文文件，而是明确提示凭据仅本次运行有效。

pub fn secure_store() -> &'static str {
    "Secret Service"
}

pub fn secure_store_available() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS")
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

pub fn notes() -> Vec<String> {
    if secure_store_available() {
        vec!["凭据保存在 Secret Service 中".to_string()]
    } else {
        vec![
            "未检测到 D-Bus 会话总线，系统安全存储不可用".to_string(),
            "凭据不会写入明文文件，仅在本次运行的内存中有效".to_string(),
        ]
    }
}
