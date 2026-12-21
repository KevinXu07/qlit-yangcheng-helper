//! 登录凭据获取与生命周期。
//!
//! 两种方式：
//! - 自动抓取（Windows/macOS/Linux）：本地 MITM 代理仅解密 `pass.qlit.edu.cn` 流量，
//!   捕获本人登录后的 JSESSIONID 后立即恢复系统设置并移除证书。见 `capture`。
//! - 手动导入：用户粘贴本人 JSESSIONID。见 `AuthService`。

pub mod capture;
pub mod linux_capture;
pub mod platform_capture;
pub mod proxy;
pub mod service;

use std::path::Path;

use crate::dto::BlockedFeatureStatus;

/// 自动抓取能力状态（供前端展示）。
pub fn capture_status(data_dir: &Path) -> BlockedFeatureStatus {
    let supported = platform_capture::supported();
    BlockedFeatureStatus {
        feature: "自动抓取登录凭据".into(),
        blocked: !supported,
        reason: if supported {
            "通过本机临时代理获取本人登录后对 pass.qlit.edu.cn 的 JSESSIONID；\
             仅解密该域名，其他流量直通，完成后恢复代理并移除证书。\
             Linux 需要 GNOME 或 KDE Plasma 的系统代理，以及 certutil（libnss3-tools）。"
                .into()
        } else {
            "当前平台暂不支持自动抓取，请使用手动导入。".into()
        },
        alternatives: vec![
            "手动导入：在你自己的浏览器中完成学校登录后，复制本人 JSESSIONID 并粘贴到“账号”页"
                .into(),
        ],
        ca_installed: capture::ca_files_present(data_dir),
    }
}
