# 旧版实现分析（LEGACY_ANALYSIS）

分析对象：

| 仓库 | 技术栈 | 源码规模（核心） | 拉取方式 |
| --- | --- | --- | --- |
| `qlit-yangcheng-helper-win` | WinUI 3 (.NET 8) + Python 3.12 + PyInstaller + mitmdump | Python 约 3.2k 行，C# 约 1.5k 行 | `git clone --depth 1` |
| `qlit-yangcheng-helper-macos` | Flet + Python 3.10+ + PyInstaller + mitmdump | `app.py` 2063 行，业务 1739 行 | GitHub codeload zip |

两份源码均在 2026-12 拉取到本地临时目录后逐文件阅读。以下结论均以实际代码为准，不以 README 为准。

---

## 1. 功能差异（Windows vs macOS）

| 能力 | Windows | macOS | 差异说明 |
| --- | --- | --- | --- |
| GUI | WinUI 3 原生 | Flet（Flutter 外壳） | 两套完全独立 UI，无共享代码 |
| 凭据抓取 | mitmdump + 系统代理 + WebView2 环境变量 | mitmdump + 系统代理（networksetup） | 同一思路，平台实现分离 |
| 凭据保存 | DPAPI（`CurrentUser`）加密 `session.dpapi` | 明文 `~/.campus_auth/session.txt` | macOS 明显降低安全等级 |
| AI Key 保存 | 可选，同样 DPAPI | 仅内存，不持久化 | macOS 每次启动需重填 |
| 凭据导入 | 仅抓取 | 抓取 + 粘贴 `JSESSIONID` | macOS 多一条手动路径 |
| 养成教育填写 | 完整 | 完整，算法一致 | 逻辑同源 |
| 记录覆盖 | `force_override` → update 接口 | 同 | 同源 |
| 日志 | GUI 日志面板 + IPC log 事件 | GUI 日志区 | 同源 |
| 更新 | 自定义 OTA：固定 `update.json` + SHA-256 + 启动安装器 | 无 | macOS 无更新能力 |
| 主题 | 跟随系统 | 浅色/深色/跟随 | 实现方式不同 |
| 打包 | 自包含 onedir + 安装器 + 便携 zip | PyInstaller .app + 内嵌 flet_view | 体积均很大 |
| 自检 | `runner.py self-check` + 离线包校验脚本 | 无 | Windows 工程化更完整 |

结论：**业务协议完全一致，工程能力 Windows 更完整**。V2 应以 Windows 的鉴权链、错误分类和自检思路为基准，UI 与存储层重写。

---

## 2. 校园系统 API 协议

主机：`https://pass.qlit.edu.cn`（TLS 校验证书，旧版 `verify=True`，未发现关闭校验行为）。

### 2.1 鉴权链（三级令牌）

```
student JSESSIONID
  │ GET /student/mobile/sso_pt_yangchengjy/index.jsp      Cookie: JSESSIONID=<student>
  ▼
短 JWT（页面内 JS：setItem("Authorization","eyJ...")）
  │ GET /yangchengjiaoyu/RemoteAnswer.do?lk=15461423
  │     Authorization: <短 JWT>  Cookie: HHMM=18
  ▼
长 JWT（响应 message 字段）+ 养成教育域 JSESSIONID（Set-Cookie）
  │ GET /yangchengjiaoyu/SSOServerHelper.do?FUNNAME=getAccess
  ▼
Access: "Bearer ..."
```

之后所有业务调用：

```
POST /yangchengjiaoyu/RemoteAnswer.do?lk=<LK>
Headers: Authorization: <长 JWT>, Access: <Bearer ...>,
         Cookie: JSESSIONID=<养成教育 JSESSIONID>; HHMM=18, Origin: https://pass.qlit.edu.cn
Body:    {"A": "<签名>", ...业务字段}
```

### 2.2 `lk` 常量（服务端路由标识，属于业务协议，不得擅自修改）

| 别名 | lk | 用途 |
| --- | --- | --- |
| refresh | `15461423` | 用短 JWT 换长 JWT |
| stu | `73289327` | 学生信息 |
| hide | `46460068` | 旧版保留，当前未使用 |
| term | `36335074` | 学期列表 |
| termDate | `18059799` | 旧版保留，当前未使用 |
| zb | `07605502` | 好习惯类别列表 |
| records | `99877259` | 已填记录列表 |
| submit | `01321027` | 新增记录 |
| recordDetail | `68991300` | 记录详情 |
| update | `03180205` | 更新已有记录 |

### 2.3 签名算法

```python
md5(("".join(parts) + "md5").encode()).hexdigest()
```

- 学生/学期/记录列表：`sign(now_str())`，`now_str = "%Y-%m-%d %H:%M:%S"`（本地时间）。
- 类别/记录/提交/更新：`sign(XNXQID, now_str())`。
- 记录详情：`sign(record_id, now_str())`。

### 2.4 响应封套

```json
{ "success": true|false, "message": "<JSON 字符串或文本>" }
```

旧版解析规则（`_resolve`）：

1. `success === false` 且有 `message` → 抛业务错误。
2. 否则尝试 `json.loads(message)`，失败则原样返回字符串。
3. 列表接口要求解析结果为 `list`，否则报“格式异常”。

提交/更新接口单独判定：`success is True` 或 `success == "true"`。

### 2.5 业务数据结构

- 学期：`{ ID, NAME, ISDQ }`，`ISDQ == "T"` 为当前学期；无当前学期时取第一个。
- 学生：对象，展示用 `XM`。
- 类别：字符串数组（去空白、去空项），为空则中断。
- 记录：`{ ID, RQ, HXG, XWJL, ZJFS, ... }`，`RQ` 取前 10 位作为日期。
- 提交体：`{"INFO": {XNXQID, RQ, HXG, XWJL, ZJFS}, "A": sign, "z": XNXQID}`。

### 2.6 Session 探活规则（`session_utils.classify_session_response`）

- Location / final_url 含 `login`、`oauth2/authorize`、`zaixiaosheng.htm`、`110.baidu` → 过期。
- HTTP 401/403 → 过期。
- HTTP 200 但正文前 2000 字符含 `call 110` → 过期（服务器反爬桩）。
- HTTP 200 且正文无 `setItem("Authorization","eyJ...")` → 过期。
- 仅当返回可用的短 JWT 才判有效。

这是对真实服务器行为的经验总结，V2 必须保留全部判定分支，否则会把坏 session 误报为有效。

---

## 3. AI 接口实现

### 3.1 协议兼容

- Chat Completions：`POST {base}/chat/completions`。
- Responses：`POST {base}/responses`。
- 候选地址生成规则（`_ai_endpoint_candidates`）：
  - base 已以 `/chat/completions` 或 `/responses` 结尾 → 直接使用。
  - 根域名 → 先试 `/v1/...`，再试无版本前缀；`api.deepseek.com`、`api.minimaxi.com` 特殊按根处理。
  - 以 `/v1` 结尾 → 直接拼接。
  - 其他路径（如智谱 `/api/paas/v4`）→ 直拼，不加 `/v1`。
- 模型列表：`/models` 与 `/v1/models` 两个候选。
- 响应文本提取极为宽松：JSON → SSE `data:` → 纯文本；兼容 `choices[].message.content`、`output[].content[].text`、嵌套 `text/content/value/...`。
- 流式响应即使请求 `stream=false` 也会被某些网关返回 SSE，旧版已做拼接。

### 3.2 内容质量校验（V2 保留）

- 占位文本：`...`、`……`、`待补充`等。
- 拒答文本：以“抱歉/作为 AI”开头或含“无法提供”等。
- 元信息泄漏：`<think>`、`let me`、字数说明、改写说明。
- Markdown 围栏、字段前缀（`XWJL:`、`行为记录：`）会被清理。

### 3.3 旧版缺陷（V2 修正）

| 缺陷 | 影响 | V2 处理 |
| --- | --- | --- |
| AI 失败自动回落模板，模板凭空生成“认真完成专业课程学习”等活动 | **虚构活动经历**，违背真实性要求 | 删除虚构模板；无用户素材时不出稿，仅支持对用户真实素材润色 |
| 默认 AI Base 指向智谱，未配置 Key 时仍尝试 | 启动后误报 AI 失败 | 未配置即明确“未启用”，不发起请求 |
| 生成结果直接提交，无逐条确认（可选预览） | 错误内容进入校园系统 | 提交前必须逐条预览确认（可批量确认，但内容可见） |
| 提示词允许用户覆盖为不合规内容 | 生成内容失控 | 保留自定义，但增加结构约束与真实素材占位符 |

---

## 4. 任务调度与取消

旧版：Python 后台线程 + `should_stop` 回调 + `threading.Event`；C# 侧 stdin 发送 `cancel`，8 秒后强杀进程树。

- 日期遍历：`start..=end` 逐日，可跳周末、可排除指定日期。
- 已填判断：按 `RQ[:10]` 去重；`force_override` 时不跳过，改用 update 接口。
- 类别轮转：`cat_list[date.toordinal() % len(cat_list)]`。
- 提交间隔：`interval * (0.8 + rand*0.4)`，等待期间轮询取消。
- 重试：失败后 `sleep(1)` 重试，次数可配。
- 进度：每完成一条 `progress(done, total)`。

缺陷：`time.sleep` 阻塞、取消粒度为秒级、重试不区分错误类型（session 失效也重试）、无超时分层。

V2：Tokio + `CancellationToken` + 分层超时（连接/单请求/任务），错误分类决定是否重试，取消即时生效。

---

## 5. 配置与凭据存储

### Windows

| 文件 | 内容 | 保护 |
| --- | --- | --- |
| `%USERPROFILE%\.campus_auth\session.dpapi` | student JSESSIONID | DPAPI CurrentUser |
| `%USERPROFILE%\.campus_auth\ai_key.dpapi` | AI Key（可选） | DPAPI CurrentUser |
| `settings.json` | 非敏感设置 | 无 |
| `capture-state.json` | 抓取期间代理恢复快照 | 无（临时） |

C# 解密后通过 **stdin** 注入子进程，避免命令行参数/环境变量泄漏；子进程内存中明文驻留，结束时清空。

### macOS

- `~/.campus_auth/session.txt` **明文**。
- `~/.campus_auth/settings.json` 明文。
- AI Key 不落盘。

### 设置键（两版基本一致）

`theme_mode`、`ai_base`、`ai_model`、`ai_style`、`xwjl_min/max`、`zjfs_min/max`、`prompt_template`、`start/end`、`category`、`category_mode`、`skip_weekend`、`force_override`、`exclude_dates`、`submit_interval`、`retry`。

V2 迁移：只迁移非敏感键；凭据一律要求重新授权，不导入旧加密文件。

---

## 6. Windows JSON IPC 协议

stdin/stdout 行分隔 JSON（`ipc.py`）：

```json
{"type":"log","level":"info|warn|err|ok","msg":"..."}
{"type":"progress","done":3,"total":5}
{"type":"done","result":{...}}
{"type":"error","msg":"..."}
```

stdin 命令：`cancel`、`set-session`、`clear-session`、`set-ai-key`、`clear-ai-key`。

V2 用 Tauri Channel 替代进程管道，事件结构保留 `log/progress/done/error` 语义（`task://event`）。

---

## 7. 异常处理与已知问题

已确认的问题（代码级）：

1. **macOS 明文 session**：`save_session` 直接写文本文件，且无权限收紧。
2. **虚构内容兜底**：见 3.3，最严重的产品/合规问题。
3. **取消延迟**：提交间隔内最多 0.2s 轮询，但网络请求本身不可中断。
4. **重试策略过粗**：HTTP 401/403、业务“已存在”也会重试，可能重复提交。
5. **错误信息字符串化**：Python `RuntimeError(f"...")`，前端仅能展示文本，无法区分可重试/需登录。
6. **Windows 抓取影响全局代理**：异常退出依赖 `capture-state.json` 恢复，进程被强杀仍有残留风险。
7. **AI 响应解析过度宽松**：可能把错误页 HTML 当内容（有 `_is_html_response` 兜底，但仍先尝试解析）。
8. **无请求级日志脱敏**：日志可能包含服务端回显内容。
9. **macOS 无更新机制**。
10. **重复维护两套 UI**，行为漂移（如 macOS 无更新、无 Key 持久化）。

---

## 8. OTA 与打包

### Windows OTA（自定义）

- 固定清单：`https://api.kevinxu.cn/yangcheng/win/update.json`（HTTPS only）。
- 字段：`product/version/title/notes/publishedAt/mandatory/installer{url,sha256,fileName,size}`。
- 流程：版本比较 → 下载 → SHA-256 校验 → 启动安装器。
- 缺点：无签名验证（仅哈希），清单与二进制可被同时替换；仅 Windows。

V2 改用 Tauri Updater + minisign 公钥验证，删除自定义协议。

### 打包

- Windows：`dotnet publish --self-contained` + PyInstaller onedir + 官方 mitmproxy 独立版 → 便携 zip/安装器，安装包约 180 MiB（旧清单示例 `size: 187880830`）。
- macOS：PyInstaller onedir + flet_view 缓存，`.app` 体积大。
- 体积来源：.NET 自包含、Python 运行时、mitmproxy、Flet/Flutter 引擎。

V2 目标：Tauri（系统 WebView）+ 单二进制 Rust，无 Python/.NET/mitmproxy。

---

## 9. 第三方组件与许可证

| 组件 | 许可证 | V2 是否保留 |
| --- | --- | --- |
| .NET / WinUI 3 / Windows App SDK | MIT | 移除 |
| Python / requests / urllib3 / certifi | PSF / Apache-2.0 / MIT / MPL-2.0 | 移除 |
| mitmproxy（独立二进制） | MIT | **移除**（不再拦截凭据） |
| Flet / Flutter 引擎 | Apache-2.0 | 移除 |
| PyInstaller | GPL-2.0 + 例外 | 移除 |
| Vue / Naive UI / Pinia / Vue Router / Lucide | MIT | 保留 |
| Tauri / Tokio / reqwest / serde / tracing | MIT / Apache-2.0 | 保留 |
| keyring | MIT/Apache-2.0 | 保留 |

项目整体 GPL-3.0；V2 延续 GPL-3.0。所有新增依赖均为 GPL 兼容的宽松许可证。

---

## 10. 不可迁移项（合规阻塞）

**旧版登录抓取通过安装 mitmproxy CA、修改系统代理、拦截微信内置浏览器 OAuth 流量获取 `JSESSIONID`。**

该方式本质是拦截第三方应用（微信）与校园系统之间的敏感凭据：

- 需要用户信任并安装中间人根证书；
- 全局代理会影响其他应用；
- 违反“不拦截其他应用的敏感凭据”约束，也存在被平台判定为异常流量的风险。

**V2 不实现该流程。** 替代方案（合规、隔离）：

1. 用户在**自己的浏览器**中正常完成学校 OAuth 登录；
2. 从开发者工具复制本人 `JSESSIONID`，粘贴导入；
3. 应用校验后写入系统安全存储（Credential Manager / Keychain / Secret Service）。

自动 OAuth 仍作为**阻塞项**记录，等待学校提供正式授权接口后再实现。
