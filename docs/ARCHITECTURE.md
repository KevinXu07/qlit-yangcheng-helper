# 架构说明（ARCHITECTURE）

本文档描述 `qlit-yangcheng-helper` 2.x 的实际实现。旧版分析见 `LEGACY_ANALYSIS.md`，
迁移状态见 `FEATURE_MATRIX.md` 与 `MIGRATION_PLAN.md`。

## 1. 运行形态

```text
qlit-yangcheng-helper（单一 Tauri 可执行文件）
├─ 前端：Vue 3 + TypeScript + Naive UI（打包进二进制，系统 WebView 渲染）
└─ 后端：Rust / Tokio
   ├─ commands/    薄命令层：参数校验 → 调服务 → 返回 DTO
   ├─ records/     填写计划（纯函数）与任务编排
   ├─ campus/      鉴权链、session 探活、RemoteAnswer 业务接口
   ├─ ai/          Chat Completions / Responses 兼容客户端与内容校验
   ├─ auth/        AuthService：登录态与凭据生命周期
   ├─ storage.rs   非敏感设置 + 旧版数据检测
   ├─ secrets.rs   SecretStore（keyring）+ 进程内保险库
   ├─ logging.rs   tracing 统一日志后端
   ├─ tasks.rs     任务注册表、取消令牌、预览门控
   ├─ platform/    平台能力探测
   └─ state.rs     AppState
```

没有 Python、.NET、mitmproxy、Flet 或常驻 Node 运行时。

## 2. 目录

```text
src/                        前端
├─ api/                     ipc.ts（唯一 invoke 入口）与事件订阅
├─ components/              PageHeader / SectionBlock / StatusPill
├─ layouts/AppShell.vue     左侧导航 + 内容区
├─ views/                   首页 / 账号 / 记录 / AI / 日志 / 设置
├─ stores/                  Pinia：app/auth/ai/records/logs
├─ types/                   与 Rust DTO 对齐的类型
├─ utils/                   日期与格式化

src-tauri/
├─ src/
│  ├─ ai/{client,generate,parse,prompt}.rs
│  ├─ auth/{mod,service}.rs
│  ├─ campus/{client,session}.rs
│  ├─ commands/{app,auth,ai,records,logs,update}.rs
│  ├─ records/{plan,service}.rs
│  ├─ platform/{mod,windows,macos,linux}.rs
│  ├─ {dto,error,logging,secrets,storage,tasks,state,lib,main}.rs
├─ tests/mock_campus.rs     wiremock 集成测试
├─ capabilities/default.json
├─ icons/
└─ tauri.conf.json
```

## 3. 依赖方向

```text
commands ──► services（records / auth）──► campus / ai
    │                 │
    │                 ├──► storage / secrets
    │                 ├──► tasks / logging
    │                 └──► platform
    └──► dto / error / state
```

- 命令层不含业务分支；填写计划、重试、取消全部在服务层。
- `campus` / `ai` 客户端不依赖 Tauri，可直接在集成测试中使用（`with_base`）。
- 平台专属逻辑只在 `platform/`；路径全部来自 Tauri PathResolver。

## 4. 状态（AppState）

```rust
pub struct AppState {
    pub vault: SecretVault,          // keyring + 内存
    pub auth: AuthService,
    pub storage: Storage,            // settings.json
    pub settings: RwLock<AppSettings>,
    pub migration: RwLock<MigrationReport>,
    pub tasks: TaskRegistry,         // 单活动填写任务
    pub gate: PreviewGate,           // 逐条确认回执
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub update_lock: tokio::sync::Mutex<()>,
}
```

- 不缓存已鉴权的 `CampusClient`：每次填写/同步重新走鉴权链（3 个请求），
  换取无跨请求状态与更简单的取消语义。
- 锁只保护短临界区；不存在跨 `.await` 的同步锁。

## 5. 错误模型

```json
{ "code": "AUTH_EXPIRED", "message": "登录已过期，请重新导入 session",
  "retryable": false, "detail": "字段：..." }
```

| code | 含义 | 前端行为 |
| --- | --- | --- |
| `AUTH_REQUIRED` / `AUTH_EXPIRED` / `AUTH_INVALID` | 未登录 / 过期 / 输入无效 | 跳转账号页 |
| `CAMPUS_REJECTED` / `CAMPUS_PROTOCOL` | 业务拒绝 / 协议异常 | 展示原因 |
| `NETWORK` / `TIMEOUT` | 网络失败 | 可重试 |
| `AI_UPSTREAM` / `AI_TIMEOUT` | 上游失败 | 可重试（429/5xx/超时） |
| `AI_INVALID_OUTPUT` / `AI_NO_MATERIAL` / `AI_NOT_CONFIGURED` | 输出不合格 / 无素材 / 未配置 | 修改素材或配置 |
| `VALIDATION` / `STORAGE` / `SECRET_UNAVAILABLE` | 输入 / 配置 / 安全存储 | 展示并指引 |
| `TASK_RUNNING` / `TASK_NOT_FOUND` / `CANCELLED` | 任务状态 | 停止/等待 |
| `BLOCKED` | 合规阻止 | 展示说明 |
| `UPDATE_NOT_CONFIGURED` / `UPDATE_ERROR` | 更新 | 展示说明 |

前端 `toApiError` 只依赖 `code` / `message`，不解析中文。

## 6. 校园客户端

`campus/client.rs` 移植旧版 `YangchengClient`：

```text
student JSESSIONID
  → GET  /student/mobile/sso_pt_yangchengjy/index.jsp   提取短 JWT
  → GET  /yangchengjiaoyu/RemoteAnswer.do?lk=15461423   长 JWT + 养成域 Cookie
  → GET  /yangchengjiaoyu/SSOServerHelper.do?FUNNAME=getAccess
  → POST /yangchengjiaoyu/RemoteAnswer.do?lk=...        业务
```

- 签名 `md5(concat + "md5")`，lk 常量与字段名不变。
- 封套 `{"success", "message"}`，message 二次 JSON 解析。
- 401/403 → `AUTH_EXPIRED`；5xx/429 → 可重试 `NETWORK`；其余非 2xx → 协议错误。
- 不关闭 TLS 校验，不强制绕过系统代理（用户可能位于代理/VPN 后）。
- `with_base` 仅用于测试。

## 7. AI 客户端与生成

- 协议候选与旧版一致：显式端点直用；根域优先 `/v1`；其他路径直拼。
- 首请求带 JSON mode，400/422 去格式重试；404/405/501 或 HTML 切换候选。
- 响应解析：JSON → SSE → 纯文本，兼容 content 数组与 Responses output。
- 取消：每次请求 `tokio::select!` 监听 `CancellationToken`。
- **生成合规约束**：
  - 用户必须提供活动素材；空素材直接 `AI_NO_MATERIAL`。
  - 提示词模板强制包含 `{material}`/`{reflection}` 与“不得添加素材中不存在的事实”；
    旧模板会被自动补全。
  - 无 AI 时只使用用户原文，且反思素材必填。
  - AI 失败且用户提供了反思素材时退回原文并标注；否则失败，不生成模板内容。

## 8. 填写计划与任务

`records/plan.rs`（纯函数）：

- 日期范围 ≤ 180 天，`start ≤ end`。
- 周末跳过、排除日期、已填过滤、强制覆盖（带记录 ID 走 update）。
- 类别轮转使用日期序号，支持 `rotate-all` / `fixed` / `rotate-subset`。
- 素材解析：按日覆盖优先，其次共享素材。

`records/service.rs`：

1. 鉴权并加载学生/学期/类别/记录。
2. 生成计划，更新任务 total。
3. 逐日生成草稿 →（可选）发出 `qlit://fill-preview` 并等待回执（可编辑文本）。
4. 串行提交；业务拒绝不重试，网络/超时可重试；重复提交识别为跳过。
5. 每步检查取消；提交间隔带 ±20% 抖动且可中断。
6. 结束发送 `qlit://fill-result` 汇总。

## 9. 任务与事件

- `TaskRegistry`：唯一填写任务，`CancellationToken`，进度快照。
- `PreviewGate`：同一时间一条待确认预览，携带用户编辑后的文本。
- 事件：

| 事件 | 载荷 |
| --- | --- |
| `qlit://log` | `{ ts, level, message, target }` |
| `qlit://task` | `{ task_id, kind, state, done, total, detail }` |
| `qlit://fill-preview` | 待确认草稿（可编辑） |
| `qlit://capture-result` | `{ captured, valid, detail, persisted }`（不含凭据） |
| `qlit://fill-result` | `FillSummary { ok, fail, skip, total, days }` |
| `qlit://update-progress` | `{ downloaded, total, phase }` |

## 10. 日志

- `tracing` 是唯一日志后端；自定义 `LogLayer` 写入：
  - 内存环形缓冲 2000 条；
  - 每日文件 `{log_dir}/qlit-YYYY-MM-DD.log`，保留 7 天；
  - 前端事件。
- 写入前统一脱敏：`JSESSIONID=`、`Cookie:`、JWT、`Bearer`、`sk-`/`AIza`/`gsk_`。
- 导出写入 `{log_dir}/exports/`，返回路径由前端展示。

## 11. 存储与平台

| 数据 | 位置 | 保护 |
| --- | --- | --- |
| 设置 | `{app_data_dir}/settings.json` | 原子写 |
| session | Credential Manager / Keychain / Secret Service | 系统凭据库 |
| AI Key | 同上（可选） | 系统凭据库 |
| 日志 | `{app_log_dir}` | 用户目录 |

- 安全存储不可用时，凭据只驻留内存，DTO 返回 `persisted=false`、
  前端显示“仅本次运行有效”，**不回退明文**。
- Linux 通过 `DBUS_SESSION_BUS_ADDRESS` 判断 Secret Service 可用性。
- 旧版数据只检测与合并非敏感设置，不自动导入/删除凭据文件；
  明文 session 需用户在账号页显式点击导入。

## 12. 更新

- `tauri-plugin-updater`，运行时可覆盖 endpoint（设置页）与 pubkey。
- 公钥占位符 `REPLACE_WITH_MINISIGN_PUBLIC_KEY` 未替换时，
  `update_check` 返回 `not_configured`，不伪装“已是最新”。
- 默认 `createUpdaterArtifacts=false`，普通构建不需要签名私钥；
  CI 发布任务通过 `--config` 打开并注入 `TAURI_SIGNING_PRIVATE_KEY`。
- 详见 `OTA_UPDATES.md`。

## 13. 安全边界

1. 不拦截其他应用流量，不安装根证书，不修改系统代理。
2. 凭据不进入日志、settings.json、事件与前端持久化。
3. 所有请求校验证书；不提供“忽略证书”开关。
4. AI 请求只含素材与主题，不含账号/Cookie。
5. 更新必须通过签名验证。

## 14. 测试

| 范围 | 方式 | 当前结果 |
| --- | --- | --- |
| 纯函数（签名、日期、封套、AI 解析、脱敏、计划、线上模块解析/校验、详情解析） | 单元测试 | 161 项通过 |
| 鉴权链 / 记录解析 / 提交 / 重复提交 / 线上模块请求形状 | wiremock 集成测试 | 12 项通过 |
| AI Chat/Responses/模型/取消/超时 | wiremock 集成测试 | 同上 |
| 前端工具与错误规范化 | Vitest | 7 项通过 |
| 前端类型 | `vue-tsc` | 通过 |
| Rust 静态检查 | `cargo fmt --check` / `clippy -D warnings` | 通过 |
| 真实账号端到端 | 需用户环境 | **未验证（受阻塞）** |
| macOS / Linux 实机 | 需对应平台 | Linux 自动抓取启停已在 Ubuntu 验证；真实微信登录 **未验证** |

## 15. 关键决策

| 决策 | 原因 |
| --- | --- |
| 不用 tauri-plugin-log | 需求要求 tracing 为统一后端，双后端会割裂 |
| 不用 tauri-plugin-store | 配置需被 Rust 服务同步读取；自写原子 JSON 更可测 |
| 登录改为手动导入 JSESSIONID | 旧版 MITM 拦截不符合安全约束（见 AUTH_MIGRATION） |
| 删除 AI 模板兜底 | 禁止虚构活动；无素材不出稿 |
| 每次操作重新鉴权 | 无跨请求可变状态，取消与测试更简单 |
| 单任务串行提交 | 降低风控风险，简化进度语义 |
