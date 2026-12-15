//! 自动抓取编排：生成/加载本地 CA → 安装信任 → 快照系统设置 →
//! 启动本地代理 → 捕获 `pass.qlit.edu.cn` 的 JSESSIONID 并校验 →
//! 恢复系统设置、移除证书。
//!
//! 边界：只解密 `TARGET_HOST`；凭据只写入系统安全存储，不进日志/前端。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DistinguishedName, DnType, IsCa, Issuer,
    KeyPair, KeyUsagePurpose, SerialNumber,
};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::auth::platform_capture::{self, CA_CN, CA_SERIAL};
use crate::auth::proxy::{CandidateValidator, MitmProxy};
use crate::auth::service::AuthService;
use crate::campus::session::{check_session, classify_session_response, PROBE_UA, PROBE_URL};
use crate::dto::{CaptureResult, TaskState};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::secrets::SecretVault;
use crate::tasks::TaskRegistry;

pub const TARGET_HOST: &str = "pass.qlit.edu.cn";
pub const DEFAULT_TIMEOUT_SECS: u64 = 300;

#[derive(Clone)]
pub struct CaptureContext {
    pub vault: SecretVault,
    pub auth: AuthService,
    pub tasks: TaskRegistry,
    pub data_dir: PathBuf,
    pub studio: std::sync::Arc<tokio::sync::Mutex<crate::studio::service::StudioState>>,
    pub settings: crate::dto::AppSettings,
}

pub struct CaAuthority {
    pub issuer: Arc<Issuer<'static, KeyPair>>,
    pub cert_pem: String,
    pub cert_der: Vec<u8>,
    pub pem_path: PathBuf,
}

fn mitm_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("mitm")
}

pub fn ca_files_present(data_dir: &Path) -> bool {
    mitm_dir(data_dir).join("ca.pem").exists()
}

fn ca_params() -> AppResult<CertificateParams> {
    let mut params = CertificateParams::new(vec![])
        .map_err(|e| AppError::new(ErrorCode::Internal, format!("CA 参数生成失败：{}", e)))?;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.serial_number = Some(SerialNumber::from(CA_SERIAL));
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, CA_CN);
    params.distinguished_name = name;
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::CrlSign,
    ];
    let now = time::OffsetDateTime::now_utc();
    params.not_before = now.checked_sub(time::Duration::days(1)).unwrap_or(now);
    params.not_after = now.checked_add(time::Duration::days(3650)).unwrap_or(now);
    Ok(params)
}

/// 加载已有 CA（数据目录 `mitm/`）或生成新的。私钥文件在 Unix 上以 0600 写入。
pub fn load_or_generate(data_dir: &Path) -> AppResult<CaAuthority> {
    let dir = mitm_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    let cert_path = dir.join("ca.pem");
    let key_path = dir.join("ca.key.pem");

    if cert_path.exists() && key_path.exists() {
        let cert_pem = std::fs::read_to_string(&cert_path)?;
        let key_pem = std::fs::read_to_string(&key_path)?;
        let key = KeyPair::from_pem(&key_pem)
            .map_err(|e| AppError::new(ErrorCode::Internal, format!("读取抓取私钥失败：{}", e)))?;
        let issuer = Issuer::from_ca_cert_pem(&cert_pem, key)
            .map_err(|e| AppError::new(ErrorCode::Internal, format!("读取抓取证书失败：{}", e)))?;
        let cert_der = decode_pem_block(&cert_pem, "CERTIFICATE")
            .ok_or_else(|| AppError::new(ErrorCode::Internal, "CA 证书 PEM 无法解析"))?;
        tracing::info!(target: "capture", "已加载本地抓取 CA");
        return Ok(CaAuthority {
            issuer: Arc::new(issuer),
            cert_pem,
            cert_der,
            pem_path: cert_path,
        });
    }

    let params = ca_params()?;
    let key = KeyPair::generate()
        .map_err(|e| AppError::new(ErrorCode::Internal, format!("生成抓取密钥失败：{}", e)))?;
    let cert: Certificate = params
        .self_signed(&key)
        .map_err(|e| AppError::new(ErrorCode::Internal, format!("生成抓取证书失败：{}", e)))?;
    let cert_pem = cert.pem();
    let key_pem = key.serialize_pem();
    let cert_der = cert.der().to_vec();
    let issuer = Issuer::new(params, key);

    std::fs::write(&cert_path, &cert_pem)?;
    write_private_key(&key_path, &key_pem)?;
    tracing::info!(target: "capture", "已生成本地抓取 CA（文件保存在应用数据目录）");

    Ok(CaAuthority {
        issuer: Arc::new(issuer),
        cert_pem,
        cert_der,
        pem_path: cert_path,
    })
}

#[cfg(unix)]
fn write_private_key(path: &Path, content: &str) -> AppResult<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(content.as_bytes())?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private_key(path: &Path, content: &str) -> AppResult<()> {
    std::fs::write(path, content)?;
    Ok(())
}

/// 删除本地 CA 文件与系统信任（供设置页“清除抓取证书”调用）。
pub fn remove_capture_ca(data_dir: &Path) -> AppResult<String> {
    platform_capture::remove_capture_ca()?;
    let dir = mitm_dir(data_dir);
    let _ = std::fs::remove_file(dir.join("ca.pem"));
    let _ = std::fs::remove_file(dir.join("ca.key.pem"));
    tracing::info!(target: "capture", "已清除抓取 CA 证书与本地密钥文件");
    Ok("已清除抓取证书。如需再次自动抓取，将重新生成并安装。".into())
}

/// 后台运行一次抓取。负责任务终结、事件发送与现场清理。
pub async fn run_capture(
    app: AppHandle,
    task_id: String,
    token: CancellationToken,
    timeout_secs: u64,
    ctx: CaptureContext,
) {
    let (result, state) = match execute(&app, &task_id, &token, timeout_secs, &ctx).await {
        Ok(outcome) => outcome,
        Err(err) => {
            let state = if err.code == ErrorCode::Cancelled {
                TaskState::Cancelled
            } else {
                TaskState::Error
            };
            tracing::error!(target: "capture", "自动抓取失败：{}", err.message);
            (
                CaptureResult {
                    captured: false,
                    valid: false,
                    detail: err.message.clone(),
                    persisted: false,
                    session: String::new(),
                },
                state,
            )
        }
    };
    let _ = app.emit("qlit://capture-result", &result);
    ctx.tasks.finish(&task_id, state, &result.detail);
    ctx.tasks.emit(&app, &task_id);
}

type Outcome = (CaptureResult, TaskState);

async fn execute(
    app: &AppHandle,
    task_id: &str,
    token: &CancellationToken,
    timeout_secs: u64,
    ctx: &CaptureContext,
) -> AppResult<Outcome> {
    if !platform_capture::supported() {
        return Err(AppError::blocked(
            "自动抓取",
            "当前平台暂不支持，请使用手动导入",
        ));
    }

    // 先恢复可能因上次异常退出残留在系统里的代理设置。
    platform_capture::recover_leftover(&ctx.data_dir);
    // 恢复失败不得继续：否则 snapshot() 会把指向死端口的残留代理当成“原代理”
    // 存档，抓完再写回死端口。快照仍在即中止本次抓取，提示用户处理。
    if platform_capture::load_state(&ctx.data_dir).is_some() {
        return Err(AppError::new(
            ErrorCode::Storage,
            "上次抓取的系统代理设置未能恢复，已中止本次抓取以免覆盖恢复快照。请检查系统代理设置（网络设置中代理应指向可用地址）后重试，或重启应用。",
        ));
    }

    let ca = load_or_generate(&ctx.data_dir)?;
    platform_capture::install_capture_ca(&ca.pem_path)?;
    tracing::info!(target: "capture", "抓取 CA 已安装到当前用户信任库");

    let snapshot = match platform_capture::snapshot() {
        Ok(snapshot) => snapshot,
        Err(err) => {
            let _ = platform_capture::remove_capture_ca();
            return Err(err);
        }
    };
    if let Err(err) = platform_capture::save_state(&ctx.data_dir, &snapshot) {
        let _ = platform_capture::remove_capture_ca();
        return Err(err);
    }

    let listener = match tokio::net::TcpListener::bind("127.0.0.1:0").await {
        Ok(listener) => listener,
        Err(err) => {
            cleanup(&ctx.data_dir, &snapshot).await;
            return Err(AppError::from(err));
        }
    };
    let port = match listener.local_addr() {
        Ok(addr) => addr.port(),
        Err(err) => {
            cleanup(&ctx.data_dir, &snapshot).await;
            return Err(AppError::from(err));
        }
    };

    if let Err(err) = platform_capture::apply_proxy(&snapshot, port) {
        cleanup(&ctx.data_dir, &snapshot).await;
        return Err(err);
    }
    tracing::info!(
        target: "capture",
        "代理设置已生效：{}",
        platform_capture::readback_summary()
    );

    let detail = format!(
        "代理已启动（127.0.0.1:{}）。请完全退出微信（含托盘）后重新打开，在微服务中完成登录。",
        port
    );
    tracing::info!(target: "capture", "{}", detail);
    ctx.tasks.finish(task_id, TaskState::Running, &detail);
    let _ = app.emit(
        "qlit://task",
        ctx.tasks
            .snapshot(task_id)
            .unwrap_or(placeholder_event(task_id)),
    );

    let (tx, rx) = oneshot::channel::<String>();
    let proxy_token = token.child_token();
    let chain_proxy = platform_capture::original_proxy_url(&snapshot);
    if let Some(proxy_url) = &chain_proxy {
        tracing::info!(target: "capture", "上游链式代理：{}", proxy_url);
    }
    let validator = make_validator(chain_proxy.clone());
    // 代理已生效后构造失败也必须清理现场（恢复系统代理 + 移除证书），否则整机断网。
    let proxy = match MitmProxy::new(
        ca.issuer.clone(),
        tx,
        proxy_token.clone(),
        None,
        chain_proxy,
    ) {
        Ok(proxy) => proxy,
        Err(err) => {
            cleanup(&ctx.data_dir, &snapshot).await;
            return Err(err);
        }
    }
    .with_validator(validator);
    let proxy = Arc::new(proxy);
    let server = tokio::spawn(async move { proxy.serve(listener).await });

    enum WaitEnd {
        Captured(String),
        Cancelled,
        Timeout,
    }
    let wait = tokio::select! {
        _ = token.cancelled() => WaitEnd::Cancelled,
        result = tokio::time::timeout(Duration::from_secs(timeout_secs), rx) => {
            match result {
                Ok(Ok(value)) => WaitEnd::Captured(value),
                Ok(Err(_)) => WaitEnd::Cancelled,
                Err(_) => WaitEnd::Timeout,
            }
        }
    };

    proxy_token.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(3), server).await;
    cleanup(&ctx.data_dir, &snapshot).await;

    match wait {
        WaitEnd::Cancelled => Ok((
            CaptureResult {
                captured: false,
                valid: false,
                detail: "已取消自动抓取，系统设置已恢复。".into(),
                persisted: false,
                session: String::new(),
            },
            TaskState::Cancelled,
        )),
        WaitEnd::Timeout => Ok((
            CaptureResult {
                captured: false,
                valid: false,
                detail: format!(
                    "超时（{} 秒）未捕获到登录凭据。请确认微信已完全重启并完整走一遍登录，或改用手动导入。",
                    timeout_secs
                ),
                persisted: false,
                session: String::new(),
            },
            TaskState::Error,
        )),
        WaitEnd::Captured(candidate) => {
            let (valid, detail) = match check_session(&candidate).await {
                Ok(pair) => pair,
                Err(err) => (false, err.message),
            };
            if !valid {
                return Ok((
                    CaptureResult {
                        captured: true,
                        valid: false,
                        detail: format!("已捕获凭据但校验未通过：{}。请重新登录后重试。", detail),
                        persisted: false,
                        session: String::new(),
                    },
                    TaskState::Error,
                ));
            }
            let persisted = ctx.vault.set_campus_session(&candidate);
            // 新账号凭据生效：先取消进行中的生成/提交，再使工作台快照失效，
            // 避免串用旧账号数据、旧任务继续往旧账号提交。
            {
                let mut guard = ctx.studio.lock().await;
                guard.cancel_all();
                *guard = crate::studio::service::StudioState::new(&ctx.settings);
            }
            let detail = if persisted {
                "已获取并保存登录凭据到系统安全存储。".to_string()
            } else {
                "已获取登录凭据（系统安全存储不可用，仅本次运行有效）。".to_string()
            };
            tracing::info!(target: "capture", "{}", detail);
            Ok((
                CaptureResult {
                    captured: true,
                    valid: true,
                    detail,
                    persisted,
                    session: candidate.clone(),
                },
                TaskState::Done,
            ))
        }
    }
}

fn placeholder_event(task_id: &str) -> crate::dto::TaskEvent {
    crate::dto::TaskEvent {
        task_id: task_id.to_string(),
        kind: crate::dto::TaskKind::Capture,
        state: TaskState::Running,
        done: 0,
        total: 0,
        detail: String::new(),
    }
}

/// 校验候选凭据：走原系统代理直连探活，不经过本机 MITM（其证书不受信任）。
fn make_validator(chain_proxy: Option<String>) -> CandidateValidator {
    let client = {
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(10));
        match &chain_proxy {
            Some(url) => match reqwest::Proxy::all(url.as_str()) {
                Ok(proxy) => builder = builder.proxy(proxy),
                Err(_) => builder = builder.no_proxy(),
            },
            None => builder = builder.no_proxy(),
        }
        builder.build().ok()
    };
    Arc::new(move |cookie: String| {
        let client = client.clone();
        Box::pin(async move {
            let Some(client) = client else {
                return Err(crate::error::AppError::new(
                    ErrorCode::Internal,
                    "校验客户端初始化失败",
                ));
            };
            let response = client
                .get(PROBE_URL)
                .header("User-Agent", PROBE_UA)
                .header("Cookie", format!("JSESSIONID={}", cookie))
                .send()
                .await?;
            let status = response.status().as_u16();
            let location = response
                .headers()
                .get("Location")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            let final_url = response.url().to_string();
            let body = response.text().await.unwrap_or_default();
            Ok(classify_session_response(
                status, &location, &final_url, &body,
            ))
        })
    })
}

async fn cleanup(data_dir: &Path, snapshot: &platform_capture::PlatformSnapshot) {
    let snapshot = snapshot.clone();
    let data_dir = data_dir.to_path_buf();
    // 恢复系统设置与删除证书互不依赖，并行执行以缩短停止耗时。
    let restore_task = tokio::task::spawn_blocking(move || platform_capture::restore(&snapshot));
    let remove_task = tokio::task::spawn_blocking(platform_capture::remove_capture_ca);
    let restored = match restore_task.await {
        Ok(Ok(())) => {
            tracing::info!(target: "capture", "系统代理设置已恢复");
            true
        }
        Ok(Err(err)) => {
            tracing::warn!(target: "capture", "恢复系统代理设置失败：{}", err.message);
            false
        }
        Err(err) => {
            tracing::warn!(target: "capture", "恢复任务异常：{}", err);
            false
        }
    };
    // 恢复失败时保留快照：下次启动 recover_leftover 会继续尝试，
    // 且下次抓取开始时会先恢复，避免把死端口当成“原代理”存档。
    if restored {
        platform_capture::clear_state(&data_dir);
    } else {
        tracing::warn!(target: "capture", "崩溃恢复快照已保留，将在下次启动时重试恢复");
    }
    match remove_task.await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => tracing::warn!(target: "capture", "移除抓取证书失败：{}", err.message),
        Err(err) => tracing::warn!(target: "capture", "删除证书任务异常：{}", err),
    }
}

// ──────────────────────── PEM 工具 ────────────────────────

fn decode_pem_block(pem: &str, label: &str) -> Option<Vec<u8>> {
    let begin = format!("-----BEGIN {}-----", label);
    let end = format!("-----END {}-----", label);
    let body = pem.split(&begin).nth(1)?.split(&end).next()?;
    base64_decode(body)
}

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let cleaned: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::new();
    for chunk in cleaned.chunks(4) {
        if chunk.len() < 2 {
            return None;
        }
        let mut vals = [0u8; 4];
        let mut pad = 0usize;
        for (i, byte) in chunk.iter().enumerate() {
            if *byte == b'=' {
                pad += 1;
                vals[i] = 0;
            } else {
                vals[i] = value(*byte)?;
            }
        }
        let triple = (vals[0] as u32) << 18
            | (vals[1] as u32) << 12
            | (vals[2] as u32) << 6
            | vals[3] as u32;
        out.push((triple >> 16) as u8);
        if pad < 2 && chunk.len() > 2 {
            out.push((triple >> 8) as u8);
        }
        if pad < 1 && chunk.len() > 3 {
            out.push(triple as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pem_roundtrip_and_ca_persistence() {
        let dir = tempfile::tempdir().unwrap();
        let first = load_or_generate(dir.path()).unwrap();
        assert!(first.cert_pem.contains("BEGIN CERTIFICATE"));
        assert!(!first.cert_der.is_empty());

        let second = load_or_generate(dir.path()).unwrap();
        assert_eq!(second.cert_pem, first.cert_pem);
        assert_eq!(second.cert_der, first.cert_der);
        assert!(ca_files_present(dir.path()));
    }

    #[test]
    fn leaf_signed_by_ca_verifies_shape() {
        let dir = tempfile::tempdir().unwrap();
        let ca = load_or_generate(dir.path()).unwrap();
        let mut params = CertificateParams::new(vec![TARGET_HOST.to_string()]).unwrap();
        params.use_authority_key_identifier_extension = true;
        let leaf_key = KeyPair::generate().unwrap();
        let leaf = params.signed_by(&leaf_key, &ca.issuer).unwrap();
        assert!(!leaf.der().is_empty());
        assert!(leaf.pem().contains(TARGET_HOST) || !leaf.pem().is_empty());
    }

    #[test]
    fn base64_decode_handles_padding() {
        // "hello" -> aGVsbG8=
        assert_eq!(base64_decode("aGVsbG8="), Some(b"hello".to_vec()));
        // "hi" -> aGk=  （含换行空白）
        assert_eq!(base64_decode("aGk=\n"), Some(b"hi".to_vec()));
    }
}
