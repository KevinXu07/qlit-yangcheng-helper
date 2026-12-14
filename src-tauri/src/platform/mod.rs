//! 平台差异隔离层。
//!
//! 只做能力探测与常量，不含业务逻辑；所有路径由 Tauri PathResolver 提供。

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

#[derive(Debug, Clone, serde::Serialize)]
pub struct PlatformInfo {
    pub os: &'static str,
    pub arch: &'static str,
    pub secure_store: String,
    pub secure_store_available: bool,
    pub notes: Vec<String>,
}

pub fn info() -> PlatformInfo {
    #[cfg(target_os = "windows")]
    let (store, available, notes) = (
        windows::secure_store().to_string(),
        windows::secure_store_available(),
        windows::notes(),
    );
    #[cfg(target_os = "macos")]
    let (store, available, notes) = (
        macos::secure_store().to_string(),
        macos::secure_store_available(),
        macos::notes(),
    );
    #[cfg(target_os = "linux")]
    let (store, available, notes) = (
        linux::secure_store().to_string(),
        linux::secure_store_available(),
        linux::notes(),
    );
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    let (store, available, notes) = (
        "unsupported".to_string(),
        false,
        vec!["当前平台未经验证，凭据只能保存在内存中".to_string()],
    );

    PlatformInfo {
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        secure_store: store,
        secure_store_available: available,
        notes,
    }
}
