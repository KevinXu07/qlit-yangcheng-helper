//! 自动抓取的平台集成：CA 信任安装/移除、系统代理与 WebView2 环境变量
//! 的快照、应用与恢复。
//!
//! 支持 Windows、macOS 与 Linux（GNOME / KDE Plasma）。
//! 所有修改前都会把原值写入快照文件，结束/取消/异常时按快照恢复。

use std::path::{Path, PathBuf};
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
use std::process::Command;

use serde::{Deserialize, Serialize};

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
use crate::error::ErrorCode;
use crate::error::{AppError, AppResult};

pub const CA_CN: &str = "QLIT Capture CA";
/// CA 序列号（十六进制大写），用于 Windows 删除证书。
pub const CA_SERIAL_HEX: &str = "7169746361707463";
pub const CA_SERIAL: u64 = 0x7169_7463_6170_7463;

#[cfg(target_os = "windows")]
const WIN_INET_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
#[cfg(target_os = "windows")]
const WIN_ENV_KEY: &str = r"HKCU\Environment";
pub const WEBVIEW2_ENV_NAME: &str = "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegValue {
    pub name: String,
    pub kind: String,
    pub data: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MacProxyInfo {
    pub enabled: bool,
    pub server: Option<String>,
    pub port: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacSnapshot {
    pub service: String,
    pub web: Option<MacProxyInfo>,
    pub secure: Option<MacProxyInfo>,
}

/// GNOME `org.gnome.system.proxy*` 原始值，恢复时按原文写回。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GnomeProxySnapshot {
    pub mode: String,
    pub use_same_proxy: String,
    pub http_host: String,
    pub http_port: String,
    pub https_host: String,
    pub https_port: String,
    pub ignore_hosts: String,
    pub socks_host: String,
    pub socks_port: String,
}

/// KDE `kioslaverc` `[Proxy Settings]` 原始值。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct KdeProxySnapshot {
    pub config_tool: String,
    pub proxy_type: String,
    pub http_proxy: String,
    pub https_proxy: String,
    pub ftp_proxy: String,
    pub socks_proxy: String,
    pub no_proxy_for: String,
    pub proxy_config_script: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LinuxSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gnome: Option<GnomeProxySnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kde: Option<KdeProxySnapshot>,
}

/// 一次抓取期间的平台设置快照（落盘用于崩溃恢复）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlatformSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_internet: Option<Vec<RegValue>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webview2_env: Option<RegValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos: Option<MacSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux: Option<LinuxSnapshot>,
}

pub fn supported() -> bool {
    cfg!(target_os = "windows") || cfg!(target_os = "macos") || cfg!(target_os = "linux")
}

/// 系统命令统一走无窗口启动（父进程是 GUI 时，子控制台进程默认会闪烁）。
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(crate) fn command(program: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(program);
        // CREATE_NO_WINDOW
        cmd.creation_flags(0x0800_0000);
        cmd
    }
    #[cfg(not(windows))]
    {
        Command::new(program)
    }
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(crate) fn check_status(output: &std::process::Output, what: &str) -> AppResult<()> {
    if output.status.success() {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let detail = if detail.is_empty() {
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    } else {
        detail
    };
    Err(AppError::new(
        ErrorCode::Internal,
        format!(
            "{}失败（{}）：{}",
            what,
            output.status,
            crate::error::preview(&detail, 200)
        ),
    ))
}

// ──────────────────────── Windows ────────────────────────

#[cfg(target_os = "windows")]
fn reg_query(key: &str, name: &str) -> Option<RegValue> {
    let output = command("reg")
        .args(["query", key, "/v", name])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_reg_query_output(&text, name)
}

/// 解析 `reg query` 输出中的单个值：`    Name    REG_SZ    data...`
pub fn parse_reg_query_output(text: &str, wanted: &str) -> Option<RegValue> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("HKEY") {
            continue;
        }
        // 按空白块切分：Name / Type / Data（Data 可含空格）。
        fn split_at_ws(s: &str) -> (&str, &str) {
            match s.find(char::is_whitespace) {
                Some(idx) => (&s[..idx], s[idx..].trim_start()),
                None => (s, ""),
            }
        }
        let (name, rest) = split_at_ws(line);
        if !name.eq_ignore_ascii_case(wanted) {
            continue;
        }
        let (kind, data) = split_at_ws(rest);
        let kind = kind.to_string();
        let data = data.to_string();
        return Some(RegValue {
            name: wanted.to_string(),
            kind,
            data: Some(data),
        });
    }
    None
}

/// 把 `--proxy-server=...` 从浏览器参数串中替换为指定代理，其余参数原样保留。
pub fn merge_webview2_proxy_arg(existing: &str, proxy: &str) -> String {
    let tokens = split_browser_args(existing);
    let mut kept: Vec<String> = Vec::new();
    let mut iter = tokens.into_iter().peekable();
    while let Some(token) = iter.next() {
        if token.starts_with("--proxy-server=") {
            continue;
        }
        if token == "--proxy-server" {
            let _ = iter.next();
            continue;
        }
        kept.push(token);
    }
    kept.push(format!("--proxy-server={}", proxy));
    // 抓取期间的临时参数：本地 CA 未必被微信内核信任，旧版同样靠它保证页面可达；
    // 结束恢复时会按快照整段还原环境变量，此参数随之消失。
    if !kept
        .iter()
        .any(|t| t.starts_with("--ignore-certificate-errors"))
    {
        kept.push("--ignore-certificate-errors".to_string());
    }
    kept.join(" ")
}

/// 按空白切分浏览器参数，双引号内的空白不切分；引号保留在 token 内。
fn split_browser_args(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in input.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            ' ' | '\t' if !in_quotes => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

#[cfg(target_os = "windows")]
pub fn windows_snapshot() -> PlatformSnapshot {
    let internet_names = ["ProxyEnable", "ProxyServer", "AutoConfigURL"];
    let internet: Vec<RegValue> = internet_names
        .iter()
        .map(|name| {
            reg_query(WIN_INET_KEY, name).unwrap_or(RegValue {
                name: name.to_string(),
                kind: if *name == "ProxyEnable" {
                    "REG_DWORD".into()
                } else {
                    "REG_SZ".into()
                },
                data: None,
            })
        })
        .collect();
    PlatformSnapshot {
        windows_internet: Some(internet),
        webview2_env: Some(
            reg_query(WIN_ENV_KEY, WEBVIEW2_ENV_NAME).unwrap_or(RegValue {
                name: WEBVIEW2_ENV_NAME.into(),
                kind: "REG_SZ".into(),
                data: None,
            }),
        ),
        macos: None,
        linux: None,
    }
}

#[cfg(target_os = "windows")]
fn reg_set(key: &str, value: &RegValue) -> AppResult<()> {
    match &value.data {
        None => {
            let _ = command("reg")
                .args(["delete", key, "/v", &value.name, "/f"])
                .output();
            Ok(())
        }
        Some(data) => {
            let output = command("reg")
                .args([
                    "add",
                    key,
                    "/v",
                    &value.name,
                    "/t",
                    &value.kind,
                    "/d",
                    data,
                    "/f",
                ])
                .output()
                .map_err(AppError::from)?;
            check_status(&output, &format!("写入注册表 {}", value.name))
        }
    }
}

/// 写用户环境变量到注册表，并立即广播 WM_SETTINGCHANGE。
/// PowerShell 冷启动在本机约 7 秒，会导致新启动的微信读不到新环境变量；
/// 改用 user32 直接广播（毫秒级），注册表写入本身即时生效。
#[cfg(target_os = "windows")]
fn set_user_env_fast(name: &str, value: Option<&str>) {
    let reg_result = reg_set(
        WIN_ENV_KEY,
        &RegValue {
            name: name.to_string(),
            kind: "REG_SZ".into(),
            data: value.map(|v| v.to_string()),
        },
    );
    if let Err(err) = &reg_result {
        tracing::warn!(target: "capture", "写入用户环境变量失败：{}", err.message);
        return;
    }
    broadcast_environment_change();
}

#[cfg(target_os = "windows")]
fn broadcast_environment_change() {
    #[link(name = "user32")]
    extern "system" {
        fn SendMessageTimeoutW(
            hwnd: isize,
            msg: u32,
            wparam: usize,
            lparam: *const u16,
            flags: u32,
            timeout: u32,
            result: *mut usize,
        ) -> isize;
    }
    const HWND_BROADCAST: isize = -1;
    const WM_SETTINGCHANGE: u32 = 0x001A;
    const SMTO_ABORTIFHUNG: u32 = 0x0002;
    let wide: Vec<u16> = "Environment"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut result: usize = 0;
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            wide.as_ptr(),
            SMTO_ABORTIFHUNG,
            3000,
            &mut result,
        );
    }
}

#[cfg(target_os = "windows")]
pub fn windows_apply(snapshot: &PlatformSnapshot, port: u16) -> AppResult<()> {
    reg_set(
        WIN_INET_KEY,
        &RegValue {
            name: "ProxyEnable".into(),
            kind: "REG_DWORD".into(),
            data: Some("0x1".into()),
        },
    )?;
    reg_set(
        WIN_INET_KEY,
        &RegValue {
            name: "ProxyServer".into(),
            kind: "REG_SZ".into(),
            data: Some(format!("127.0.0.1:{}", port)),
        },
    )?;
    let existing = snapshot
        .webview2_env
        .as_ref()
        .and_then(|v| v.data.clone())
        .unwrap_or_default();
    let merged = merge_webview2_proxy_arg(&existing, &format!("http://127.0.0.1:{}", port));
    set_user_env_fast(WEBVIEW2_ENV_NAME, Some(&merged));
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn windows_restore(snapshot: &PlatformSnapshot) -> AppResult<()> {
    if let Some(values) = &snapshot.windows_internet {
        for value in values {
            reg_set(WIN_INET_KEY, value)?;
        }
    }
    if let Some(env) = &snapshot.webview2_env {
        set_user_env_fast(WEBVIEW2_ENV_NAME, env.data.as_deref());
    }
    Ok(())
}

/// 回读当前系统代理与 WebView2 环境变量状态（供抓取启动时写日志确认设置已生效）。
/// 只返回代理地址与是否含 proxy-server 参数，不返回完整环境变量内容。
#[cfg(target_os = "windows")]
pub fn readback_summary() -> String {
    let proxy = reg_query(WIN_INET_KEY, "ProxyServer")
        .and_then(|v| v.data)
        .unwrap_or_default();
    let env_has_proxy = reg_query(WIN_ENV_KEY, WEBVIEW2_ENV_NAME)
        .and_then(|v| v.data)
        .map(|data| data.contains("--proxy-server="))
        .unwrap_or(false);
    format!(
        "系统代理={}；WebView2参数含proxy-server={}",
        if proxy.is_empty() {
            "（无）"
        } else {
            &proxy
        },
        env_has_proxy
    )
}

#[cfg(target_os = "linux")]
pub fn readback_summary() -> String {
    crate::auth::linux_capture::readback_summary()
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn readback_summary() -> String {
    String::new()
}

#[cfg(target_os = "windows")]
pub fn install_ca(pem_path: &Path) -> AppResult<()> {
    // -user：只装当前用户根存储（无需管理员，也不影响整机其他账户）。
    let output = command("certutil")
        .args([
            "-addstore",
            "-user",
            "-f",
            "Root",
            &pem_path.display().to_string(),
        ])
        .output()
        .map_err(AppError::from)?;
    check_status(&output, "安装抓取证书到当前用户根证书存储")
}

/// 查证书是否在指定范围的根存储中（-store 不存在时退出码非 0；
/// 而 -delstore 对不存在项也返回 0，不能据此判断删除成功）。
#[cfg(target_os = "windows")]
fn cert_exists(user_scope: bool, key: &str) -> bool {
    let mut cmd = command("certutil");
    cmd.arg("-store");
    if user_scope {
        cmd.arg("-user");
    }
    match cmd.args(["Root", key]).output() {
        Ok(out) => out.status.success(),
        Err(_) => false,
    }
}

#[cfg(target_os = "windows")]
pub fn remove_ca() -> AppResult<()> {
    // 先查后删、删后复查：先用户存储（本版装入处；序列号优先、名称兜底），
    // 再兼容旧版整机残留。任何一处确认删除（或本来就不存在）即视为已清理；
    // 存在却删不掉（或复查仍在）才报错，界面不得显示“已清除”。
    let mut last_err: Option<AppError> = None;
    let mut found_anywhere = false;
    for user_scope in [true, false] {
        for key in [CA_SERIAL_HEX, CA_CN] {
            if !cert_exists(user_scope, key) {
                continue;
            }
            found_anywhere = true;
            let mut cmd = command("certutil");
            cmd.arg("-delstore");
            if user_scope {
                cmd.arg("-user");
            }
            match cmd.args(["Root", key]).output() {
                Ok(out) => {
                    if let Err(err) = check_status(&out, "移除抓取证书") {
                        last_err = Some(err);
                        continue;
                    }
                }
                Err(err) => {
                    last_err = Some(AppError::from(err));
                    continue;
                }
            }
            if !cert_exists(user_scope, key) {
                return Ok(());
            }
            last_err = Some(AppError::new(
                crate::error::ErrorCode::Storage,
                "抓取证书删除后仍存在于根证书存储",
            ));
        }
    }
    if !found_anywhere {
        // 两个存储里都没有（已删过或从未安装）：幂等清理成功。
        return Ok(());
    }
    Err(last_err.unwrap_or_else(|| {
        AppError::new(
            crate::error::ErrorCode::Storage,
            "未能移除抓取证书（用户与整机根存储均未删除成功）",
        )
    }))
}

// ──────────────────────── macOS ────────────────────────

/// 解析 `networksetup -getwebproxy` 输出。
pub fn parse_mac_proxy_output(text: &str) -> MacProxyInfo {
    let mut info = MacProxyInfo::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Enabled" => info.enabled = value.eq_ignore_ascii_case("yes"),
            "Server" => {
                if !value.is_empty() {
                    info.server = Some(value.to_string());
                }
            }
            "Port" => info.port = value.parse::<u16>().ok(),
            _ => {}
        }
    }
    info
}

/// 解析 `networksetup -listnetworkserviceorder` 输出：(服务名, 设备名)。
pub fn parse_mac_service_order(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut name: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('(') && line.contains(')') && !line.contains("Hardware Port") {
            let inner = line.trim_start_matches('(');
            if let Some((_, rest)) = inner.split_once(')') {
                name = Some(rest.trim().trim_start_matches('*').trim().to_string());
                continue;
            }
        }
        if line.contains("Hardware Port:") {
            if let Some(device) = line
                .split("Device:")
                .nth(1)
                .map(|s| s.trim().trim_end_matches(')').trim().to_string())
            {
                if let Some(service) = name.take() {
                    out.push((service, device));
                }
            }
        }
    }
    out
}

/// 解析 `security login-keychain` / `default-keychain` 输出。
/// 系统会打印带缩进和双引号的路径，例如 `    "/Users/me/Library/Keychains/login.keychain-db"`。
/// 若不剥掉引号，后续 `-k` 会把引号当成路径的一部分，触发
/// `SecCertificateAddToKeychain: The specified keychain could not be found`。
pub fn parse_security_keychain_path(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(trimmed)
        .trim();
    if unquoted.is_empty() {
        None
    } else {
        Some(unquoted.to_string())
    }
}

/// 解析 `route -n get default` 输出中的 `interface: en0`。
pub fn parse_default_interface(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("interface:") {
            let value = rest.trim().to_string();
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn networksetup(args: &[&str]) -> AppResult<String> {
    let output = command("networksetup")
        .args(args)
        .output()
        .map_err(AppError::from)?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    // 系统代理修改通常需要管理员权限：回退到带系统授权弹窗的 osascript 执行。
    let shell_cmd = std::iter::once("networksetup")
        .chain(args.iter().copied())
        .map(shell_quote)
        .collect::<Vec<_>>()
        .join(" ");
    let osa = format!(
        "do shell script \"{}\" with administrator privileges",
        shell_cmd.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let output2 = command("osascript")
        .args(["-e", &osa])
        .output()
        .map_err(AppError::from)?;
    if output2.status.success() {
        return Ok(String::from_utf8_lossy(&output2.stdout).into_owned());
    }
    let detail = String::from_utf8_lossy(&output2.stderr).trim().to_string();
    Err(AppError::new(
        ErrorCode::Internal,
        format!(
            "networksetup {} 失败：{}",
            args.first().unwrap_or(&""),
            crate::error::preview(&detail, 200)
        ),
    ))
}

#[cfg(target_os = "macos")]
fn shell_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "'\\''"))
}

#[cfg(target_os = "macos")]
fn mac_active_service() -> AppResult<String> {
    let order_text = networksetup(&["-listnetworkserviceorder"])?;
    let services = parse_mac_service_order(&order_text);
    if let Ok(route) = command("route").args(["-n", "get", "default"]).output() {
        if let Some(iface) = parse_default_interface(&String::from_utf8_lossy(&route.stdout)) {
            if let Some((name, _)) = services.iter().find(|(_, device)| device == &iface) {
                return Ok(name.clone());
            }
        }
    }
    services
        .into_iter()
        .next()
        .map(|(name, _)| name)
        .ok_or_else(|| AppError::new(ErrorCode::Internal, "未找到可用的网络服务"))
}

#[cfg(target_os = "macos")]
fn mac_proxy_info(service: &str, secure: bool) -> AppResult<MacProxyInfo> {
    let flag = if secure {
        "-getsecurewebproxy"
    } else {
        "-getwebproxy"
    };
    Ok(parse_mac_proxy_output(&networksetup(&[flag, service])?))
}

#[cfg(target_os = "macos")]
pub fn macos_snapshot() -> AppResult<PlatformSnapshot> {
    let service = mac_active_service()?;
    Ok(PlatformSnapshot {
        windows_internet: None,
        webview2_env: None,
        macos: Some(MacSnapshot {
            web: Some(mac_proxy_info(&service, false)?),
            secure: Some(mac_proxy_info(&service, true)?),
            service,
        }),
        linux: None,
    })
}

#[cfg(target_os = "macos")]
fn mac_restore_one(service: &str, secure: bool, orig: &MacProxyInfo) -> AppResult<()> {
    let set_cmd = if secure {
        "-setsecurewebproxy"
    } else {
        "-setwebproxy"
    };
    let state_cmd = if secure {
        "-setsecurewebproxystate"
    } else {
        "-setwebproxystate"
    };
    match (&orig.server, orig.port) {
        (Some(server), Some(port)) if orig.enabled => {
            networksetup(&[set_cmd, service, server, &port.to_string()])?;
            let _ = networksetup(&[state_cmd, service, "on"]);
        }
        _ => {
            let _ = networksetup(&[state_cmd, service, "off"]);
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn macos_apply(_snapshot: &PlatformSnapshot, port: u16) -> AppResult<()> {
    let service = mac_active_service()?;
    networksetup(&["-setwebproxy", &service, "127.0.0.1", &port.to_string()])?;
    networksetup(&[
        "-setsecurewebproxy",
        &service,
        "127.0.0.1",
        &port.to_string(),
    ])?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn macos_restore(snapshot: &PlatformSnapshot) -> AppResult<()> {
    if let Some(mac) = &snapshot.macos {
        if let Some(web) = &mac.web {
            mac_restore_one(&mac.service, false, web)?;
        }
        if let Some(secure) = &mac.secure {
            mac_restore_one(&mac.service, true, secure)?;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn security_keychain_path(args: &[&str], what: &str) -> AppResult<String> {
    let output = command("security")
        .args(args)
        .output()
        .map_err(AppError::from)?;
    check_status(&output, what)?;
    parse_security_keychain_path(&String::from_utf8_lossy(&output.stdout)).ok_or_else(|| {
        AppError::new(
            ErrorCode::Internal,
            format!("{what}失败：未能解析钥匙串路径"),
        )
    })
}

#[cfg(target_os = "macos")]
fn login_keychain() -> AppResult<String> {
    if let Ok(path) = security_keychain_path(&["login-keychain"], "读取登录钥匙串") {
        if Path::new(&path).exists() {
            return Ok(path);
        }
    }
    if let Ok(path) = security_keychain_path(&["default-keychain", "-d", "user"], "读取默认钥匙串")
    {
        if Path::new(&path).exists() {
            return Ok(path);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let fallback = PathBuf::from(home).join("Library/Keychains/login.keychain-db");
        if fallback.exists() {
            return Ok(fallback.display().to_string());
        }
    }
    Err(AppError::new(
        ErrorCode::Internal,
        "未找到登录钥匙串，无法安装抓取证书",
    ))
}

#[cfg(target_os = "macos")]
pub fn install_ca(pem_path: &Path) -> AppResult<()> {
    let keychain = login_keychain()?;
    // 用户级信任，不用 -d（-d 写管理员证书库，需要提权）。系统会弹出确认框。
    let output = command("security")
        .args([
            "add-trusted-cert",
            "-r",
            "trustRoot",
            "-k",
            &keychain,
            &pem_path.display().to_string(),
        ])
        .output()
        .map_err(AppError::from)?;
    check_status(&output, "安装抓取证书到登录钥匙串")
}

#[cfg(target_os = "macos")]
fn export_capture_ca_pem(keychain: &str) -> Option<PathBuf> {
    let output = command("security")
        .args(["find-certificate", "-c", CA_CN, "-p", keychain])
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    let path = std::env::temp_dir().join(format!("qlit-capture-ca-{}.pem", std::process::id()));
    std::fs::write(&path, &output.stdout).ok()?;
    Some(path)
}

#[cfg(target_os = "macos")]
pub fn remove_ca() -> AppResult<()> {
    let keychain = login_keychain()?;
    if let Some(pem_path) = export_capture_ca_pem(&keychain) {
        let _ = command("security")
            .args(["remove-trusted-cert", &pem_path.display().to_string()])
            .output();
        let _ = std::fs::remove_file(&pem_path);
    }
    let output = command("security")
        .args(["delete-certificate", "-c", CA_CN, &keychain])
        .output()
        .map_err(AppError::from)?;
    if output.status.success() {
        return Ok(());
    }
    // 证书本不在钥匙串中（已删过）视为已清理；其余失败如实报错。
    let stderr = String::from_utf8_lossy(&output.stderr).to_lowercase();
    if stderr.contains("could not be found") || stderr.contains("not found") {
        return Ok(());
    }
    check_status(&output, "移除抓取证书")
}

// ──────────────────────── 通用分发 ────────────────────────

/// 平台快照（当前平台）。
pub fn snapshot() -> AppResult<PlatformSnapshot> {
    #[cfg(target_os = "windows")]
    {
        Ok(windows_snapshot())
    }
    #[cfg(target_os = "macos")]
    {
        macos_snapshot()
    }
    #[cfg(target_os = "linux")]
    {
        crate::auth::linux_capture::snapshot()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err(AppError::blocked(
            "自动抓取",
            "当前平台暂不支持，请使用手动导入",
        ))
    }
}

/// 应用代理设置（端口为已绑定的本地代理端口）。
pub fn apply_proxy(snapshot: &PlatformSnapshot, port: u16) -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        windows_apply(snapshot, port)
    }
    #[cfg(target_os = "macos")]
    {
        macos_apply(snapshot, port)
    }
    #[cfg(target_os = "linux")]
    {
        crate::auth::linux_capture::apply_proxy(snapshot, port)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (snapshot, port);
        Err(AppError::blocked("自动抓取", "当前平台暂不支持"))
    }
}

/// 按快照恢复（不依赖当前平台判断之外的状态）。
pub fn restore(snapshot: &PlatformSnapshot) -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        windows_restore(snapshot)
    }
    #[cfg(target_os = "macos")]
    {
        macos_restore(snapshot)
    }
    #[cfg(target_os = "linux")]
    {
        crate::auth::linux_capture::restore(snapshot)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = snapshot;
        Ok(())
    }
}

/// 从快照推导用户原先的系统代理地址（供代理链式转发）。
/// 没有原代理时返回 None（直连）。Windows 的 ProxyServer 可能是
/// `127.0.0.1:10808` 或 `http=...;https=...` 形式。
pub fn original_proxy_url(snapshot: &PlatformSnapshot) -> Option<String> {
    if let Some(values) = &snapshot.windows_internet {
        let enabled = values.iter().any(|v| {
            v.name.eq_ignore_ascii_case("ProxyEnable")
                && matches!(v.data.as_deref(), Some("0x1") | Some("1"))
        });
        if enabled {
            if let Some(server) = values
                .iter()
                .find(|v| v.name.eq_ignore_ascii_case("ProxyServer"))
                .and_then(|v| v.data.as_deref())
            {
                return parse_windows_proxy_server(server);
            }
        }
    }
    if let Some(mac) = &snapshot.macos {
        for info in [&mac.secure, &mac.web].into_iter().flatten() {
            if info.enabled {
                if let (Some(server), Some(port)) = (&info.server, info.port) {
                    return Some(format!("http://{}:{}", server, port));
                }
            }
        }
    }
    if let Some(linux) = &snapshot.linux {
        if let Some(url) = crate::auth::linux_capture::original_proxy_url(linux) {
            return Some(url);
        }
    }
    None
}

/// 解析 Windows `ProxyServer` 值，返回 `http://host:port` 形式。
pub fn parse_windows_proxy_server(value: &str) -> Option<String> {
    let mut bare: Option<String> = None;
    let mut http_entry: Option<String> = None;
    for part in value.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (scheme, hostport) = match part.split_once('=') {
            Some((scheme, rest)) => (scheme.trim().to_ascii_lowercase(), rest.trim()),
            None => (String::new(), part),
        };
        let hostport = hostport
            .strip_prefix("http://")
            .or_else(|| hostport.strip_prefix("https://"))
            .unwrap_or(hostport)
            .trim()
            .to_string();
        // 必须是 host:port 形式。
        let valid = hostport
            .rsplit_once(':')
            .is_some_and(|(_, port)| port.parse::<u16>().is_ok());
        if !valid {
            continue;
        }
        match scheme.as_str() {
            "https" => return Some(format!("http://{}", hostport)),
            "http" => http_entry = Some(format!("http://{}", hostport)),
            "" => bare = Some(format!("http://{}", hostport)),
            _ => {}
        }
    }
    http_entry.or(bare)
}

/// 安装 CA 到当前用户信任库。pem_path 为 PEM 编码的 CA 证书。
pub fn install_capture_ca(pem_path: &Path) -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        install_ca(pem_path)
    }
    #[cfg(target_os = "macos")]
    {
        install_ca(pem_path)
    }
    #[cfg(target_os = "linux")]
    {
        crate::auth::linux_capture::install_ca(pem_path)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = pem_path;
        Err(AppError::blocked("自动抓取", "当前平台暂不支持"))
    }
}

/// 从当前用户信任库移除抓取 CA（best effort）。
pub fn remove_capture_ca() -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        remove_ca()
    }
    #[cfg(target_os = "macos")]
    {
        remove_ca()
    }
    #[cfg(target_os = "linux")]
    {
        crate::auth::linux_capture::remove_ca()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Ok(())
    }
}

// ──────────────────────── 快照文件（崩溃恢复） ────────────────────────

pub fn state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("capture-state.json")
}

pub fn save_state(data_dir: &Path, snapshot: &PlatformSnapshot) -> AppResult<()> {
    std::fs::create_dir_all(data_dir)?;
    let body = serde_json::to_string_pretty(snapshot)?;
    let tmp = state_path(data_dir).with_extension("json.tmp");
    write_synced(&tmp, body.as_bytes())?;
    std::fs::rename(&tmp, state_path(data_dir))?;
    Ok(())
}

/// 写文件并刷盘（崩溃恢复快照不能是半截文件）。
pub(crate) fn write_synced(path: &Path, bytes: &[u8]) -> AppResult<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

pub fn load_state(data_dir: &Path) -> Option<PlatformSnapshot> {
    let raw = std::fs::read_to_string(state_path(data_dir)).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn clear_state(data_dir: &Path) {
    let _ = std::fs::remove_file(state_path(data_dir));
}

/// 启动时若发现上次抓取异常退出留下的快照，尝试恢复并清除。
/// 恢复失败时**保留快照**，下次启动继续重试，避免代理永久停在死端口且快照丢失。
pub fn recover_leftover(data_dir: &Path) {
    let Some(snapshot) = load_state(data_dir) else {
        return;
    };
    let restored = match restore(&snapshot) {
        Ok(()) => {
            tracing::warn!(target: "capture", "已恢复上次异常退出留下的代理设置");
            true
        }
        Err(err) => {
            tracing::warn!(
                target: "capture",
                "恢复上次代理设置失败（快照保留，下次启动重试）：{}",
                err.message
            );
            false
        }
    };
    if let Err(err) = remove_capture_ca() {
        tracing::warn!(target: "capture", "移除上次抓取证书失败：{}", err.message);
    }
    if restored {
        clear_state(data_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_reg_query_sz_and_dword() {
        let text = "HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\r\n    ProxyEnable    REG_DWORD    0x1\r\n    ProxyServer    REG_SZ    127.0.0.1:10808\r\n";
        let enable = parse_reg_query_output(text, "ProxyEnable").unwrap();
        assert_eq!(enable.kind, "REG_DWORD");
        assert_eq!(enable.data.as_deref(), Some("0x1"));
        let server = parse_reg_query_output(text, "ProxyServer").unwrap();
        assert_eq!(server.data.as_deref(), Some("127.0.0.1:10808"));
    }

    #[test]
    fn webview2_merge_replaces_proxy_arg() {
        assert_eq!(
            merge_webview2_proxy_arg(
                "--no-sandbox --proxy-server=http://127.0.0.1:9999",
                "http://127.0.0.1:18888"
            ),
            "--no-sandbox --proxy-server=http://127.0.0.1:18888 --ignore-certificate-errors"
        );
        assert_eq!(
            merge_webview2_proxy_arg("", "http://127.0.0.1:18888"),
            "--proxy-server=http://127.0.0.1:18888 --ignore-certificate-errors"
        );
    }

    #[test]
    fn parses_windows_proxy_server_forms() {
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:10808").as_deref(),
            Some("http://127.0.0.1:10808")
        );
        assert_eq!(
            parse_windows_proxy_server("http=127.0.0.1:10808;https=127.0.0.1:10809").as_deref(),
            Some("http://127.0.0.1:10809")
        );
        assert_eq!(
            parse_windows_proxy_server("http=http://127.0.0.1:10808").as_deref(),
            Some("http://127.0.0.1:10808")
        );
        assert_eq!(parse_windows_proxy_server(""), None);
        assert_eq!(parse_windows_proxy_server("nocolon"), None);
    }

    #[test]
    fn parses_mac_proxy_output() {
        let info = parse_mac_proxy_output(
            "Enabled: Yes\nServer: proxy.local\nPort: 8080\nAuthenticated Proxy Enabled: 0\n",
        );
        assert!(info.enabled);
        assert_eq!(info.server.as_deref(), Some("proxy.local"));
        assert_eq!(info.port, Some(8080));

        let off = parse_mac_proxy_output("Enabled: No\nServer: \nPort: 0\n");
        assert!(!off.enabled);
        assert_eq!(off.port, Some(0));
    }

    #[test]
    fn parses_mac_service_order_and_interface() {
        let text = "(1) Wi-Fi\n(Hardware Port: Wi-Fi, Device: en0)\n\n(2) Thunderbolt Bridge\n(Hardware Port: Thunderbolt Bridge, Device: bridge0)\n";
        let services = parse_mac_service_order(text);
        assert_eq!(services.len(), 2);
        assert_eq!(services[0], ("Wi-Fi".to_string(), "en0".to_string()));
        assert_eq!(
            parse_default_interface("   interface: en0\n"),
            Some("en0".to_string())
        );
    }

    #[test]
    fn parses_quoted_security_keychain_path() {
        assert_eq!(
            parse_security_keychain_path(
                "    \"/Users/lume/Library/Keychains/login.keychain-db\"\n"
            )
            .as_deref(),
            Some("/Users/lume/Library/Keychains/login.keychain-db")
        );
        assert_eq!(
            parse_security_keychain_path("/Users/lume/Library/Keychains/login.keychain-db")
                .as_deref(),
            Some("/Users/lume/Library/Keychains/login.keychain-db")
        );
        assert_eq!(parse_security_keychain_path("   \n"), None);
        assert_eq!(parse_security_keychain_path("\"\""), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn live_login_keychain_output_needs_quote_stripping() {
        let output = std::process::Command::new("security")
            .args(["login-keychain"])
            .output()
            .expect("security login-keychain");
        assert!(output.status.success());
        let raw = String::from_utf8_lossy(&output.stdout);
        assert!(
            raw.contains('"'),
            "security login-keychain still prints a quoted path: {raw:?}"
        );
        let path = parse_security_keychain_path(&raw).expect("parse keychain path");
        assert!(!path.contains('"'), "{path}");
        assert!(
            std::path::Path::new(&path).exists(),
            "parsed keychain path should exist: {path}"
        );
    }
}
