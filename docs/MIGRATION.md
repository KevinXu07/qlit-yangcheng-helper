# 旧版到统一版迁移对照（MIGRATION）

旧仓库（分析副本）：

- `qlit-yangcheng-helper-win`：WinUI 3 + C# 协调层 + Python runner + mitmdump
- `qlit-yangcheng-helper-macos`：Flet + Python + mitmdump

## 1. 代码对照

| 旧实现 | V2 位置 | 迁移方式 |
| --- | --- | --- |
| `session_utils.classify_session_response` | `src-tauri/src/campus/session.rs` | 逐分支移植 + 9 项单测 |
| `YangchengClient.auth/load_*/submit/update` | `src-tauri/src/campus/client.rs` | 逐接口移植，结构化错误 |
| `sign()` / `now_str()` | `campus/client.rs` | MD5 规则一致，有已知向量测试 |
| `run_fill()` | `records/plan.rs` + `records/service.rs` | 拆分纯计划与任务编排 |
| `_ai_endpoint_candidates` / `_models_endpoint_candidates` | `ai/client.rs` | 规则一致 |
| `_post_ai_completion` / `get_ai_models` / `test_ai_connection` | `ai/client.rs` | 增加取消与错误分类 |
| `_flatten_ai_text` / `_extract_ai_sections` / 清洗 | `ai/parse.rs` | 逻辑移植 |
| `_fallback`（模板文案） | — | **删除**（虚构活动） |
| `ai_generate` | `ai/generate.rs` | 改为“素材 → 润色”，无素材拒绝 |
| `default_prompt_template` | `ai/prompt.rs` | 重写为素材驱动 + 真实性约束 |
| DPAPI 文件 / 明文 session.txt | `secrets.rs` + `auth/service.rs` | 改为系统安全存储 |
| `settings.json` 读写 | `storage.rs` | 原子写 + 非敏感键迁移 |
| `ipc.py` 行协议 | Tauri 命令 + 事件 | `qlit://log/task/fill-preview/fill-result` |
| `MainWindow.xaml.cs` RedactSensitiveText | `logging.rs::redact` | 扩展 Cookie/Bearer |
| 自定义 OTA 清单 + SHA-256 | `tauri-plugin-updater` | 签名验证，删除自定义协议 |
| mitmdump 抓取 | — | **阻塞**，见 `AUTH_MIGRATION.md` |

## 2. 保持一致的协议细节

1. **签名**：`md5(concat(parts) + "md5")`，时间为本地 `%Y-%m-%d %H:%M:%S`。
   - 学生/学期：`sign(now)`；类别/记录：`sign(xn, now)`；详情：`sign(id, now)`；
     提交/更新：`sign(xn, now)`，body 含 `"z": xn`。
2. **请求头**：`Authorization: <长JWT>`、`Access: <Bearer …>`、
   `Cookie: JSESSIONID=<养成域>; HHMM=18`、`Origin: https://pass.qlit.edu.cn`。
3. **封套**：`{"success","message"}`；`message` 可能是 JSON 字符串，需二次解析。
4. **轮转**：`rotation[date_ordinal % len]`（Rust：`num_days_from_ce()`）。
5. **覆盖**：存在记录 ID 时调用 update，否则 submit。
6. **探活**：不跟随重定向；登录跳转/401/403/`call 110`/无短 JWT 均判过期。
7. **AI 端点**：显式端点直用；根域优先 `/v1`；其他路径直拼；
   JSON mode 400/422 降级；404/405/501/HTML 切换协议。
8. **提交间隔**：`interval * (0.8 + rand*0.4)`，最后一条不等待。

## 3. 有意变更

| 变更 | 原因 |
| --- | --- |
| 无素材不出稿 | 旧版模板会虚构活动，违反真实性要求 |
| AI 失败不生成模板内容 | 同上；仅在用户提供反思素材时退回原文 |
| 提交前默认逐条确认且可编辑 | 防止错误内容进入校园系统 |
| 凭据改为手动导入 | 旧版 MITM 拦截第三方应用流量 |
| 统一使用系统安全存储 | macOS 旧版明文文件、Windows DPAPI 无法跨平台 |
| 旧版凭据不自动导入/删除 | 避免未经用户同意的凭据操作 |
| 取消改为协作式 | 无子进程，无需 8 秒强杀 |
| 预览确认 15 分钟超时 | 避免无人值守时永久挂起 |

## 4. 用户迁移步骤

1. 安装 V2 并启动。应用只**检测**旧数据，并合并非敏感设置。
2. 在“账号”页导入本人 JSESSIONID（或点击“导入旧版 session”，仅当检测到
   `~/.campus_auth/session.txt`）。导入会先探活。
3. 在“AI 设置”重新填写 Key；勾选“记住”后写入系统安全存储。
4. 旧文件（`session.txt`、`.dpapi`、`capture-state.json`）由用户自行决定是否删除；
   V2 不会自动删除。

## 5. 开发环境

| 工具 | 版本 |
| --- | --- |
| Node.js | ≥ 20（本机 v24） |
| pnpm | 9.x（`corepack pnpm …`） |
| Rust | stable ≥ 1.88（keyring 4 要求） |
| Tauri | 2.x |
| Linux 依赖 | `libwebkit2gtk-4.1-dev`、`libappindicator3-dev` 等（见 CI）；自动抓取另需 `libnss3-tools` 与 GNOME/KDE 代理工具 |
