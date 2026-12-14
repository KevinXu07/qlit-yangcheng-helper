# 凭据获取与安全边界（AUTH_MIGRATION）

> 结论：**V2 不实现旧版的 mitmdump 抓取**。自动抓取在代码中恒为 `blocked`，
> 只支持用户手动导入本人 JSESSIONID。

## 1. 旧版机制回顾

Windows / macOS 旧版“抓取凭证”流程：

1. 启动本地 mitmdump（127.0.0.1:18888）。
2. 生成 mitmproxy CA 并写入当前用户根证书存储。
3. 改写系统代理，使微信桌面版流量经过 mitmdump。
4. 改写 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`（Windows）。
5. 用户重新登录微信内校园服务后，从解密的 TLS 流量中提取 `JSESSIONID`。

## 2. 为什么不再移植

- **TLS 中间人**：CA 私钥一旦泄漏，可对用户任意 HTTPS 流量解密。
- **系统级副作用**：全局代理、浏览器参数、证书存储；崩溃恢复复杂且易残留。
- **合规风险**：拦截第三方应用（微信）的网络栈，可能违反平台条款。
- **凭据面扩大**：代理期间经过的不只校园 Cookie。

代码中 `auth::capture_status()` 返回结构化 `BLOCKED` 状态，前端展示原因与替代方案。
**不要在没有重新评估风险的情况下移除该保护。**

## 3. 当前支持的方式（手动导入）

1. 用户在自己的浏览器中登录 `pass.qlit.edu.cn`。
2. 开发者工具 → Cookies → 复制 `JSESSIONID` 值（通常带 `.tomcat` 后缀）。
3. 应用“账号”页粘贴；支持纯值或整段 `JSESSIONID=...`。
4. 应用调用 SSO 探活；**仅当有效**才写入系统安全存储。
5. 过期后重复导入。

不引入任何系统级副作用；凭据生命周期由用户掌握。

## 4. 凭据存储

| 平台 | 后端 | 说明 |
| --- | --- | --- |
| Windows | Credential Manager | 当前用户范围 |
| macOS | Keychain | 首次可能弹授权 |
| Linux | Secret Service | 需要 D-Bus 会话总线 |

- `SecretVault` 同时维护内存缓存；写钥匙串失败时返回 `persisted=false`，
  凭据仅本次运行有效，UI 明确提示。
- **不会**回退到明文文件。
- Key 条目：service `qlit-yangcheng-helper`，user `campus-session` / `ai-key`。

## 5. 旧版数据：只检测，不自动处理

| 旧数据 | V2 行为 |
| --- | --- |
| `~/.campus_auth/session.txt`（mac 明文） | 只检测；用户点击“导入旧版 session”后才读取、校验、写入安全存储；**不删除文件** |
| `~/.campus_auth/settings.json` | 自动合并非敏感键（模型、风格、字数、提示词、填写选项） |
| 其中残留的明文 `ai_key` | 只提示，要求重新填写；不自动导入 |
| `session.dpapi` / `ai_key.dpapi` | 只提示；不解密，要求重新登录/填写 |
| `capture-state.json` | 不使用、不删除 |

## 6. 威胁模型

- 安全边界是当前操作系统用户；同机其他用户无法读取钥匙串条目。
- 若当前用户会话已被恶意软件控制，本地加密无法替代系统安全。
- 凭据不出现在：命令行参数、环境变量、settings.json、日志、事件、
  前端持久化、崩溃报告。
- 校园与 AI 请求均校验证书；AI 请求不携带任何校园凭据。
