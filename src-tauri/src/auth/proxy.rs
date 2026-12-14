//! 本地 MITM 代理核心。
//!
//! 行为边界：
//! - 只对 [`TARGET_HOST`]（`pass.qlit.edu.cn`）做 TLS 解密，并从其请求 Cookie
//!   中提取 `JSESSIONID`；
//! - 其他主机的 CONNECT 直接双向透传，不解密、不记录内容；
//! - 解密后的请求转发到真实上游，响应原样回写，尽量不影响登录流程。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex as StdMutex;
use rcgen::{CertificateParams, ExtendedKeyUsagePurpose, Issuer, KeyPair, KeyUsagePurpose};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Mutex as TokioMutex};
use tokio_util::sync::CancellationToken;

use crate::auth::capture::TARGET_HOST;
use crate::campus::session::check_session;
use crate::error::{AppError, AppResult, ErrorCode};

const MAX_HEAD_BYTES: usize = 64 * 1024;
const MAX_REQUEST_BODY: usize = 5 * 1024 * 1024;
const MAX_RESPONSE_BODY: usize = 10 * 1024 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub type CapturedSender = oneshot::Sender<String>;
type LeafPair = (Vec<u8>, Vec<u8>);

pub type CandidateValidator = Arc<
    dyn Fn(
            String,
        )
            -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<(bool, String)>> + Send>>
        + Send
        + Sync,
>;

pub struct MitmProxy {
    issuer: Arc<Issuer<'static, KeyPair>>,
    captured: Arc<StdMutex<Option<CapturedSender>>>,
    validate: CandidateValidator,
    token: CancellationToken,
    upstream_base: Option<String>,
    upstream: reqwest::Client,
    leaf_cache: Arc<TokioMutex<HashMap<String, LeafPair>>>,
}

impl MitmProxy {
    pub fn new(
        issuer: Arc<Issuer<'static, KeyPair>>,
        captured: oneshot::Sender<String>,
        token: CancellationToken,
        upstream_base: Option<String>,
    ) -> AppResult<Self> {
        let upstream = reqwest::Client::builder()
            .no_proxy()
            .use_rustls_tls()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self {
            issuer,
            captured: Arc::new(StdMutex::new(Some(captured))),
            validate: Arc::new(|cookie: String| {
                Box::pin(async move { check_session(&cookie).await })
            }),
            token,
            upstream_base,
            upstream,
            leaf_cache: Arc::new(TokioMutex::new(HashMap::new())),
        })
    }

    pub fn with_validator(mut self, validate: CandidateValidator) -> Self {
        self.validate = validate;
        self
    }

    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        loop {
            tokio::select! {
                _ = self.token.cancelled() => break,
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else { continue };
                    let proxy = self.clone();
                    tokio::spawn(async move {
                        if let Err(err) = proxy.handle_connection(stream).await {
                            tracing::debug!(target: "capture", "代理连接处理结束：{}", err.message);
                        }
                    });
                }
            }
        }
    }

    async fn handle_connection(self: Arc<Self>, mut stream: TcpStream) -> AppResult<()> {
        let (head, leftover) = match read_head(&mut stream, MAX_HEAD_BYTES).await? {
            Some(pair) => pair,
            None => return Ok(()),
        };
        let Some(request) = parse_request_head(&head) else {
            let _ = stream
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                .await;
            return Ok(());
        };

        if !request.method.eq_ignore_ascii_case("CONNECT") {
            let _ = stream
                .write_all(b"HTTP/1.1 501 Not Implemented\r\nContent-Length: 0\r\n\r\n")
                .await;
            return Ok(());
        }
        let Some((host, port)) = parse_authority(&request.target) else {
            let _ = stream
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                .await;
            return Ok(());
        };

        if host != TARGET_HOST {
            return self.passthrough(stream, leftover, &host, port).await;
        }

        stream
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await?;

        // read_head 可能已把 ClientHello 的前几个字节读进缓冲区，必须带入 TLS 握手。
        let prefixed = PrefixedStream::new(stream, leftover);
        let (cert_der, key_der) = self.leaf_for(&host).await?;
        let config = server_config(cert_der, key_der)?;
        let acceptor = tokio_rustls::TlsAcceptor::from(config);
        let mut tls = match tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(prefixed)).await
        {
            Ok(Ok(stream)) => stream,
            _ => return Ok(()),
        };
        let result = self.handle_tls_requests(&mut tls).await;
        // 优雅关闭：发出 close_notify，避免客户端把正常结束当成截断错误。
        let _ = tls.shutdown().await;
        result
    }

    async fn passthrough(
        &self,
        mut client: TcpStream,
        leftover: Vec<u8>,
        host: &str,
        port: u16,
    ) -> AppResult<()> {
        let mut upstream =
            match tokio::time::timeout(Duration::from_secs(10), TcpStream::connect((host, port)))
                .await
            {
                Ok(Ok(stream)) => stream,
                _ => {
                    let _ = client
                        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                        .await;
                    return Ok(());
                }
            };
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await?;
        if !leftover.is_empty() {
            upstream.write_all(&leftover).await?;
        }
        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        Ok(())
    }

    async fn leaf_for(&self, host: &str) -> AppResult<LeafPair> {
        if let Some(pair) = self.leaf_cache.lock().await.get(host) {
            return Ok(pair.clone());
        }
        let mut params = CertificateParams::new(vec![host.to_string()]).map_err(|e| {
            AppError::new(ErrorCode::Internal, format!("生成叶证书参数失败：{}", e))
        })?;
        params.use_authority_key_identifier_extension = true;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let key = KeyPair::generate().map_err(|e| {
            AppError::new(ErrorCode::Internal, format!("生成叶证书密钥失败：{}", e))
        })?;
        let cert = params
            .signed_by(&key, &self.issuer)
            .map_err(|e| AppError::new(ErrorCode::Internal, format!("签发叶证书失败：{}", e)))?;
        let pair = (cert.der().to_vec(), key.serialized_der().to_vec());
        self.leaf_cache
            .lock()
            .await
            .insert(host.to_string(), pair.clone());
        Ok(pair)
    }

    async fn handle_tls_requests<S>(&self, stream: &mut S) -> AppResult<()>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        let mut conn = BufferedConn {
            stream,
            buf: Vec::new(),
        };

        for _ in 0..64 {
            if self.token.is_cancelled() {
                break;
            }
            let request = match tokio::time::timeout(REQUEST_TIMEOUT, conn.read_request()).await {
                Ok(Ok(Some(req))) => req,
                _ => break,
            };
            let close_after = request.headers.iter().any(|(k, v)| {
                k.eq_ignore_ascii_case("connection") && v.to_lowercase().contains("close")
            }) || request.version.eq_ignore_ascii_case("HTTP/1.0");
            let candidate = extract_jsessionid(&request);

            let forwarded = self.forward(&request).await;
            match forwarded {
                Ok(response) => {
                    let rendered = render_response(&response);
                    if conn.stream.write_all(&rendered).await.is_err() {
                        break;
                    }
                    let _ = conn.stream.flush().await;
                }
                Err(_) => {
                    let _ = conn
                        .stream
                        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    break;
                }
            }

            if let Some(cookie) = candidate {
                // 只有校验通过的凭据才结束抓取；残留旧 Cookie 校验失败时继续等待。
                match (self.validate.clone())(cookie.clone()).await {
                    Ok((true, _)) => {
                        let sender = self.captured.lock().take();
                        if let Some(sender) = sender {
                            let _ = sender.send(cookie);
                        }
                    }
                    Ok((false, detail)) => {
                        tracing::info!(target: "capture", "捕获到候选凭据但校验未通过，继续等待：{}", detail);
                    }
                    Err(err) => {
                        tracing::warn!(target: "capture", "候选凭据校验异常，继续等待：{}", err.message);
                    }
                }
            }
            if close_after {
                break;
            }
        }
        Ok(())
    }

    async fn forward(&self, request: &ParsedRequest) -> AppResult<ForwardedResponse> {
        let base = self
            .upstream_base
            .clone()
            .unwrap_or_else(|| format!("https://{}", TARGET_HOST));
        let url = if request.target.starts_with("http://") || request.target.starts_with("https://")
        {
            request.target.clone()
        } else {
            format!("{}{}", base.trim_end_matches('/'), request.target)
        };
        let method =
            reqwest::Method::from_bytes(request.method.as_bytes()).unwrap_or(reqwest::Method::GET);
        let mut builder = self.upstream.request(method, &url);
        for (name, value) in &request.headers {
            if is_forward_excluded_header(name) {
                continue;
            }
            if let (Ok(header_name), Ok(header_value)) = (
                reqwest::header::HeaderName::from_bytes(name.as_bytes()),
                reqwest::header::HeaderValue::from_str(value),
            ) {
                builder = builder.header(header_name, header_value);
            }
        }
        if !request.body.is_empty() {
            builder = builder.body(request.body.clone());
        }

        let send_fut = builder.send();
        let response = tokio::select! {
            _ = self.token.cancelled() => return Err(AppError::cancelled()),
            result = send_fut => result?,
        };
        let status = response.status();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                value
                    .to_str()
                    .ok()
                    .map(|v| (name.to_string(), v.to_string()))
            })
            .collect();
        let mut body: Vec<u8> = Vec::new();
        let mut response = response;
        while let Some(chunk) = response.chunk().await? {
            if body.len() + chunk.len() > MAX_RESPONSE_BODY {
                return Err(AppError::new(
                    ErrorCode::Internal,
                    "上游响应过大，已中止转发",
                ));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(ForwardedResponse {
            status: status.as_u16(),
            reason: status.canonical_reason().unwrap_or("").to_string(),
            headers,
            body,
        })
    }
}

// ring 提供者无后量子密钥交换组，但本地代理的客户端只需经典 ECDHE，足够用。
#[allow(deprecated)]
fn server_config(cert_der: Vec<u8>, key_der: Vec<u8>) -> AppResult<Arc<rustls::ServerConfig>> {
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| AppError::new(ErrorCode::Internal, format!("TLS 协议版本失败：{}", e)))?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(cert_der)],
            PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key_der)),
        )
        .map_err(|e| AppError::new(ErrorCode::Internal, format!("TLS 服务配置失败：{}", e)))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// 读到双 CRLF 为止；返回 (头部字节, 头后多余字节)。
async fn read_head<S>(stream: &mut S, max: usize) -> AppResult<Option<(Vec<u8>, Vec<u8>)>>
where
    S: tokio::io::AsyncRead + Unpin,
{
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(pos) = find_double_crlf(&buf) {
            let (head, rest) = buf.split_at(pos + 4);
            return Ok(Some((head.to_vec(), rest.to_vec())));
        }
        if buf.len() > max {
            return Ok(None);
        }
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn find_double_crlf(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

#[derive(Debug, Clone)]
pub struct ParsedRequest {
    pub method: String,
    pub target: String,
    pub version: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub fn parse_request_head(head: &[u8]) -> Option<ParsedRequest> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.lines();
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let version = parts.next().unwrap_or("HTTP/1.1").to_string();
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    Some(ParsedRequest {
        method,
        target,
        version,
        headers,
        body: Vec::new(),
    })
}

pub fn parse_authority(authority: &str) -> Option<(String, u16)> {
    let authority = authority.trim();
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, port) = rest.split_once("]:")?;
        return Some((host.to_string(), port.parse().ok()?));
    }
    let (host, port) = authority.rsplit_once(':')?;
    Some((host.to_string(), port.parse().ok()?))
}

/// 从请求头中提取第一个 JSESSIONID 值。
pub fn extract_jsessionid(request: &ParsedRequest) -> Option<String> {
    for (name, value) in &request.headers {
        if !name.eq_ignore_ascii_case("cookie") {
            continue;
        }
        for part in value.split(';') {
            let part = part.trim();
            if let Some(rest) = part.strip_prefix("JSESSIONID=") {
                let value = rest.trim();
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

fn is_forward_excluded_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host" | "content-length" | "connection" | "proxy-connection"
    )
}

pub struct ForwardedResponse {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

fn render_response(response: &ForwardedResponse) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {} {}\r\n",
        response.status,
        if response.reason.is_empty() {
            "OK"
        } else {
            &response.reason
        }
    )
    .into_bytes();
    out.extend_from_slice(format!("Content-Length: {}\r\n", response.body.len()).as_bytes());
    for (name, value) in &response.headers {
        let lower = name.to_ascii_lowercase();
        if lower == "content-length" || lower == "transfer-encoding" || lower == "connection" {
            continue;
        }
        out.extend_from_slice(format!("{}: {}\r\n", name, value).as_bytes());
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(&response.body);
    out
}

struct BufferedConn<'a, S> {
    stream: &'a mut S,
    buf: Vec<u8>,
}

impl<'a, S> BufferedConn<'a, S>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    async fn fill(&mut self) -> AppResult<bool> {
        let mut chunk = [0u8; 8192];
        let n = self.stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(false);
        }
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(true)
    }

    async fn read_request(&mut self) -> AppResult<Option<ParsedRequest>> {
        let head = loop {
            if let Some(pos) = find_double_crlf(&self.buf) {
                let (head, rest) = self.buf.split_at(pos + 4);
                let rest = rest.to_vec();
                let head = head.to_vec();
                self.buf = rest;
                break head;
            }
            if self.buf.len() > MAX_HEAD_BYTES {
                return Ok(None);
            }
            if !self.fill().await? {
                return Ok(None);
            }
        };
        let Some(mut request) = parse_request_head(&head) else {
            return Ok(None);
        };
        if request.headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("transfer-encoding") && v.to_lowercase().contains("chunked")
        }) {
            return Err(AppError::new(ErrorCode::Internal, "不支持分块传输请求"));
        }
        let content_length: usize = request
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.trim().parse().ok())
            .unwrap_or(0);
        if content_length > MAX_REQUEST_BODY {
            return Err(AppError::new(ErrorCode::Internal, "请求体过大，已中止"));
        }
        while self.buf.len() < content_length {
            if !self.fill().await? {
                break;
            }
        }
        let take = content_length.min(self.buf.len());
        request.body = self.buf.drain(..take).collect();
        Ok(Some(request))
    }
}

/// 读方向先吐出已缓冲字节（头之后多读的部分），写方向直通内层流。
struct PrefixedStream<S> {
    prefix: std::io::Cursor<Vec<u8>>,
    inner: S,
}

impl<S> PrefixedStream<S> {
    fn new(inner: S, prefix: Vec<u8>) -> Self {
        Self {
            prefix: std::io::Cursor::new(prefix),
            inner,
        }
    }
}

impl<S> tokio::io::AsyncRead for PrefixedStream<S>
where
    S: tokio::io::AsyncRead + Unpin,
{
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        if self.prefix.position() < self.prefix.get_ref().len() as u64 {
            return std::pin::Pin::new(&mut self.prefix).poll_read(cx, buf);
        }
        std::pin::Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S> tokio::io::AsyncWrite for PrefixedStream<S>
where
    S: tokio::io::AsyncWrite + Unpin,
{
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// 选择一个空闲端口（先绑定再释放，存在极小竞态窗口，本地代理可接受）。
pub async fn pick_port() -> AppResult<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_connect_authority() {
        assert_eq!(
            parse_authority("pass.qlit.edu.cn:443"),
            Some(("pass.qlit.edu.cn".to_string(), 443))
        );
        assert_eq!(
            parse_authority("[::1]:8080"),
            Some(("::1".to_string(), 8080))
        );
        assert_eq!(parse_authority("nocolon"), None);
    }

    #[test]
    fn extracts_jsessionid_from_cookie_headers() {
        let request = ParsedRequest {
            method: "GET".into(),
            target: "/student/mobile/sso_pt_yangchengjy/index.jsp".into(),
            version: "HTTP/1.1".into(),
            headers: vec![
                ("Host".into(), "pass.qlit.edu.cn".into()),
                (
                    "Cookie".into(),
                    "HHMM=18; JSESSIONID=ABC123.tomcat1; other=1".into(),
                ),
            ],
            body: vec![],
        };
        assert_eq!(
            extract_jsessionid(&request).as_deref(),
            Some("ABC123.tomcat1")
        );
    }

    #[test]
    fn renders_response_with_corrected_length() {
        let response = ForwardedResponse {
            status: 200,
            reason: "OK".into(),
            headers: vec![
                ("Content-Type".into(), "text/html".into()),
                ("Transfer-Encoding".into(), "chunked".into()),
                ("Content-Length".into(), "999".into()),
            ],
            body: b"hello".to_vec(),
        };
        let rendered = render_response(&response);
        let text = String::from_utf8_lossy(&rendered);
        assert!(text.contains("HTTP/1.1 200 OK\r\n"));
        assert!(text.contains("Content-Length: 5\r\n"));
        assert!(!text.contains("chunked"));
        assert!(text.ends_with("hello"));
    }

    fn upstream_name(host: &str) -> rustls::pki_types::ServerName<'static> {
        rustls::pki_types::ServerName::try_from(host.to_string()).expect("server name")
    }

    #[tokio::test]
    async fn mitm_tunnel_captures_cookie_and_forwards() {
        // 上游（明文 mock）：回显收到的 Cookie 是否存在。
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = upstream_listener.accept().await {
                let mut buf = vec![0u8; 16384];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let mark = if text.contains("JSESSIONID=test-cookie-123") {
                    "saw-cookie"
                } else {
                    "no-cookie"
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{}",
                    mark.len(),
                    mark
                );
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });

        let dir = std::env::temp_dir().join(format!("qlit-mitm-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ca = crate::auth::capture::load_or_generate(&dir).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_port = listener.local_addr().unwrap().port();
        let token = CancellationToken::new();
        let (tx, rx) = oneshot::channel::<String>();
        let proxy = Arc::new(
            MitmProxy::new(
                ca.issuer.clone(),
                tx,
                token.clone(),
                Some(format!("http://127.0.0.1:{}", upstream_port)),
            )
            .unwrap()
            .with_validator(Arc::new(|_cookie: String| {
                Box::pin(async move { Ok((true, "有效".to_string())) })
            })),
        );
        let server = tokio::spawn(async move { proxy.serve(listener).await });

        // 客户端：经代理解密后发请求，CA 为我们的测试 CA。
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from(ca.cert_der.clone()))
            .expect("add ca");
        #[allow(deprecated)]
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let mut client_config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("protocol versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        client_config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let connector = tokio_rustls::TlsConnector::from(Arc::new(client_config));

        let mut plain = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        plain
            .write_all(
                b"CONNECT pass.qlit.edu.cn:443 HTTP/1.1\r\nHost: pass.qlit.edu.cn:443\r\n\r\n",
            )
            .await
            .unwrap();
        // 逐字节读到双 CRLF，避免多读走 TLS 握手字节。
        let mut resp: Vec<u8> = Vec::new();
        while !resp.ends_with(b"\r\n\r\n") {
            let mut b = [0u8; 1];
            plain.read_exact(&mut b).await.unwrap();
            resp.push(b[0]);
        }
        assert!(
            String::from_utf8_lossy(&resp).contains("200"),
            "CONNECT 应成功"
        );

        let mut tls = connector
            .connect(upstream_name(TARGET_HOST), plain)
            .await
            .unwrap();
        tls.write_all(
            b"GET /student/mobile/sso_pt_yangchengjy/index.jsp HTTP/1.1\r\nHost: pass.qlit.edu.cn\r\nCookie: JSESSIONID=test-cookie-123\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
        let mut body = String::new();
        loop {
            let mut chunk = [0u8; 4096];
            match tls.read(&mut chunk).await {
                Ok(0) => break,
                Ok(n) => body.push_str(&String::from_utf8_lossy(&chunk[..n])),
                Err(_) => break,
            }
        }
        assert!(
            body.contains("saw-cookie"),
            "上游应收到转发的 Cookie，实际：{body}"
        );

        let captured = tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .expect("捕获超时")
            .expect("捕获通道");
        assert_eq!(captured, "test-cookie-123");

        token.cancel();
        let _ = server.await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
