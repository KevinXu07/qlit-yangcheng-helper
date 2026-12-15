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
    /// 用户原先的系统代理（链式转发用），如 http://127.0.0.1:10808。
    chain_proxy: Option<String>,
    upstream: reqwest::Client,
    leaf_cache: Arc<TokioMutex<HashMap<String, LeafPair>>>,
    seen_hosts: Arc<StdMutex<std::collections::HashSet<String>>>,
    decrypted_log_count: Arc<std::sync::atomic::AtomicU32>,
}

impl MitmProxy {
    pub fn new(
        issuer: Arc<Issuer<'static, KeyPair>>,
        captured: oneshot::Sender<String>,
        token: CancellationToken,
        upstream_base: Option<String>,
        chain_proxy: Option<String>,
    ) -> AppResult<Self> {
        let mut builder = reqwest::Client::builder()
            .use_rustls_tls()
            // MITM 必须原样透传 3xx：跟随意重定向会吞掉登录跳转，页面直接卡死。
            .redirect(reqwest::redirect::Policy::none())
            // 不设总超时：流式响应可能长于 30 秒，由空闲超时与取消令牌控制。
            .connect_timeout(Duration::from_secs(10));
        match &chain_proxy {
            Some(url) => {
                // 链回用户原先的系统代理（例如本机 10808），否则直连会被防火墙拦。
                let proxy = reqwest::Proxy::all(url.as_str()).map_err(|e| {
                    AppError::new(ErrorCode::Internal, format!("原系统代理不可用：{}", e))
                })?;
                builder = builder.proxy(proxy);
            }
            None => {
                builder = builder.no_proxy();
            }
        }
        let upstream = builder.build()?;
        Ok(Self {
            issuer,
            captured: Arc::new(StdMutex::new(Some(captured))),
            validate: Arc::new(|cookie: String| {
                Box::pin(async move { check_session(&cookie).await })
            }),
            token,
            upstream_base,
            chain_proxy,
            upstream,
            leaf_cache: Arc::new(TokioMutex::new(HashMap::new())),
            seen_hosts: Default::default(),
            decrypted_log_count: Arc::new(std::sync::atomic::AtomicU32::new(0)),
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
            // 明文 HTTP：系统代理覆盖所有协议，非 CONNECT 请求也要转发（原为 501，整页 http 资源会断）。
            return self.handle_plain_http(stream, leftover, &request).await;
        }
        let Some((host, port)) = parse_authority(&request.target) else {
            let _ = stream
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                .await;
            return Ok(());
        };

        {
            let mut seen = self.seen_hosts.lock();
            if seen.insert(host.clone()) {
                tracing::info!(target: "capture", "收到 CONNECT {}:{}", host, port);
            }
        }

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
            Ok(Err(err)) => {
                tracing::warn!(target: "capture", "qlit TLS 握手失败：{}", err);
                return Ok(());
            }
            Err(_) => {
                tracing::warn!(target: "capture", "qlit TLS 握手超时");
                return Ok(());
            }
        };
        let negotiated_h2 = tls
            .get_ref()
            .1
            .alpn_protocol()
            .map(|alpn| alpn == b"h2")
            .unwrap_or(false);
        if negotiated_h2 {
            // h2 连接由 Connection 自己管理关闭（含 GOAWAY）。
            self.clone().handle_h2(tls).await
        } else {
            let result = self.handle_tls_requests(&mut tls).await;
            // 优雅关闭：发出 close_notify，避免客户端把正常结束当成截断错误。
            let _ = tls.shutdown().await;
            result
        }
    }

    async fn passthrough(
        &self,
        mut client: TcpStream,
        leftover: Vec<u8>,
        host: &str,
        port: u16,
    ) -> AppResult<()> {
        {
            let mut seen = self.seen_hosts.lock();
            if seen.insert(host.to_string()) {
                tracing::info!(target: "capture", "直通连接 {}:{}", host, port);
            }
        }
        // 有原代理时先链到原代理再 CONNECT（用户网络可能只能通过它出网），否则直连。
        let chain = self.chain_proxy.as_deref().and_then(parse_proxy_endpoint);
        let mut upstream = match chain {
            Some((chain_host, chain_port)) => {
                let mut stream = match tokio::time::timeout(
                    Duration::from_secs(10),
                    TcpStream::connect((chain_host.as_str(), chain_port)),
                )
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
                let request = format!(
                    "CONNECT {}:{} HTTP/1.1\r\nHost: {}:{}\r\n\r\n",
                    host, port, host, port
                );
                if stream.write_all(request.as_bytes()).await.is_err() {
                    return Ok(());
                }
                match read_head(&mut stream, MAX_HEAD_BYTES).await {
                    Ok(Some((head, rest))) => {
                        let text = String::from_utf8_lossy(&head);
                        if !text.contains(" 200") {
                            let _ = client
                                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                                .await;
                            return Ok(());
                        }
                        if !rest.is_empty() {
                            client.write_all(&rest).await?;
                        }
                    }
                    _ => return Ok(()),
                }
                stream
            }
            None => match tokio::time::timeout(
                Duration::from_secs(10),
                TcpStream::connect((host, port)),
            )
            .await
            {
                Ok(Ok(stream)) => stream,
                _ => {
                    let _ = client
                        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                        .await;
                    return Ok(());
                }
            },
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

    /// 明文 HTTP 转发：解析绝对 URI（或 Host 头定目标），链式/直连上游，
    /// 重写请求行为 origin-form 后转发头与体，再双向中继响应。
    /// 目标为 pass.qlit.edu.cn 时同时尝试捕获 Cookie（与 TLS 路径同一校验）。
    async fn handle_plain_http(
        &self,
        mut client: TcpStream,
        leftover: Vec<u8>,
        request: &ParsedRequest,
    ) -> AppResult<()> {
        let Some((host, port, path)) = parse_plain_target(request) else {
            let _ = client
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                .await;
            return Ok(());
        };

        if host == TARGET_HOST {
            if let Some(candidate) = extract_jsessionid(request) {
                self.maybe_signal_candidate(candidate).await;
            }
        }

        let mut upstream = match self.connect_plain_upstream(&host, port).await {
            Some(stream) => stream,
            None => {
                let _ = client
                    .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                    .await;
                return Ok(());
            }
        };

        // 读请求体（leftover 是头之后已读入的字节）；100-continue 需先回 100。
        let mut prefixed = PrefixedStream::new(client, leftover);
        let body = {
            let expects_continue = request.headers.iter().any(|(k, v)| {
                k.eq_ignore_ascii_case("expect") && v.to_lowercase().contains("100-continue")
            });
            if expects_continue {
                use tokio::io::AsyncWriteExt;
                let _ = prefixed.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await;
                let _ = prefixed.flush().await;
            }
            let mut conn = BufferedConn {
                stream: &mut prefixed,
                buf: Vec::new(),
            };
            match tokio::time::timeout(REQUEST_TIMEOUT, conn.read_body(request)).await {
                Ok(Ok(body)) => body,
                _ => return Ok(()),
            }
        };

        // 重写请求行与头：去掉 Proxy-*、逐跳头与 Expect（100 已由我们回复、体已就绪），
        // 其余原样；体已缓冲，按定长发送。
        let mut head_out = format!("{} {} HTTP/1.1\r\n", request.method, path);
        for (name, value) in &request.headers {
            let lower = name.to_ascii_lowercase();
            if lower.starts_with("proxy-")
                || matches!(
                    lower.as_str(),
                    "connection" | "content-length" | "transfer-encoding" | "host" | "expect"
                )
            {
                continue;
            }
            head_out.push_str(&format!("{}: {}\r\n", name, value));
        }
        head_out.push_str(&format!("Host: {}\r\n", format_authority(&host, port)));
        head_out.push_str(&format!("Content-Length: {}\r\n", body.len()));
        // 每连接只处理一个请求：上游按 Connection: close 在响应后关连接，
        // 我们随之关客户端连接，浏览器自行对下一个请求重开代理连接。
        // （不能双向中继到 EOF：浏览器会跨域名复用这条代理连接，
        //   后续绝对 URI 请求会被原样发给第一个请求的上游、且不再抓 Cookie。）
        head_out.push_str("Connection: close\r\n");
        head_out.push_str("\r\n");

        if upstream.write_all(head_out.as_bytes()).await.is_err() {
            return Ok(());
        }
        if upstream.write_all(&body).await.is_err() {
            return Ok(());
        }
        let _ = upstream.flush().await;

        // 响应头改写：把上游回的 Connection（含 keep-alive）统一成 close——
        // 本连接发完这一个响应就关，头里若仍写 keep-alive，浏览器会误以为可复用。
        // 只改写头部区，体原样透传；读取上限为 MAX_HEAD_BYTES，超限则原样直通。
        match tokio::time::timeout(
            REQUEST_TIMEOUT,
            read_head_rewrite_connection_close(&mut upstream),
        )
        .await
        {
            // 返回 (改写后的响应头, 已读入的体首部残余)，按序写给客户端后继续透传剩余体。
            Ok(Some((head, rest))) => {
                if prefixed.inner.write_all(&head).await.is_err() {
                    return Ok(());
                }
                if prefixed.inner.write_all(&rest).await.is_err() {
                    return Ok(());
                }
            }
            Ok(None) => return Ok(()),
            Err(_) => return Ok(()),
        }

        tokio::select! {
            _ = self.token.cancelled() => {}
            _ = tokio::io::copy(&mut upstream, &mut prefixed.inner) => {}
        }
        Ok(())
    }

    /// 明文上游连接：有链式代理时先 CONNECT 到原代理，再直发 origin-form 请求。
    async fn connect_plain_upstream(&self, host: &str, port: u16) -> Option<BoxStream> {
        // 与 TLS 转发相同的上游覆写（仅测试注入 upstream_base 时生效，生产恒 None）：
        // 目标为 QLIT 域名时改连覆写地址，避免测试连到真实域名。
        if host == TARGET_HOST {
            if let Some(base) = &self.upstream_base {
                if let Some((up_host, up_port)) = parse_proxy_endpoint(base) {
                    let stream = tokio::time::timeout(
                        Duration::from_secs(10),
                        TcpStream::connect((up_host.as_str(), up_port)),
                    )
                    .await
                    .ok()?
                    .ok()?;
                    return Some(Box::pin(stream));
                }
            }
        }
        let chain = self.chain_proxy.as_deref().and_then(parse_proxy_endpoint);
        match chain {
            Some((chain_host, chain_port)) => {
                let mut stream = tokio::time::timeout(
                    Duration::from_secs(10),
                    TcpStream::connect((chain_host.as_str(), chain_port)),
                )
                .await
                .ok()?
                .ok()?;
                let req = format!(
                    "CONNECT {}:{} HTTP/1.1\r\nHost: {}:{}\r\n\r\n",
                    host, port, host, port
                );
                stream.write_all(req.as_bytes()).await.ok()?;
                let (head, rest) = read_head(&mut stream, MAX_HEAD_BYTES).await.ok()??;
                let text = String::from_utf8_lossy(&head);
                if !text.contains(" 200") {
                    return None;
                }
                Some(Box::pin(PrefixedStream::new(stream, rest)))
            }
            None => {
                let stream =
                    tokio::time::timeout(Duration::from_secs(10), TcpStream::connect((host, port)))
                        .await
                        .ok()?
                        .ok()?;
                Some(Box::pin(stream))
            }
        }
    }

    async fn leaf_for(&self, host: &str) -> AppResult<LeafPair> {
        if let Some(pair) = self.leaf_cache.lock().await.get(host) {
            return Ok(pair.clone());
        }
        let mut params = CertificateParams::new(vec![host.to_string()]).map_err(|e| {
            AppError::new(ErrorCode::Internal, format!("生成叶证书参数失败：{}", e))
        })?;
        params.use_authority_key_identifier_extension = true;
        let now = time::OffsetDateTime::now_utc();
        params.not_before = now.checked_sub(time::Duration::days(1)).unwrap_or(now);
        params.not_after = now.checked_add(time::Duration::days(825)).unwrap_or(now);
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

    /// 流式回写上游响应：HTTP/1.1 用 chunked 边收边发，长响应/流式不再整包缓冲；
    /// HTTP/1.0 与无体状态码走定长缓冲。
    async fn write_response<S>(
        &self,
        conn: &mut BufferedConn<'_, S>,
        request: &ParsedRequest,
        mut start: ResponseStart,
    ) -> AppResult<()>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        let no_body = request.method.eq_ignore_ascii_case("HEAD")
            || start.status == 204
            || start.status == 304
            || (100..200).contains(&start.status);
        let use_chunked = !no_body && !request.version.eq_ignore_ascii_case("HTTP/1.0");

        conn.stream
            .write_all(&response_head(&start, use_chunked))
            .await?;

        if no_body {
            let _ = conn.stream.flush().await;
            return Ok(());
        }

        if use_chunked {
            // 终止块只写一次：正常结束写 0 块；上游出错/取消则直接关写侧，
            // 让客户端看到截断而不是伪装成完整响应。
            let mut terminated = false;
            'chunks: loop {
                let next = tokio::select! {
                    _ = self.token.cancelled() => break 'chunks,
                    chunk = start.response.chunk() => chunk,
                };
                match next {
                    Ok(Some(data)) if !data.is_empty() => {
                        conn.stream
                            .write_all(format!("{:x}\r\n", data.len()).as_bytes())
                            .await?;
                        conn.stream.write_all(&data).await?;
                        conn.stream.write_all(b"\r\n").await?;
                        conn.stream.flush().await?;
                    }
                    Ok(Some(_)) => continue,
                    Ok(None) => {
                        conn.stream.write_all(b"0\r\n\r\n").await?;
                        terminated = true;
                        break 'chunks;
                    }
                    Err(_) => break 'chunks,
                }
            }
            if !terminated {
                use tokio::io::AsyncWriteExt;
                let _ = conn.stream.flush().await;
                let _ = conn.stream.shutdown().await;
                return Ok(());
            }
        } else {
            let mut body: Vec<u8> = Vec::new();
            while let Some(data) = start.response.chunk().await? {
                if body.len() + data.len() > MAX_RESPONSE_BODY {
                    return Err(AppError::new(
                        ErrorCode::Internal,
                        "上游响应过大，已中止转发",
                    ));
                }
                body.extend_from_slice(&data);
            }
            let rendered = render_response(&ForwardedResponse {
                status: start.status,
                reason: start.reason.clone(),
                headers: start.headers.clone(),
                body,
            });
            // response_head 已写过一次定长头，这里直接写体（render_response 含头会重复）。
            // 因此 1.0 路径改为只写体：截取第二个 CRLF 之后的部分。
            let split = find_double_crlf(&rendered).map(|pos| pos + 4).unwrap_or(0);
            conn.stream
                .write_all(&rendered[split.min(rendered.len())..])
                .await?;
        }
        conn.stream.flush().await?;
        Ok(())
    }

    /// 校验候选凭据并在通过时结束本次抓取（HTTP/1.1 与 HTTP/2 共用）。
    async fn maybe_signal_candidate(&self, cookie: String) {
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

    /// HTTP/2 解密处理：按流读取请求，转发上游后以 h2 帧回写。
    async fn handle_h2<S>(self: Arc<Self>, stream: S) -> AppResult<()>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let mut conn = match h2::server::handshake(stream).await {
            Ok(conn) => conn,
            Err(_) => return Ok(()),
        };
        loop {
            tokio::select! {
                _ = self.token.cancelled() => break,
                next = conn.accept() => {
                    let Some(Ok((request, respond))) = next else {
                        break;
                    };
                    let proxy = self.clone();
                    tokio::spawn(async move {
                        proxy.handle_h2_stream(request, respond).await;
                    });
                }
            }
        }
        Ok(())
    }

    async fn handle_h2_stream(
        &self,
        request: http::Request<h2::RecvStream>,
        mut respond: h2::server::SendResponse<bytes::Bytes>,
    ) {
        let (parts, mut body_stream) = request.into_parts();
        let method = parts.method.as_str().to_string();
        let target = parts
            .uri
            .path_and_query()
            .map(|pq| pq.as_str().to_string())
            .unwrap_or_else(|| "/".to_string());
        let headers: Vec<(String, String)> = parts
            .headers
            .iter()
            .filter_map(|(name, value)| {
                value
                    .to_str()
                    .ok()
                    .map(|v| (name.as_str().to_string(), v.to_string()))
            })
            .collect();
        let mut body: Vec<u8> = Vec::new();
        let mut body_ok = true;
        while let Some(frame) = body_stream.data().await {
            match frame {
                Ok(chunk) => {
                    if body.len() + chunk.len() > MAX_REQUEST_BODY {
                        body_ok = false;
                        break;
                    }
                    body.extend_from_slice(&chunk);
                    // 归还流控窗口，否则同一连接累计上传约 64KiB 后卡死。
                    let _ = body_stream.flow_control().release_capacity(chunk.len());
                }
                Err(_) => {
                    body_ok = false;
                    break;
                }
            }
        }
        if !body_ok {
            let _ = respond.send_response(
                http::Response::builder()
                    .status(413)
                    .body(())
                    .unwrap_or_else(|_| http::Response::new(())),
                true,
            );
            return;
        }
        let parsed = ParsedRequest {
            method: method.clone(),
            target: target.clone(),
            version: "HTTP/2.0".to_string(),
            headers: headers.clone(),
            body,
        };
        let candidate = extract_jsessionid(&parsed);
        {
            use std::sync::atomic::Ordering;
            if self.decrypted_log_count.fetch_add(1, Ordering::Relaxed) < 25 {
                let path_only = target.split('?').next().unwrap_or("");
                tracing::info!(
                    target: "capture",
                    "解密请求(h2) {} {} cookie={}",
                    method,
                    path_only,
                    if candidate.is_some() { "有" } else { "无" }
                );
            }
        }

        match self.forward_start(&parsed).await {
            Ok(mut start) => {
                // h2 响应体缓冲后一次写出（上游仍是普通 HTTPS 请求）。
                let mut resp_body: Vec<u8> = Vec::new();
                let mut stream_err = false;
                if !method.eq_ignore_ascii_case("HEAD") {
                    loop {
                        match start.response.chunk().await {
                            Ok(Some(chunk)) => {
                                if resp_body.len() + chunk.len() > MAX_RESPONSE_BODY {
                                    stream_err = true;
                                    break;
                                }
                                resp_body.extend_from_slice(&chunk);
                            }
                            Ok(None) => break,
                            Err(_) => {
                                stream_err = true;
                                break;
                            }
                        }
                    }
                }
                if stream_err {
                    let _ = respond.send_response(
                        http::Response::builder()
                            .status(502)
                            .body(())
                            .unwrap_or_else(|_| http::Response::new(())),
                        true,
                    );
                    return;
                }
                let mut builder = http::Response::builder().status(start.status);
                // h2 禁止连接级头部（含 Connection 字段列出的头）；
                // 漏过滤时 send_response 失败且错误被吞，客户端只收到被重置的流。
                let mut conn_tokens: Vec<String> = Vec::new();
                for (name, value) in &start.headers {
                    if name.eq_ignore_ascii_case("connection") {
                        conn_tokens.extend(
                            value
                                .split(',')
                                .map(|t| t.trim().to_ascii_lowercase())
                                .filter(|t| !t.is_empty()),
                        );
                    }
                }
                for (name, value) in &start.headers {
                    let lower = name.to_ascii_lowercase();
                    if conn_tokens.iter().any(|t| t == &lower)
                        || matches!(
                            lower.as_str(),
                            "content-length"
                                | "transfer-encoding"
                                | "connection"
                                | "keep-alive"
                                | "proxy-connection"
                                | "proxy-authenticate"
                                | "proxy-authorization"
                                | "upgrade"
                                | "te"
                                | "trailer"
                        )
                    {
                        continue;
                    }
                    builder = builder.header(name.as_str(), value.as_str());
                }
                let response = builder.body(()).unwrap_or_else(|_| http::Response::new(()));
                let end = resp_body.is_empty();
                if let Ok(mut send_stream) = respond.send_response(response, end) {
                    if !end {
                        let _ = send_stream.send_data(bytes::Bytes::from(resp_body), true);
                    }
                }
            }
            Err(err) => {
                let path_only = target.split('?').next().unwrap_or("");
                tracing::warn!(
                    target: "capture",
                    "转发失败(h2) {} {}：{}",
                    method,
                    path_only,
                    err.message
                );
                let _ = respond.send_response(
                    http::Response::builder()
                        .status(502)
                        .body(())
                        .unwrap_or_else(|_| http::Response::new(())),
                    true,
                );
            }
        }

        if let Some(cookie) = candidate {
            self.maybe_signal_candidate(cookie).await;
        }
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
            {
                use std::sync::atomic::Ordering;
                if self.decrypted_log_count.fetch_add(1, Ordering::Relaxed) < 25 {
                    let path_only = request.target.split('?').next().unwrap_or("");
                    tracing::info!(
                        target: "capture",
                        "解密请求 {} {} cookie={}",
                        request.method,
                        path_only,
                        if candidate.is_some() { "有" } else { "无" }
                    );
                }
            }

            let forwarded = self.forward_start(&request).await;
            match forwarded {
                Ok(start) => {
                    if self
                        .write_response(&mut conn, &request, start)
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(err) => {
                    let path_only = request.target.split('?').next().unwrap_or("");
                    tracing::warn!(
                        target: "capture",
                        "转发失败 {} {}：{}",
                        request.method,
                        path_only,
                        err.message
                    );
                    let _ = conn
                        .stream
                        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    break;
                }
            }

            if let Some(cookie) = candidate {
                self.maybe_signal_candidate(cookie).await;
            }
            if close_after {
                break;
            }
        }
        Ok(())
    }

    async fn forward_start(&self, request: &ParsedRequest) -> AppResult<ResponseStart> {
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
        Ok(ResponseStart {
            status: status.as_u16(),
            reason: status.canonical_reason().unwrap_or("").to_string(),
            headers,
            response,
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
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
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

/// 按字节改写响应头：丢弃原 Connection 行（大小写不敏感），追加 Connection: close。
/// 按字节处理避免非 UTF-8 头值（如 GBK 文件名）被有损转换改坏；其余行原样保留。
fn rewrite_connection_close_head(head: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(head.len() + 24);
    for line in head.split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        let is_connection = match line.iter().position(|b| *b == b':') {
            Some(colon) => {
                let name = &line[..colon];
                let name = name
                    .split(|b| b.is_ascii_whitespace())
                    .next()
                    .unwrap_or(name);
                name.eq_ignore_ascii_case(b"connection")
            }
            None => false,
        };
        if is_connection {
            continue;
        }
        out.extend_from_slice(line);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"Connection: close\r\n\r\n");
    out
}

/// 读响应头并改写 Connection 为 close，返回 (头, 头后已读入的残余字节)。
/// 读满上限仍未见头尾时原样透传已读字节（不改写、不丢弃）；无任何字节返回 None。
async fn read_head_rewrite_connection_close<S>(stream: &mut S) -> Option<(Vec<u8>, Vec<u8>)>
where
    S: tokio::io::AsyncRead + Unpin,
{
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(pos) = find_double_crlf(&buf) {
            let (head, rest) = buf.split_at(pos + 4);
            return Some((rewrite_connection_close_head(head), rest.to_vec()));
        }
        if buf.len() > MAX_HEAD_BYTES {
            return Some((buf, Vec::new()));
        }
        match stream.read(&mut chunk).await {
            Ok(0) => {
                return if buf.is_empty() {
                    None
                } else {
                    Some((buf, Vec::new()))
                }
            }
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => {
                return if buf.is_empty() {
                    None
                } else {
                    Some((buf, Vec::new()))
                }
            }
        }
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

/// 明文 HTTP 上游流（直连 TcpStream 或链式 CONNECT 后的 PrefixedStream）。
trait ReadWriteStream: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T> ReadWriteStream for T where T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
type BoxStream = std::pin::Pin<Box<dyn ReadWriteStream>>;

/// 解析明文请求的目标：绝对 URI（http://host/path）或 origin-form + Host 头。
/// 返回 (host, port, origin-form 路径)。
pub fn parse_plain_target(request: &ParsedRequest) -> Option<(String, u16, String)> {
    let target = request.target.trim();
    if target.to_ascii_lowercase().starts_with("http://")
        || target.to_ascii_lowercase().starts_with("https://")
    {
        let url = url::Url::parse(target).ok()?;
        let host = url.host_str()?.to_string();
        let default_port = if url.scheme() == "https" { 443 } else { 80 };
        let port = url.port().unwrap_or(default_port);
        let mut path = url.path().to_string();
        if path.is_empty() {
            path = "/".to_string();
        }
        if let Some(query) = url.query() {
            path.push('?');
            path.push_str(query);
        }
        return Some((host, port, path));
    }
    // origin-form：目标取 Host 头。
    let host_header = request
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("host"))
        .map(|(_, v)| v.trim().to_string())?;
    let (host, port) = if host_header.starts_with('[') {
        parse_authority(&host_header).unwrap_or_else(|| {
            (
                host_header
                    .trim_matches(|c| c == '[' || c == ']')
                    .to_string(),
                80,
            )
        })
    } else {
        match host_header.rsplit_once(':') {
            Some((h, p)) if p.parse::<u16>().is_ok() => (h.to_string(), p.parse().unwrap_or(80)),
            _ => (host_header, 80),
        }
    };
    if host.is_empty() {
        return None;
    }
    Some((host, port, target.to_string()))
}

fn format_authority(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{}]:{}", host, port)
    } else {
        format!("{}:{}", host, port)
    }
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
    // expect：代理已替客户端回过 100 且体已就绪，转发给上游会多出一个 100 中间响应。
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host" | "content-length" | "connection" | "proxy-connection" | "expect"
    )
}

pub struct ResponseStart {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub response: reqwest::Response,
}

pub struct ForwardedResponse {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// 把上游响应头写给下游（不含按长度/分块的编码头）。
fn response_head(start: &ResponseStart, chunked: bool) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {} {}\r\n",
        start.status,
        if start.reason.is_empty() {
            "OK"
        } else {
            &start.reason
        }
    )
    .into_bytes();
    if chunked {
        out.extend_from_slice(b"Transfer-Encoding: chunked\r\n");
    }
    for (name, value) in &start.headers {
        let lower = name.to_ascii_lowercase();
        if lower == "content-length" || lower == "transfer-encoding" || lower == "connection" {
            continue;
        }
        out.extend_from_slice(format!("{}: {}\r\n", name, value).as_bytes());
    }
    if !chunked {
        let length = start
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .map(|(_, value)| value.trim().to_string())
            .unwrap_or_else(|| "0".to_string());
        out.extend_from_slice(format!("Content-Length: {}\r\n", length).as_bytes());
    }
    out.extend_from_slice(b"\r\n");
    out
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

    async fn read_line(&mut self) -> AppResult<Option<Vec<u8>>> {
        loop {
            if let Some(pos) = self.buf.windows(2).position(|w| w == b"\r\n") {
                let line = self.buf[..pos].to_vec();
                self.buf.drain(..pos + 2);
                return Ok(Some(line));
            }
            if self.buf.len() > MAX_HEAD_BYTES {
                return Ok(None);
            }
            if !self.fill().await? {
                return Ok(None);
            }
        }
    }

    async fn read_exact_into(&mut self, out: &mut Vec<u8>, count: usize) -> AppResult<()> {
        while out.len() < count {
            if !self.buf.is_empty() {
                let take = (count - out.len()).min(self.buf.len());
                out.extend_from_slice(&self.buf[..take]);
                self.buf.drain(..take);
                continue;
            }
            if !self.fill().await? {
                break;
            }
        }
        Ok(())
    }

    async fn read_chunked_body(&mut self) -> AppResult<Vec<u8>> {
        let mut body: Vec<u8> = Vec::new();
        loop {
            let Some(line) = self.read_line().await? else {
                break;
            };
            let size_text = String::from_utf8_lossy(&line);
            let size_hex = size_text.split(';').next().unwrap_or("").trim();
            let Ok(size) = usize::from_str_radix(size_hex, 16) else {
                return Err(AppError::new(ErrorCode::Internal, "分块请求格式错误"));
            };
            if size == 0 {
                // 消费 trailer 行直到空行。
                loop {
                    match self.read_line().await? {
                        Some(line) if line.is_empty() => break,
                        Some(_) => continue,
                        None => break,
                    }
                }
                break;
            }
            if body.len() + size > MAX_REQUEST_BODY {
                return Err(AppError::new(ErrorCode::Internal, "请求体过大，已中止"));
            }
            let target_len = body.len() + size;
            self.read_exact_into(&mut body, target_len).await?;
            // 每块数据后跟 CRLF。
            let mut crlf: Vec<u8> = Vec::new();
            self.read_exact_into(&mut crlf, 2).await?;
        }
        Ok(body)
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

        // Expect: 100-continue 时先回 100，客户端才会发体；不回会互相等待超时。
        let expects_continue = request.headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("expect") && v.to_lowercase().contains("100-continue")
        });
        if expects_continue {
            self.stream
                .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
                .await?;
            self.stream.flush().await?;
        }

        request.body = self.read_body(&request).await?;
        Ok(Some(request))
    }

    /// 按请求头读出请求体（chunked 解码或定长，上限 MAX_REQUEST_BODY）。
    /// 供 HTTP/1.1 与明文 HTTP 转发共用；调用方负责先处理 100-continue。
    async fn read_body(&mut self, request: &ParsedRequest) -> AppResult<Vec<u8>> {
        let is_chunked = request.headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("transfer-encoding") && v.to_lowercase().contains("chunked")
        });
        if is_chunked {
            return self.read_chunked_body().await;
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
        Ok(self.buf.drain(..take).collect())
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

/// 从代理 URL 里取出 (host, port) 用于链式 CONNECT。
pub fn parse_proxy_endpoint(url: &str) -> Option<(String, u16)> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_string();
    let port = parsed.port_or_known_default()?;
    Some((host, port))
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

    #[tokio::test]
    async fn reads_chunked_request_body() {
        let (mut client, server) = tokio::io::duplex(16384);
        client
            .write_all(
                b"POST /submit HTTP/1.1\r\nHost: pass.qlit.edu.cn\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n",
            )
            .await
            .unwrap();
        let mut server = server;
        let mut conn = BufferedConn {
            stream: &mut server,
            buf: Vec::new(),
        };
        let request = conn.read_request().await.unwrap().expect("request");
        assert_eq!(request.method, "POST");
        assert_eq!(request.body, b"hello world");
    }

    #[tokio::test]
    async fn responds_100_continue_before_reading_body() {
        let (mut client, server) = tokio::io::duplex(16384);
        let mut server = server;
        let writer = tokio::spawn(async move {
            client
                .write_all(
                    b"POST /submit HTTP/1.1\r\nHost: pass.qlit.edu.cn\r\nContent-Length: 4\r\nExpect: 100-continue\r\n\r\n",
                )
                .await
                .unwrap();
            // 等 100 Continue 再发体（与真实客户端行为一致）。
            let mut buf = vec![0u8; 64];
            let mut got = Vec::new();
            while !got.ends_with(b"\r\n\r\n") {
                let n = client.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            assert!(String::from_utf8_lossy(&got).contains("100 Continue"));
            client.write_all(b"body").await.unwrap();
            client
        });
        let mut conn = BufferedConn {
            stream: &mut server,
            buf: Vec::new(),
        };
        let request = tokio::time::timeout(Duration::from_secs(5), conn.read_request())
            .await
            .expect("不应超时")
            .unwrap()
            .expect("request");
        assert_eq!(request.body, b"body");
        let _ = writer.await.unwrap();
    }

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
                None,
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

    #[tokio::test]
    async fn mitm_h2_tunnel_captures_cookie_and_forwards() {
        // 上游（明文 mock）：回显是否收到 Cookie。
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = upstream_listener.accept().await {
                let mut buf = vec![0u8; 16384];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let mark = if text.contains("JSESSIONID=h2-cookie-456") {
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

        let dir = std::env::temp_dir().join(format!("qlit-mitm-h2-test-{}", std::process::id()));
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
                None,
            )
            .unwrap()
            .with_validator(Arc::new(|_cookie: String| {
                Box::pin(async move { Ok((true, "有效".to_string())) })
            })),
        );
        let server = tokio::spawn(async move { proxy.serve(listener).await });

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
        client_config.alpn_protocols = vec![b"h2".to_vec()];
        let connector = tokio_rustls::TlsConnector::from(Arc::new(client_config));

        let mut plain = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        plain
            .write_all(
                b"CONNECT pass.qlit.edu.cn:443 HTTP/1.1\r\nHost: pass.qlit.edu.cn:443\r\n\r\n",
            )
            .await
            .unwrap();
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

        let tls = connector
            .connect(upstream_name(TARGET_HOST), plain)
            .await
            .unwrap();
        let (mut send_request, connection) = h2::client::handshake(tls).await.unwrap();
        tokio::spawn(async move {
            let _ = connection.await;
        });

        std::future::poll_fn(|cx| send_request.poll_ready(cx))
            .await
            .unwrap();
        let request = http::Request::builder()
            .method("GET")
            .uri("https://pass.qlit.edu.cn/student/mobile/sso_pt_yangchengjy/index.jsp")
            .header("cookie", "JSESSIONID=h2-cookie-456")
            .body(())
            .unwrap();
        let (response, _send_stream) = send_request.send_request(request, true).unwrap();
        let response = response.await.unwrap();
        assert_eq!(response.status(), 200);
        let (_parts, mut body) = response.into_parts();
        let mut text = String::new();
        while let Some(frame) = body.data().await {
            let chunk = frame.unwrap();
            text.push_str(&String::from_utf8_lossy(&chunk));
        }
        assert!(
            text.contains("saw-cookie"),
            "h2 转发应携带 Cookie，实际：{text}"
        );

        let captured = tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .expect("捕获超时")
            .expect("捕获通道");
        assert_eq!(captured, "h2-cookie-456");

        token.cancel();
        let _ = server.await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mitm_h2_redirect_is_passed_through_and_new_cookie_captured() {
        // 上游：第 1 个请求回 302，第 2 个请求回 200 并回显 Cookie。
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            for i in 0..2 {
                let Ok((mut stream, _)) = upstream_listener.accept().await else {
                    return;
                };
                let mut buf = vec![0u8; 16384];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let response = if i == 0 {
                    "HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                } else {
                    let mark = if text.contains("JSESSIONID=new-cookie") {
                        "saw-cookie"
                    } else {
                        "no-cookie"
                    };
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        mark.len(),
                        mark
                    )
                };
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });

        let dir =
            std::env::temp_dir().join(format!("qlit-mitm-h2-redirect-test-{}", std::process::id()));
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
                None,
            )
            .unwrap()
            .with_validator(Arc::new(|cookie: String| {
                Box::pin(async move {
                    if cookie == "new-cookie" {
                        Ok((true, "有效".to_string()))
                    } else {
                        Ok((false, "已过期（SSO 未返回 Authorization）".to_string()))
                    }
                })
            })),
        );
        let server = tokio::spawn(async move { proxy.serve(listener).await });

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
        client_config.alpn_protocols = vec![b"h2".to_vec()];
        let connector = tokio_rustls::TlsConnector::from(Arc::new(client_config));

        let mut plain = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        plain
            .write_all(
                b"CONNECT pass.qlit.edu.cn:443 HTTP/1.1\r\nHost: pass.qlit.edu.cn:443\r\n\r\n",
            )
            .await
            .unwrap();
        let mut resp: Vec<u8> = Vec::new();
        while !resp.ends_with(b"\r\n\r\n") {
            let mut b = [0u8; 1];
            plain.read_exact(&mut b).await.unwrap();
            resp.push(b[0]);
        }

        let tls = connector
            .connect(upstream_name(TARGET_HOST), plain)
            .await
            .unwrap();
        let (mut send_request, connection) = h2::client::handshake(tls).await.unwrap();
        tokio::spawn(async move {
            let _ = connection.await;
        });

        // 第一跳：旧 Cookie → 期望原样 302（不被 MITM 跟随吞掉）。
        std::future::poll_fn(|cx| send_request.poll_ready(cx))
            .await
            .unwrap();
        let request = http::Request::builder()
            .method("GET")
            .uri("https://pass.qlit.edu.cn/start")
            .header("cookie", "JSESSIONID=old-cookie")
            .body(())
            .unwrap();
        let (response, _stream) = send_request.send_request(request, true).unwrap();
        let response = response.await.unwrap();
        assert_eq!(response.status(), 302, "302 应透传给客户端");
        assert_eq!(
            response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok()),
            Some("/final")
        );

        // 第二跳：新 Cookie 且校验通过 → 200 且被捕获。
        std::future::poll_fn(|cx| send_request.poll_ready(cx))
            .await
            .unwrap();
        let request = http::Request::builder()
            .method("GET")
            .uri("https://pass.qlit.edu.cn/final")
            .header("cookie", "JSESSIONID=new-cookie")
            .body(())
            .unwrap();
        let (response, _stream) = send_request.send_request(request, true).unwrap();
        let response = response.await.unwrap();
        assert_eq!(response.status(), 200);
        let (_parts, mut body) = response.into_parts();
        let mut text = String::new();
        while let Some(frame) = body.data().await {
            let chunk = frame.unwrap();
            text.push_str(&String::from_utf8_lossy(&chunk));
        }
        assert!(text.contains("saw-cookie"));

        let captured = tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .expect("捕获超时")
            .expect("捕获通道");
        assert_eq!(captured, "new-cookie");

        token.cancel();
        let _ = server.await;
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn parses_plain_targets() {
        let abs = ParsedRequest {
            method: "GET".into(),
            target: "http://pass.qlit.edu.cn:8080/a/b?x=1".into(),
            version: "HTTP/1.1".into(),
            headers: vec![("Host".into(), "ignored.example".into())],
            body: vec![],
        };
        assert_eq!(
            parse_plain_target(&abs),
            Some(("pass.qlit.edu.cn".into(), 8080, "/a/b?x=1".into()))
        );
        let origin = ParsedRequest {
            method: "GET".into(),
            target: "/only/path".into(),
            version: "HTTP/1.1".into(),
            headers: vec![("Host".into(), "example.com:8443".into())],
            body: vec![],
        };
        assert_eq!(
            parse_plain_target(&origin),
            Some(("example.com".into(), 8443, "/only/path".into()))
        );
        let no_host = ParsedRequest {
            method: "GET".into(),
            target: "/x".into(),
            version: "HTTP/1.1".into(),
            headers: vec![],
            body: vec![],
        };
        assert_eq!(parse_plain_target(&no_host), None);
    }

    #[tokio::test]
    async fn plain_http_forwards_and_captures_cookie() {
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = upstream_listener.accept().await {
                let mut buf = vec![0u8; 16384];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let mark = if text.contains("GET /a/b?x=1")
                    && text.contains("JSESSIONID=plain-cookie-9")
                {
                    "origin-ok"
                } else {
                    "bad"
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    mark.len(),
                    mark
                );
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });

        let dir = std::env::temp_dir().join(format!("qlit-plain-test-{}", std::process::id()));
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
                None,
            )
            .unwrap()
            .with_validator(Arc::new(|_cookie: String| {
                Box::pin(async move { Ok((true, "有效".to_string())) })
            })),
        );
        let server = tokio::spawn(async move { proxy.serve(listener).await });

        let mut client = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        let req = format!(
            "GET http://pass.qlit.edu.cn:{}/a/b?x=1 HTTP/1.1\r\nHost: pass.qlit.edu.cn\r\nCookie: JSESSIONID=plain-cookie-9\r\nConnection: close\r\n\r\n",
            upstream_port
        );
        client.write_all(req.as_bytes()).await.unwrap();
        let mut received = String::new();
        let mut chunk = [0u8; 4096];
        loop {
            match tokio::time::timeout(Duration::from_secs(5), client.read(&mut chunk)).await {
                Ok(Ok(0)) | Err(_) => break,
                Ok(Ok(n)) => received.push_str(&String::from_utf8_lossy(&chunk[..n])),
                Ok(Err(_)) => break,
            }
        }
        assert!(
            received.contains("origin-ok"),
            "明文转发应命中 origin-form，实际：{received}"
        );
        let captured = tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .expect("捕获超时")
            .expect("捕获通道");
        assert_eq!(captured, "plain-cookie-9");

        token.cancel();
        let _ = server.await;
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn plain_response_connection_header_rewritten_to_close() {
        let (mut client_end, mut server_end) = tokio::io::duplex(8192);
        let writer = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            server_end
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: keep-alive\r\n\r\nhello",
                )
                .await
                .unwrap();
        });
        let (head, rest) = read_head_rewrite_connection_close(&mut client_end)
            .await
            .unwrap();
        writer.await.unwrap();
        let head_text = String::from_utf8_lossy(&head).to_string();
        assert!(
            head_text.contains("HTTP/1.1 200 OK\r\n"),
            "状态行保留：{head_text:?}"
        );
        assert!(
            head_text.contains("Content-Length: 5\r\n"),
            "其他头保留：{head_text:?}"
        );
        assert!(
            head_text.contains("Connection: close\r\n"),
            "Connection 改写为 close：{head_text:?}"
        );
        assert!(
            !head_text.to_ascii_lowercase().contains("keep-alive"),
            "不应残留 keep-alive：{head_text:?}"
        );
        assert_eq!(rest, b"hello");
    }
    #[test]
    fn rewrite_connection_close_preserves_non_utf8_header_bytes() {
        // GBK 编码文件名（非 UTF-8）：按字节处理不得改坏。
        let gbk_name: [u8; 4] = [0xCE, 0xC4, 0xBC, 0xFE];
        let mut head = Vec::new();
        head.extend_from_slice(b"HTTP/1.1 200 OK\r\n");
        head.extend_from_slice(b"Content-Disposition: attachment; filename=");
        head.extend_from_slice(&gbk_name);
        head.extend_from_slice(b"\r\nCONNECTION: keep-alive\r\n\r\n");
        let out = rewrite_connection_close_head(&head);
        assert!(
            out.windows(4).any(|w| w == gbk_name.as_slice()),
            "GBK 文件名字节应原样保留：{:?}",
            String::from_utf8_lossy(&out)
        );
        let text = String::from_utf8_lossy(&out).to_string();
        assert!(
            text.contains("Connection: close"),
            "应改写为 Connection: close：{text:?}"
        );
        assert!(
            !text.to_ascii_lowercase().contains("keep-alive"),
            "不应残留 keep-alive：{text:?}"
        );
        assert!(
            text.contains("Content-Disposition"),
            "其他头应保留：{text:?}"
        );
    }
}
