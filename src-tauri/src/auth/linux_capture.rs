//! Linux 自动抓取：GNOME/KDE 系统代理快照与恢复，以及 NSS / 系统 CA 信任。
//!
//! 解析函数在所有平台编译，便于单测；真正改系统设置的路径仅 Linux 启用。

use crate::auth::platform_capture::{KdeProxySnapshot, LinuxSnapshot};
use crate::error::AppError;

pub const NSS_NICKNAME: &str = crate::auth::platform_capture::CA_CN;
pub const SYSTEM_CA_FILENAME: &str = "qlit-capture-ca.crt";
pub const GNOME_PROXY_SCHEMA: &str = "org.gnome.system.proxy";

/// 去掉 `gsettings get` 输出两端的引号与空白。
pub fn parse_gsettings_string(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        let quote = bytes[0];
        if (quote == b'\'' || quote == b'"') && bytes[trimmed.len() - 1] == quote {
            return trimmed[1..trimmed.len() - 1].to_string();
        }
    }
    trimmed.to_string()
}

pub fn parse_gsettings_bool(text: &str) -> Option<bool> {
    match parse_gsettings_string(text)
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

pub fn parse_gsettings_u16(text: &str) -> Option<u16> {
    parse_gsettings_string(text).parse().ok()
}

/// 解析 KDE / 通用代理地址：`http://host:port`、`http://host port`、`host:port`。
pub fn parse_linux_proxy_url(value: &str) -> Option<String> {
    let raw = value.trim();
    if raw.is_empty() {
        return None;
    }
    let without_scheme = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("https://"))
        .unwrap_or(raw)
        .trim();
    let (host, port) = if let Some((host, port)) = without_scheme.rsplit_once(':') {
        if port.chars().all(|c| c.is_ascii_digit()) && !host.is_empty() && !host.contains(' ') {
            (host.trim(), port.trim())
        } else {
            split_host_space_port(without_scheme)?
        }
    } else {
        split_host_space_port(without_scheme)?
    };
    let port: u16 = port.parse().ok()?;
    if host.is_empty() {
        return None;
    }
    Some(format!("http://{host}:{port}"))
}

fn split_host_space_port(value: &str) -> Option<(&str, &str)> {
    let (host, port) = value.rsplit_once(char::is_whitespace)?;
    let host = host.trim();
    let port = port.trim();
    if host.is_empty() || port.is_empty() {
        None
    } else {
        Some((host, port))
    }
}

pub fn gnome_manual_proxy_url(
    snapshot: &crate::auth::platform_capture::GnomeProxySnapshot,
) -> Option<String> {
    if parse_gsettings_string(&snapshot.mode) != "manual" {
        return None;
    }
    let https_host = parse_gsettings_string(&snapshot.https_host);
    let https_port = parse_gsettings_u16(&snapshot.https_port);
    if !https_host.is_empty() {
        if let Some(port) = https_port.filter(|p| *p > 0) {
            return Some(format!("http://{https_host}:{port}"));
        }
    }
    let http_host = parse_gsettings_string(&snapshot.http_host);
    let http_port = parse_gsettings_u16(&snapshot.http_port)?;
    if http_host.is_empty() || http_port == 0 {
        None
    } else {
        Some(format!("http://{http_host}:{http_port}"))
    }
}

pub fn kde_manual_proxy_url(snapshot: &KdeProxySnapshot) -> Option<String> {
    if snapshot.proxy_type.trim() != "1" {
        return None;
    }
    parse_linux_proxy_url(&snapshot.https_proxy)
        .or_else(|| parse_linux_proxy_url(&snapshot.http_proxy))
}

pub fn original_proxy_url(snapshot: &LinuxSnapshot) -> Option<String> {
    snapshot
        .gnome
        .as_ref()
        .and_then(gnome_manual_proxy_url)
        .or_else(|| snapshot.kde.as_ref().and_then(kde_manual_proxy_url))
}

pub fn missing_proxy_backend_error() -> AppError {
    AppError::blocked(
        "自动抓取",
        "当前 Linux 环境未检测到可用的系统代理管理方式。\
         需要 GNOME 的 gsettings（schema org.gnome.system.proxy）或 \
         KDE Plasma 的 kwriteconfig6/kreadconfig6（或 kwriteconfig5/kreadconfig5）。\
         请改用手动导入；若必须抓取，请先在系统设置中手动配置代理，并自行导入抓取证书。",
    )
}

pub fn missing_ca_backend_error(detail: &str) -> AppError {
    AppError::new(
        crate::error::ErrorCode::Internal,
        format!(
            "无法安装抓取证书：{detail}。\
             Chromium / 微信 Linux 需要 certutil（软件包 libnss3-tools）写入用户 NSS 库 ~/.pki/nssdb；\
             系统证书库则需要 root 或带图形授权的 pkexec。请安装依赖后重试，或改用手动导入。"
        ),
    )
}

/// NSS / 系统库安装结果：至少一处成功即可继续，但要把未更新的库说清楚。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaInstallOutcome {
    pub nss: bool,
    pub system: bool,
    pub warnings: Vec<String>,
}

impl CaInstallOutcome {
    pub fn succeeded(&self) -> bool {
        self.nss || self.system
    }

    pub fn partial(&self) -> bool {
        self.succeeded() && !(self.nss && self.system)
    }
}

pub fn summarize_ca_install(outcome: &CaInstallOutcome) -> String {
    format!(
        "NSS={}；系统证书库={}{}",
        if outcome.nss {
            "已安装"
        } else {
            "未安装"
        },
        if outcome.system {
            "已安装"
        } else {
            "未安装"
        },
        if outcome.warnings.is_empty() {
            String::new()
        } else {
            format!("；{}", outcome.warnings.join("；"))
        }
    )
}

pub fn nss_db_dir(home: &std::path::Path) -> std::path::PathBuf {
    home.join(".pki").join("nssdb")
}

pub fn nss_init_args(db_dir: &std::path::Path) -> Vec<String> {
    vec![
        "-N".into(),
        "-d".into(),
        format!("sql:{}", db_dir.display()),
        "--empty-password".into(),
    ]
}

pub fn nss_add_args(db_dir: &std::path::Path, pem_path: &std::path::Path) -> Vec<String> {
    vec![
        "-A".into(),
        "-d".into(),
        format!("sql:{}", db_dir.display()),
        "-n".into(),
        NSS_NICKNAME.into(),
        "-t".into(),
        "C,,".into(),
        "-i".into(),
        pem_path.display().to_string(),
    ]
}

pub fn nss_delete_args(db_dir: &std::path::Path) -> Vec<String> {
    vec![
        "-D".into(),
        "-d".into(),
        format!("sql:{}", db_dir.display()),
        "-n".into(),
        NSS_NICKNAME.into(),
    ]
}

pub fn nss_list_args(db_dir: &std::path::Path) -> Vec<String> {
    vec![
        "-L".into(),
        "-d".into(),
        format!("sql:{}", db_dir.display()),
        "-n".into(),
        NSS_NICKNAME.into(),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemCaLayout {
    Debian,
    Fedora,
    Arch,
}

pub fn detect_system_ca_layout(
    debian_dir: bool,
    fedora_dir: bool,
    arch_dir: bool,
    has_update_ca_certificates: bool,
    has_update_ca_trust: bool,
) -> Option<SystemCaLayout> {
    if debian_dir && has_update_ca_certificates {
        Some(SystemCaLayout::Debian)
    } else if fedora_dir && has_update_ca_trust {
        Some(SystemCaLayout::Fedora)
    } else if arch_dir && (has_update_ca_trust || has_update_ca_certificates) {
        Some(SystemCaLayout::Arch)
    } else if has_update_ca_certificates {
        Some(SystemCaLayout::Debian)
    } else if has_update_ca_trust {
        Some(SystemCaLayout::Fedora)
    } else {
        None
    }
}

pub fn system_ca_dest(layout: SystemCaLayout) -> &'static str {
    match layout {
        SystemCaLayout::Debian => "/usr/local/share/ca-certificates/qlit-capture-ca.crt",
        SystemCaLayout::Fedora => "/etc/pki/ca-trust/source/anchors/qlit-capture-ca.crt",
        SystemCaLayout::Arch => "/etc/ca-certificates/trust-source/anchors/qlit-capture-ca.crt",
    }
}

pub fn system_ca_refresh_command(
    layout: SystemCaLayout,
) -> (&'static str, &'static [&'static str]) {
    match layout {
        SystemCaLayout::Debian => ("update-ca-certificates", &[]),
        SystemCaLayout::Fedora | SystemCaLayout::Arch => ("update-ca-trust", &["extract"]),
    }
}

pub fn gnome_apply_pairs(port: u16) -> Vec<(&'static str, &'static str, String)> {
    vec![
        (GNOME_PROXY_SCHEMA, "mode", "manual".into()),
        ("org.gnome.system.proxy.http", "host", "127.0.0.1".into()),
        ("org.gnome.system.proxy.http", "port", port.to_string()),
        ("org.gnome.system.proxy.https", "host", "127.0.0.1".into()),
        ("org.gnome.system.proxy.https", "port", port.to_string()),
    ]
}

pub fn kde_apply_pairs(port: u16) -> Vec<(&'static str, String)> {
    let proxy = format!("http://127.0.0.1:{port}");
    vec![
        ("ProxyType", "1".into()),
        ("httpProxy", proxy.clone()),
        ("httpsProxy", proxy),
    ]
}

pub fn kde_write_args(key: &str, value: &str) -> Vec<String> {
    vec![
        "--file".into(),
        "kioslaverc".into(),
        "--group".into(),
        "Proxy Settings".into(),
        "--key".into(),
        key.into(),
        value.into(),
    ]
}

pub fn kde_read_args(key: &str) -> Vec<String> {
    vec![
        "--file".into(),
        "kioslaverc".into(),
        "--group".into(),
        "Proxy Settings".into(),
        "--key".into(),
        key.into(),
    ]
}

/// 证书删除：不存在视为已清理。
pub fn cert_absent_message(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("could not find")
        || lower.contains("not found")
        || lower.contains("no certificate")
        || text.contains("不存在")
}

#[cfg(target_os = "linux")]
mod runtime {
    use std::path::{Path, PathBuf};
    use std::process::Output;

    use super::*;
    use crate::auth::platform_capture::{
        check_status, command, GnomeProxySnapshot, PlatformSnapshot,
    };
    use crate::error::{AppResult, ErrorCode};

    pub fn snapshot() -> AppResult<PlatformSnapshot> {
        let gnome = if gnome_available() {
            Some(read_gnome_snapshot()?)
        } else {
            None
        };
        let kde = if let Some(tools) = kde_tools() {
            Some(read_kde_snapshot(&tools)?)
        } else {
            None
        };
        if gnome.is_none() && kde.is_none() {
            return Err(missing_proxy_backend_error());
        }
        Ok(PlatformSnapshot {
            windows_internet: None,
            webview2_env: None,
            macos: None,
            linux: Some(LinuxSnapshot { gnome, kde }),
        })
    }

    pub fn apply_proxy(snapshot: &PlatformSnapshot, port: u16) -> AppResult<()> {
        let Some(linux) = snapshot.linux.as_ref() else {
            return Err(missing_proxy_backend_error());
        };
        if linux.gnome.is_none() && linux.kde.is_none() {
            return Err(missing_proxy_backend_error());
        }
        if linux.gnome.is_some() {
            apply_gnome(port)?;
        }
        if let Some(kde) = linux.kde.as_ref() {
            apply_kde(kde, port)?;
        }
        Ok(())
    }

    pub fn restore(snapshot: &PlatformSnapshot) -> AppResult<()> {
        let Some(linux) = snapshot.linux.as_ref() else {
            return Ok(());
        };
        let mut first_err: Option<AppError> = None;
        if let Some(gnome) = linux.gnome.as_ref() {
            if let Err(err) = restore_gnome(gnome) {
                first_err = Some(err);
            }
        }
        if let Some(kde) = linux.kde.as_ref() {
            if let Err(err) = restore_kde(kde) {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    pub fn readback_summary() -> String {
        let mut parts = Vec::new();
        if gnome_available() {
            let mode = gsettings_get(GNOME_PROXY_SCHEMA, "mode").unwrap_or_default();
            let host = gsettings_get("org.gnome.system.proxy.http", "host").unwrap_or_default();
            let port = gsettings_get("org.gnome.system.proxy.http", "port").unwrap_or_default();
            parts.push(format!(
                "GNOME代理 mode={} http={}:{}",
                parse_gsettings_string(&mode),
                parse_gsettings_string(&host),
                parse_gsettings_string(&port)
            ));
        }
        if let Some(tools) = kde_tools() {
            let ty = kde_read(&tools, "ProxyType").unwrap_or_default();
            let http = kde_read(&tools, "httpProxy").unwrap_or_default();
            parts.push(format!("KDE代理 ProxyType={ty} httpProxy={http}"));
        }
        parts.join("；")
    }

    pub fn install_ca(pem_path: &Path) -> AppResult<()> {
        let mut outcome = CaInstallOutcome {
            nss: false,
            system: false,
            warnings: Vec::new(),
        };
        match install_nss(pem_path) {
            Ok(()) => outcome.nss = true,
            Err(err) => outcome.warnings.push(format!("NSS：{}", err.message)),
        }
        match install_system(pem_path) {
            Ok(()) => outcome.system = true,
            Err(err) => outcome
                .warnings
                .push(format!("系统证书库：{}", err.message)),
        }
        if !outcome.succeeded() {
            return Err(missing_ca_backend_error(&outcome.warnings.join("；")));
        }
        if outcome.partial() {
            tracing::warn!(
                target: "capture",
                "抓取 CA 仅部分安装：{}",
                summarize_ca_install(&outcome)
            );
        } else {
            tracing::info!(
                target: "capture",
                "抓取 CA 已安装：{}",
                summarize_ca_install(&outcome)
            );
        }
        Ok(())
    }

    pub fn remove_ca() -> AppResult<()> {
        let mut first_err: Option<AppError> = None;
        if let Err(err) = remove_nss() {
            first_err = Some(err);
        }
        if let Err(err) = remove_system() {
            if first_err.is_none() {
                first_err = Some(err);
            } else {
                tracing::warn!(target: "capture", "移除系统抓取证书失败：{}", err.message);
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn gnome_available() -> bool {
        which("gsettings") && gsettings_get(GNOME_PROXY_SCHEMA, "mode").is_ok()
    }

    fn read_gnome_snapshot() -> AppResult<GnomeProxySnapshot> {
        Ok(GnomeProxySnapshot {
            mode: gsettings_get(GNOME_PROXY_SCHEMA, "mode")?,
            use_same_proxy: gsettings_get(GNOME_PROXY_SCHEMA, "use-same-proxy").unwrap_or_default(),
            http_host: gsettings_get("org.gnome.system.proxy.http", "host")?,
            http_port: gsettings_get("org.gnome.system.proxy.http", "port")?,
            https_host: gsettings_get("org.gnome.system.proxy.https", "host")?,
            https_port: gsettings_get("org.gnome.system.proxy.https", "port")?,
            ignore_hosts: gsettings_get(GNOME_PROXY_SCHEMA, "ignore-hosts").unwrap_or_default(),
            socks_host: gsettings_get("org.gnome.system.proxy.socks", "host").unwrap_or_default(),
            socks_port: gsettings_get("org.gnome.system.proxy.socks", "port").unwrap_or_default(),
        })
    }

    fn apply_gnome(port: u16) -> AppResult<()> {
        for (schema, key, value) in gnome_apply_pairs(port) {
            gsettings_set(schema, key, &value)?;
        }
        Ok(())
    }

    fn restore_gnome(snapshot: &GnomeProxySnapshot) -> AppResult<()> {
        gsettings_set_raw(GNOME_PROXY_SCHEMA, "mode", &snapshot.mode)?;
        if !snapshot.use_same_proxy.trim().is_empty() {
            let _ = gsettings_set_raw(
                GNOME_PROXY_SCHEMA,
                "use-same-proxy",
                &snapshot.use_same_proxy,
            );
        }
        gsettings_set_raw("org.gnome.system.proxy.http", "host", &snapshot.http_host)?;
        gsettings_set_raw("org.gnome.system.proxy.http", "port", &snapshot.http_port)?;
        gsettings_set_raw("org.gnome.system.proxy.https", "host", &snapshot.https_host)?;
        gsettings_set_raw("org.gnome.system.proxy.https", "port", &snapshot.https_port)?;
        if !snapshot.ignore_hosts.trim().is_empty() {
            let _ = gsettings_set_raw(GNOME_PROXY_SCHEMA, "ignore-hosts", &snapshot.ignore_hosts);
        }
        if !snapshot.socks_host.trim().is_empty() {
            let _ = gsettings_set_raw("org.gnome.system.proxy.socks", "host", &snapshot.socks_host);
        }
        if !snapshot.socks_port.trim().is_empty() {
            let _ = gsettings_set_raw("org.gnome.system.proxy.socks", "port", &snapshot.socks_port);
        }
        Ok(())
    }

    fn gsettings_get(schema: &str, key: &str) -> AppResult<String> {
        let output = command("gsettings")
            .args(["get", schema, key])
            .output()
            .map_err(AppError::from)?;
        check_status(&output, &format!("读取 GNOME 代理 {schema} {key}"))?;
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn gsettings_set(schema: &str, key: &str, value: &str) -> AppResult<()> {
        gsettings_set_raw(schema, key, value)
    }

    fn gsettings_set_raw(schema: &str, key: &str, value: &str) -> AppResult<()> {
        let output = command("gsettings")
            .args(["set", schema, key, value])
            .output()
            .map_err(AppError::from)?;
        check_status(&output, &format!("写入 GNOME 代理 {schema} {key}"))
    }

    #[derive(Clone)]
    struct KdeTools {
        write: &'static str,
        read: &'static str,
    }

    fn kde_tools() -> Option<KdeTools> {
        if which("kwriteconfig6") && which("kreadconfig6") {
            Some(KdeTools {
                write: "kwriteconfig6",
                read: "kreadconfig6",
            })
        } else if which("kwriteconfig5") && which("kreadconfig5") {
            Some(KdeTools {
                write: "kwriteconfig5",
                read: "kreadconfig5",
            })
        } else {
            None
        }
    }

    fn read_kde_snapshot(tools: &KdeTools) -> AppResult<KdeProxySnapshot> {
        Ok(KdeProxySnapshot {
            config_tool: tools.write.to_string(),
            proxy_type: kde_read(tools, "ProxyType")?,
            http_proxy: kde_read(tools, "httpProxy")?,
            https_proxy: kde_read(tools, "httpsProxy")?,
            ftp_proxy: kde_read(tools, "ftpProxy")?,
            socks_proxy: kde_read(tools, "socksProxy")?,
            no_proxy_for: kde_read(tools, "NoProxyFor")?,
            proxy_config_script: kde_read(tools, "Proxy Config Script")?,
        })
    }

    fn apply_kde(snapshot: &KdeProxySnapshot, port: u16) -> AppResult<()> {
        let tools = kde_tools_from_snapshot(snapshot)?;
        for (key, value) in kde_apply_pairs(port) {
            kde_write(&tools, key, &value)?;
        }
        kde_notify();
        Ok(())
    }

    fn restore_kde(snapshot: &KdeProxySnapshot) -> AppResult<()> {
        let tools = kde_tools_from_snapshot(snapshot)?;
        kde_write(&tools, "ProxyType", empty_as_zero(&snapshot.proxy_type))?;
        kde_write(&tools, "httpProxy", &snapshot.http_proxy)?;
        kde_write(&tools, "httpsProxy", &snapshot.https_proxy)?;
        kde_write(&tools, "ftpProxy", &snapshot.ftp_proxy)?;
        kde_write(&tools, "socksProxy", &snapshot.socks_proxy)?;
        kde_write(&tools, "NoProxyFor", &snapshot.no_proxy_for)?;
        kde_write(&tools, "Proxy Config Script", &snapshot.proxy_config_script)?;
        kde_notify();
        Ok(())
    }

    fn empty_as_zero(value: &str) -> &str {
        if value.trim().is_empty() {
            "0"
        } else {
            value
        }
    }

    fn kde_tools_from_snapshot(snapshot: &KdeProxySnapshot) -> AppResult<KdeTools> {
        if snapshot.config_tool.contains('6') && which("kwriteconfig6") && which("kreadconfig6") {
            return Ok(KdeTools {
                write: "kwriteconfig6",
                read: "kreadconfig6",
            });
        }
        kde_tools().ok_or_else(missing_proxy_backend_error)
    }

    fn kde_read(tools: &KdeTools, key: &str) -> AppResult<String> {
        let output = command(tools.read)
            .args(kde_read_args(key))
            .output()
            .map_err(AppError::from)?;
        check_status(&output, &format!("读取 KDE 代理 {key}"))?;
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn kde_write(tools: &KdeTools, key: &str, value: &str) -> AppResult<()> {
        let output = command(tools.write)
            .args(kde_write_args(key, value))
            .output()
            .map_err(AppError::from)?;
        check_status(&output, &format!("写入 KDE 代理 {key}"))
    }

    fn kde_notify() {
        let _ = command("dbus-send")
            .args([
                "--session",
                "--type=signal",
                "/KIO/Scheduler",
                "org.kde.KIO.Scheduler.reparseSlaveConfiguration",
                "string:",
            ])
            .output();
        for qdbus in ["qdbus6", "qdbus"] {
            if which(qdbus) {
                let _ = command(qdbus)
                    .args(["org.kde.kded6", "/kded", "org.kde.kded6.reconfigure"])
                    .output();
                let _ = command(qdbus)
                    .args(["org.kde.kded5", "/kded", "org.kde.kded5.reconfigure"])
                    .output();
            }
        }
    }

    fn install_nss(pem_path: &Path) -> AppResult<()> {
        if !which("certutil") {
            return Err(AppError::new(
                ErrorCode::Internal,
                "未找到 certutil，请安装 libnss3-tools",
            ));
        }
        let db = nss_db_path()?;
        ensure_nss_db(&db)?;
        if nss_cert_present(&db) {
            let _ = run_certutil(&nss_delete_args(&db), "移除旧的 NSS 抓取证书");
        }
        run_certutil(&nss_add_args(&db, pem_path), "安装抓取证书到用户 NSS 库")?;
        if !nss_cert_present(&db) {
            return Err(AppError::new(ErrorCode::Internal, "NSS 证书写入后复查失败"));
        }
        Ok(())
    }

    fn remove_nss() -> AppResult<()> {
        let Some(home) = home_dir() else {
            return Ok(());
        };
        let db = nss_db_dir(&home);
        if !db.exists() {
            return Ok(());
        }
        if !which("certutil") {
            if nss_cert_present_best_effort(&db) {
                return Err(AppError::new(
                    ErrorCode::Internal,
                    "抓取证书仍在 NSS 库中，但当前环境没有 certutil，无法删除。请安装 libnss3-tools 后重试。",
                ));
            }
            return Ok(());
        }
        if !nss_cert_present(&db) {
            return Ok(());
        }
        let output = certutil_output(&nss_delete_args(&db))?;
        if output.status.success() || cert_absent_message(&combined_output(&output)) {
            if nss_cert_present(&db) {
                return Err(AppError::new(
                    ErrorCode::Storage,
                    "抓取证书删除后仍存在于用户 NSS 库",
                ));
            }
            return Ok(());
        }
        check_status(&output, "从用户 NSS 库移除抓取证书")
    }

    fn nss_cert_present_best_effort(db: &Path) -> bool {
        db.join("cert9.db").exists() || db.join("cert8.db").exists()
    }

    fn ensure_nss_db(db: &Path) -> AppResult<()> {
        std::fs::create_dir_all(db)?;
        if db.join("cert9.db").exists() || db.join("cert8.db").exists() {
            return Ok(());
        }
        run_certutil(&nss_init_args(db), "初始化用户 NSS 证书库")
    }

    fn nss_cert_present(db: &Path) -> bool {
        certutil_output(&nss_list_args(db))
            .map(|out| out.status.success())
            .unwrap_or(false)
    }

    fn run_certutil(args: &[String], what: &str) -> AppResult<()> {
        let output = certutil_output(args)?;
        check_status(&output, what)
    }

    fn certutil_output(args: &[String]) -> AppResult<Output> {
        command("certutil")
            .args(args)
            .output()
            .map_err(AppError::from)
    }

    fn install_system(pem_path: &Path) -> AppResult<()> {
        let layout = current_system_ca_layout().ok_or_else(|| {
            AppError::new(
                ErrorCode::Internal,
                "未找到 update-ca-certificates 或 update-ca-trust，跳过系统证书库",
            )
        })?;
        if !can_modify_system_ca() {
            return Err(AppError::new(
                ErrorCode::Internal,
                "当前不是 root，且没有可用的图形 pkexec 授权，跳过系统证书库",
            ));
        }
        let dest = PathBuf::from(system_ca_dest(layout));
        if let Some(parent) = dest.parent() {
            run_privileged("mkdir", &["-p".into(), parent.display().to_string()])?;
        }
        run_privileged(
            "cp",
            &[pem_path.display().to_string(), dest.display().to_string()],
        )?;
        let (program, args) = system_ca_refresh_command(layout);
        let arg_strings: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        run_privileged(program, &arg_strings)?;
        if !dest.exists() {
            return Err(AppError::new(
                ErrorCode::Internal,
                "系统证书文件写入后不存在",
            ));
        }
        Ok(())
    }

    fn remove_system() -> AppResult<()> {
        let Some(layout) = current_system_ca_layout() else {
            return Ok(());
        };
        let dest = PathBuf::from(system_ca_dest(layout));
        if !dest.exists() {
            return Ok(());
        }
        if !can_modify_system_ca() {
            return Err(AppError::new(
                ErrorCode::Storage,
                format!(
                    "系统证书库中仍有抓取证书 {}，但当前无法提权删除。请用 root 或 pkexec 删除后重试。",
                    dest.display()
                ),
            ));
        }
        run_privileged("rm", &["-f".into(), dest.display().to_string()])?;
        let (program, args) = system_ca_refresh_command(layout);
        let arg_strings: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        run_privileged(program, &arg_strings)?;
        if dest.exists() {
            return Err(AppError::new(
                ErrorCode::Storage,
                "系统证书库中的抓取证书删除后仍存在",
            ));
        }
        Ok(())
    }

    fn current_system_ca_layout() -> Option<SystemCaLayout> {
        detect_system_ca_layout(
            Path::new("/usr/local/share/ca-certificates").is_dir()
                || Path::new("/usr/share/ca-certificates").is_dir(),
            Path::new("/etc/pki/ca-trust/source/anchors").is_dir(),
            Path::new("/etc/ca-certificates/trust-source/anchors").is_dir(),
            which("update-ca-certificates"),
            which("update-ca-trust"),
        )
    }

    fn can_modify_system_ca() -> bool {
        if is_root() {
            return true;
        }
        which("pkexec") && graphical_session() && polkit_agent_running()
    }

    fn is_root() -> bool {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self")
            .map(|meta| meta.uid() == 0)
            .unwrap_or(false)
    }

    fn graphical_session() -> bool {
        std::env::var_os("DISPLAY")
            .filter(|v| !v.is_empty())
            .is_some()
            || std::env::var_os("WAYLAND_DISPLAY")
                .filter(|v| !v.is_empty())
                .is_some()
    }

    fn polkit_agent_running() -> bool {
        const AGENTS: &[&str] = &[
            "polkit-gnome-authentication-agent-1",
            "polkit-kde-authentication-agent-1",
            "polkit-mate-authentication-agent-1",
            "lxpolkit",
            "xfce-polkit",
            "ukui-polkit",
            "gnome-shell",
            "Hyprland",
        ];
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return false;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(pid) = name.to_str() else {
                continue;
            };
            if !pid.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let comm = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
            let comm = comm.trim();
            if AGENTS.contains(&comm) {
                return true;
            }
        }
        false
    }

    fn run_privileged(program: &str, args: &[String]) -> AppResult<()> {
        let output = if is_root() {
            command(program)
                .args(args)
                .output()
                .map_err(AppError::from)?
        } else {
            let mut cmd = command("pkexec");
            cmd.arg(program);
            cmd.args(args);
            cmd.output().map_err(AppError::from)?
        };
        check_status(&output, &format!("提权执行 {program}"))
    }

    fn nss_db_path() -> AppResult<PathBuf> {
        home_dir().map(|home| nss_db_dir(&home)).ok_or_else(|| {
            AppError::new(ErrorCode::Internal, "未找到 HOME，无法写入用户 NSS 证书库")
        })
    }

    fn home_dir() -> Option<PathBuf> {
        std::env::var_os("HOME").map(PathBuf::from)
    }

    fn which(name: &str) -> bool {
        let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|paths| std::env::split_paths(&paths).collect())
            .unwrap_or_default();
        for extra in ["/usr/sbin", "/sbin", "/usr/local/sbin"] {
            dirs.push(PathBuf::from(extra));
        }
        dirs.into_iter().any(|dir| dir.join(name).is_file())
    }

    fn combined_output(output: &Output) -> String {
        let mut text = String::from_utf8_lossy(&output.stderr).into_owned();
        if text.trim().is_empty() {
            text = String::from_utf8_lossy(&output.stdout).into_owned();
        }
        text
    }
}

#[cfg(target_os = "linux")]
pub use runtime::{apply_proxy, install_ca, readback_summary, remove_ca, restore, snapshot};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::platform_capture::{GnomeProxySnapshot, KdeProxySnapshot, LinuxSnapshot};

    #[test]
    fn parses_gsettings_quoted_values() {
        assert_eq!(parse_gsettings_string("'manual'\n"), "manual");
        assert_eq!(parse_gsettings_string("\"127.0.0.1\""), "127.0.0.1");
        assert_eq!(parse_gsettings_string("8080"), "8080");
        assert_eq!(parse_gsettings_bool("true"), Some(true));
        assert_eq!(parse_gsettings_bool("'false'"), Some(false));
        assert_eq!(parse_gsettings_u16("1080\n"), Some(1080));
    }

    #[test]
    fn parses_kde_and_generic_proxy_urls() {
        assert_eq!(
            parse_linux_proxy_url("http://127.0.0.1 10808").as_deref(),
            Some("http://127.0.0.1:10808")
        );
        assert_eq!(
            parse_linux_proxy_url("http://proxy.local:8080").as_deref(),
            Some("http://proxy.local:8080")
        );
        assert_eq!(
            parse_linux_proxy_url("127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(parse_linux_proxy_url(""), None);
        assert_eq!(parse_linux_proxy_url("noport"), None);
    }

    #[test]
    fn original_proxy_prefers_gnome_https_then_kde() {
        let linux = LinuxSnapshot {
            gnome: Some(GnomeProxySnapshot {
                mode: "'manual'".into(),
                http_host: "'10.0.0.2'".into(),
                http_port: "8080".into(),
                https_host: "'10.0.0.3'".into(),
                https_port: "8443".into(),
                ..GnomeProxySnapshot::default()
            }),
            kde: Some(KdeProxySnapshot {
                proxy_type: "1".into(),
                http_proxy: "http://10.0.0.9 9".into(),
                ..KdeProxySnapshot::default()
            }),
        };
        assert_eq!(
            original_proxy_url(&linux).as_deref(),
            Some("http://10.0.0.3:8443")
        );

        let disabled = LinuxSnapshot {
            gnome: Some(GnomeProxySnapshot {
                mode: "'none'".into(),
                http_host: "'10.0.0.2'".into(),
                http_port: "8080".into(),
                ..GnomeProxySnapshot::default()
            }),
            kde: Some(KdeProxySnapshot {
                proxy_type: "1".into(),
                https_proxy: "http://127.0.0.1 1080".into(),
                ..KdeProxySnapshot::default()
            }),
        };
        assert_eq!(
            original_proxy_url(&disabled).as_deref(),
            Some("http://127.0.0.1:1080")
        );
    }

    #[test]
    fn gnome_and_kde_apply_arguments_are_stable() {
        let gnome = gnome_apply_pairs(18888);
        assert_eq!(
            gnome[0],
            ("org.gnome.system.proxy", "mode", "manual".into())
        );
        assert!(gnome
            .iter()
            .any(|(_, key, value)| *key == "port" && value == "18888"));
        let kde = kde_apply_pairs(18888);
        assert_eq!(kde[0], ("ProxyType", "1".into()));
        assert_eq!(kde[1].1, "http://127.0.0.1:18888");
        let write = kde_write_args("ProxyType", "1");
        assert_eq!(
            write,
            vec![
                "--file",
                "kioslaverc",
                "--group",
                "Proxy Settings",
                "--key",
                "ProxyType",
                "1"
            ]
        );
        let read = kde_read_args("httpProxy");
        assert_eq!(read.last().map(String::as_str), Some("httpProxy"));
    }

    #[test]
    fn nss_and_system_ca_command_builders() {
        let db = nss_db_dir(std::path::Path::new("/home/demo"));
        assert_eq!(
            db,
            std::path::Path::new("/home/demo")
                .join(".pki")
                .join("nssdb")
        );
        let pem = std::path::Path::new("/tmp/ca.pem");
        assert_eq!(
            nss_add_args(&db, pem),
            vec![
                "-A".into(),
                "-d".into(),
                format!("sql:{}", db.display()),
                "-n".into(),
                "QLIT Capture CA".into(),
                "-t".into(),
                "C,,".into(),
                "-i".into(),
                pem.display().to_string(),
            ]
        );
        assert!(nss_init_args(&db).contains(&"--empty-password".into()));
        assert_eq!(nss_delete_args(&db)[0], "-D");
        assert_eq!(
            detect_system_ca_layout(true, false, false, true, false),
            Some(SystemCaLayout::Debian)
        );
        assert_eq!(
            detect_system_ca_layout(false, true, false, false, true),
            Some(SystemCaLayout::Fedora)
        );
        assert_eq!(
            detect_system_ca_layout(false, false, true, false, true),
            Some(SystemCaLayout::Arch)
        );
        assert_eq!(
            detect_system_ca_layout(false, false, false, false, false),
            None
        );
        assert!(system_ca_dest(SystemCaLayout::Debian).ends_with(SYSTEM_CA_FILENAME));
        assert_eq!(
            system_ca_refresh_command(SystemCaLayout::Fedora),
            ("update-ca-trust", &["extract"][..])
        );
    }

    #[test]
    fn ca_install_outcome_and_errors() {
        let partial = CaInstallOutcome {
            nss: true,
            system: false,
            warnings: vec!["系统证书库：当前不是 root".into()],
        };
        assert!(partial.succeeded());
        assert!(partial.partial());
        assert!(summarize_ca_install(&partial).contains("NSS=已安装"));
        assert!(summarize_ca_install(&partial).contains("系统证书库=未安装"));

        let none = CaInstallOutcome {
            nss: false,
            system: false,
            warnings: vec!["NSS：未找到 certutil".into()],
        };
        assert!(!none.succeeded());

        let proxy_err = missing_proxy_backend_error();
        assert_eq!(proxy_err.code, crate::error::ErrorCode::Blocked);
        assert!(proxy_err.message.contains("gsettings"));
        assert!(proxy_err.message.contains("kwriteconfig"));
        assert!(proxy_err.message.contains("手动导入"));

        let ca_err = missing_ca_backend_error("NSS：未找到 certutil");
        assert!(ca_err.message.contains("libnss3-tools"));
        assert!(ca_err.message.contains("手动导入"));
        assert!(cert_absent_message("Could not find cert: QLIT Capture CA"));
    }
}
