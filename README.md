# QLIT 养成教育助手（V2）

齐鲁理工学院校园系统养成教育记录的跨平台桌面客户端。使用 **Tauri 2 + Rust + Vue 3**
从旧的 WinUI 3 / Flet 两个仓库重构而来，Windows、macOS、Linux 共用一套源码。

> 个人学习项目，不代表齐鲁理工学院官方立场。请只使用本人账号，并遵守学校规定、
> 平台条款与适用法律。

## 功能

- 账号：自动抓取（Windows/macOS/Linux，本地代理仅解密学校域名）或手动导入本人 `JSESSIONID`，校验后保存到系统安全存储。Linux 需要 GNOME 或 KDE Plasma 系统代理，以及 `certutil`（`libnss3-tools`）
- 学期：读取学生、当前学期、好习惯类别与已填记录
- 记录：日期范围、类别轮转/固定/子集、跳过周末、排除日期、覆盖已有记录
- 素材：逐日或共享的真实活动素材；AI 只润色，不虚构
- 预览：提交前逐条确认，可编辑文本；可随时停止任务
- 历史：工作台查看本学期已填记录，支持关键字/类别筛选、展开正文与复制
- AI：OpenAI Chat Completions / Responses / 兼容服务，自定义 Base、模型、Key、提示词、字数
- 日志：tracing 统一后端，内存 2000 条 + 每日文件 + 导出，自动脱敏
- 更新：Tauri Updater（签名验证），支持自定义更新地址、进度与失败提示
- 养成教育线上：制定计划（可按自选好习惯与行为记录 AI 填写草稿）、养成活动（富文本 + 图片上传）、学生自评、养成成绩明细
- UI：沉浸式标题栏、浅色/深色/跟随系统，`Alt+1..4` 导航

## 与旧版的关键差异

| 项目 | 旧版 | V2 |
| --- | --- | --- |
| 运行时 | WinUI/.NET + Python + mitmproxy / Flet | 单一 Rust 二进制 + 系统 WebView |
| 凭据获取 | mitmproxy 拦截微信 OAuth | **Rust 原生本地代理**（仅解密 pass.qlit.edu.cn，结束恢复并移除证书） |
| 凭据存储 | DPAPI 文件 / 明文 session.txt | Credential Manager / Keychain / Secret Service |
| 内容生成 | AI 失败时用模板虚构活动 | 无素材不出稿；AI 仅润色真实素材 |
| 日志 | 自写面板 | tracing + 脱敏 + 文件轮转 |
| 更新 | 自定义 JSON + SHA-256 | Tauri Updater + 签名 |

自动抓取的边界、恢复机制与未验证项见 [docs/AUTH_MIGRATION.md](docs/AUTH_MIGRATION.md)。

## macOS 安装说明

当前发布包没有 Apple Developer ID，也没有公证。构建配置使用 `bundle.macOS.signingIdentity = "-"`，对 `.app` 做 ad-hoc 签名并封印资源。在本机 macOS 26 上，给这份封印后的包加上隔离属性再打开时，Gatekeeper 提示无法验证开发者，**系统设置 → 隐私与安全性** 里出现了 **Open Anyway**。

v2.0.1 发布包只有链接器签名、资源未封印。同样加上隔离属性后，对话框是“已损坏 / 移到废纸篓”，隐私与安全性里没有 Open Anyway。

要让普通用户双击即可打开、不再经过“仍要打开”，必须使用付费 Apple Developer 账号的 **Developer ID Application** 证书签名，并完成公证与 staple。仓库 Secrets 需要配置：

- `APPLE_CERTIFICATE` / `APPLE_CERTIFICATE_PASSWORD` / `APPLE_SIGNING_IDENTITY`
- `APPLE_ID` / `APPLE_PASSWORD` / `APPLE_TEAM_ID`

未配置这些 Secrets 时，发布流程会继续 ad-hoc 签名，不会改用空身份。

## 开发环境

| 工具 | 版本 |
| --- | --- |
| Node.js | ≥ 20 |
| pnpm | 9.15.4（通过 corepack） |
| Rust | stable ≥ 1.88 |
| 系统依赖 | Windows：WebView2（Win10/11 自带）；macOS：Xcode CLT；Linux：`libwebkit2gtk-4.1-dev` 等；Linux 自动抓取另需 `libnss3-tools`，以及 GNOME `gsettings` 或 KDE `kwriteconfig` |

```bash
corepack enable
pnpm install

# 前端开发（浏览器中仅 UI，无后端）
pnpm dev

# 桌面开发（自动启动 Vite + Tauri）
pnpm tauri dev

# 构建
pnpm build                 # 类型检查 + 前端产物
pnpm tauri build           # 桌面安装包
pnpm tauri build --no-bundle   # 仅可执行文件

# 检查
pnpm typecheck
pnpm test
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

## 实测构建结果（Windows x86_64，Release）

| 项目 | 结果 |
| --- | --- |
| `cargo fmt --check` | 通过 |
| `cargo clippy --all-targets -D warnings` | 通过 |
| Rust 单元测试 | 161 项通过 |
| Rust 集成测试（wiremock） | 12 项通过 |
| 前端 `vue-tsc --noEmit` | 通过 |
| 前端 Vitest | 7 项通过 |
| 可执行文件 | 约 8.8 MiB（`target/release/qlit-yangcheng-helper.exe`） |
| NSIS 安装包 | 约 4.0 MiB |
| MSI 安装包 | 约 5.0 MiB |


Windows Release 已做启动冒烟（启动 7 秒无崩溃、日志正常写入）；六个页面在 mock IPC
预览下完成浅色/深色布局检查（界面为原生设置式紧凑布局）。尚未在真实学校账号、macOS 或 Linux 上运行验证，详见
[docs/FEATURE_MATRIX.md](docs/FEATURE_MATRIX.md)。

## 项目结构

```text
src/                 Vue 3 前端（api / components / layouts / views / stores / types）
src-tauri/src/       Rust 后端
  commands/          薄命令层
  records/           填写计划与任务编排
  campus/            鉴权链与校园接口
  ai/                AI 客户端、解析、提示词
  auth/              登录态服务
  storage.rs         设置与旧版检测
  secrets.rs         keyring + 内存保险库
  logging.rs         tracing 后端与脱敏
  tasks.rs           任务注册表与预览门控
  platform/          Windows / macOS / Linux 差异
docs/                分析、架构、迁移、功能矩阵、OTA
scripts/             图标生成
.github/workflows/   CI 与 Release
```

## 数据与隐私

| 数据 | 位置 | 保护 |
| --- | --- | --- |
| 设置 | 应用数据目录 `settings.json` | 无敏感字段 |
| session | 系统凭据库 | OS 用户隔离 |
| AI Key | 系统凭据库（可选） | OS 用户隔离 |
| 日志 | 应用日志目录 | 写入前脱敏 |

- 凭据不进入日志、配置、事件、命令行或前端持久化。
- AI 请求只包含主题、日期与素材，不包含校园凭据。
- 安全存储不可用时（如无 D-Bus 的 Linux），凭据仅驻留内存，界面明确提示，
  **不会回退到明文文件**。

## 已实现 / 未验证 / 阻塞

- 已实现并有自动化测试：鉴权链、记录解析、提交/更新协议、日期计划、类别轮转、
  AI 协议与解析、取消/超时、重复提交识别、日志脱敏、设置读写、前端工具。
- 已实现但需真实环境验证：真实账号提交、系统钥匙串持久化、AI 服务连通性、
  更新下载安装、窗口 UI 交互。
- 未验证：macOS 与 Linux 下自动抓取的真实微信登录流程；OTA 正式发布（需要维护者生成
  minisign 密钥并配置 CI Secret，见 [docs/OTA_UPDATES.md](docs/OTA_UPDATES.md)）。
- 未验证平台：macOS、Linux 需在对应机器构建与运行。

## 文档

- [docs/LEGACY_ANALYSIS.md](docs/LEGACY_ANALYSIS.md) — 旧仓库与协议分析
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — 架构、错误模型、安全边界
- [docs/MIGRATION_PLAN.md](docs/MIGRATION_PLAN.md) — 阶段与状态
- [docs/FEATURE_MATRIX.md](docs/FEATURE_MATRIX.md) — 功能矩阵与验证情况
- [docs/MIGRATION.md](docs/MIGRATION.md) — 代码级迁移对照
- [docs/AUTH_MIGRATION.md](docs/AUTH_MIGRATION.md) — 凭据安全边界
- [docs/OTA_UPDATES.md](docs/OTA_UPDATES.md) — 签名与发布流程

## 许可证

GPL-3.0，见 [LICENSE](LICENSE)。第三方依赖仍遵循各自许可证。

Copyright (C) 2026 KevinXu07
