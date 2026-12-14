# 迁移计划与执行记录（MIGRATION_PLAN）

> 状态日期：2026-12-14。只记录**实际完成**的事项；未验证项明确标注。

## Phase 1 — 旧仓库分析

| 交付物 | 状态 | 说明 |
| --- | --- | --- |
| `docs/LEGACY_ANALYSIS.md` | 完成 | Windows 仓库本地 clone；macOS 仓库通过 codeload zip 获取并逐文件阅读 |
| 协议梳理（lk、签名、封套、鉴权链） | 完成 | 与源码逐行对照 |
| AI 协议与解析逻辑 | 完成 | Chat/Responses、SSE、内容清洗 |
| 平台差异 | 完成 | 存储、更新、UI、抓取差异 |
| 风险与不可迁移项 | 完成 | MITM 凭据抓取列为阻塞 |

## Phase 2 — 工程初始化

| 交付物 | 状态 | 证据 |
| --- | --- | --- |
| Tauri 2 + Vue 3 + TS + Vite + Naive UI + Pinia | 完成 | `pnpm build` 通过 |
| 目录结构 | 完成 | 见 `ARCHITECTURE.md` §2 |
| 图标（PNG/ICO/ICNS） | 完成 | `scripts/generate-icons.mjs` 生成 |
| 权限能力 | 完成 | `capabilities/default.json` |
| 主题与设计规范 | 完成 | CSS 变量 + Naive 主题覆盖 |

## Phase 3 — 核心客户端与模型

| 交付物 | 状态 | 证据 |
| --- | --- | --- |
| `CampusClient` 鉴权链 | 完成 | `tests/mock_campus.rs` 鉴权链测试 |
| 学生/学期/类别/记录 | 完成 | 同上 |
| 提交 / 更新 | 完成 | mock 提交与重复提交测试 |
| `AiClient` Chat/Responses/模型 | 完成 | mock 测试（含 404 切换、超时、取消） |
| 内容解析与真实性校验 | 完成 | 单元测试 + 集成测试 |
| 配置读写 + 旧设置合并 | 完成 | `storage.rs` 单元测试 |

## Phase 4 — 安全存储、登录、记录任务、日志

| 交付物 | 状态 | 说明 |
| --- | --- | --- |
| keyring 凭据存储 + 内存降级 | 完成 | 真实系统钥匙串未做自动化测试（需人工环境） |
| 手动导入 session + 探活 + 保存 | 完成 | 依赖真实服务器，网络路径未在本机验证 |
| 凭据清除 | 完成 | 命令 + UI |
| 旧版凭据检测（不自动导入/删除） | 完成 | 单元逻辑；UI 提供显式导入按钮 |
| 填写计划（范围/周末/排除/覆盖/轮转） | 完成 | 8 项单元测试 |
| 任务取消 / 预览确认 / 重试 | 完成 | 取消与门控有单元测试；完整任务循环未做 E2E |
| tracing 日志 + 脱敏 + 导出 | 完成 | 单元测试（脱敏、缓冲上限、导出） |
| 自动抓取登录 | **阻塞** | 合规原因，返回 BLOCKED（见 AUTH_MIGRATION） |

## Phase 5 — 跨平台 UI

| 页面 | 状态 |
| --- | --- |
| 首页（状态/学期/任务/AI/最近日志） | 完成 |
| 账号（导入/校验/清除/学期/旧数据） | 完成 |
| 记录（范围/素材/已有记录编辑/进度/预览编辑/结果） | 完成 |
| AI（配置/模型/测试/提示词/预览） | 完成 |
| 日志（过滤/搜索/自动滚动/导出/清空） | 完成 |
| 设置（主题/更新/数据/关于） | 完成 |
| 键盘：Alt+1..6 导航 | 完成 |
| 加载 / 空 / 错误 / 运行态 | 完成（各页面均有） |

## Phase 6 — OTA 与 CI/CD

| 交付物 | 状态 | 说明 |
| --- | --- | --- |
| Tauri Updater 集成 | 完成 | 运行时 endpoint 覆盖、签名公钥门控 |
| 更新检查 / 下载进度 / 安装 | 完成 | 需真实公钥与清单后才能实机验证 |
| 签名私钥隔离 | 完成 | 仓库只有占位公钥；私钥由 CI Secret 注入 |
| GitHub Actions CI | 完成 | fmt/clippy/test/typecheck/vitest/build/三平台构建 |
| 发布工作流 | 完成 | tag 触发、可选签名、产物上传 |

## Phase 7 — 测试、审查、性能

| 项目 | 状态 | 结果 |
| --- | --- | --- |
| Rust 单元测试 | 通过 | 110 项 |
| Rust 集成测试（mock server） | 通过 | 11 项 |
| 前端 Vitest | 通过 | 7 项 |
| `vue-tsc --noEmit` | 通过 | — |
| `cargo fmt --check` | 通过 | — |
| `cargo clippy -D warnings` | 通过 | — |
| Windows Release 构建 | 通过 | 见 README「实测构建结果」 |
| 启动冒烟（Release exe） | 通过 | 启动 7 秒无崩溃；日志写入 `%LOCALAPPDATA%/…/logs` |
| 第二轮代码审查（2026-12-14） | 通过 | 修复 URL 主机校验、轮转序号错位、响应体上限、设置合并幂等、任务注册表清理、过期凭据清除、App 事件防重复绑定等 16 处问题；新增测试后共 110+11+7 项通过 |
| UI 布局（mock IPC 预览） | 通过 | 六页在浅/深主题下渲染正常；预览脚本验证后已移除 |
| 安装包体积 | 已测量 | exe 约 7.1 MiB；NSIS 约 2.7 MiB；MSI 约 3.6 MiB |
| 真实账号 E2E | **未验证** | 需要用户本人凭据与网络环境 |
| macOS / Linux 实机 | **未验证** | 需要对应平台机器 |

## Phase 8 — 文档

| 文档 | 状态 |
| --- | --- |
| README（构建、运行、隐私、限制） | 完成 |
| LEGACY_ANALYSIS / ARCHITECTURE / MIGRATION_PLAN / FEATURE_MATRIX | 完成 |
| AUTH_MIGRATION / MIGRATION / OTA_UPDATES | 完成 |
| 本地 Git 提交 | 完成（不推送远程） |

## 阻塞项

1. **自动登录抓取**：旧版依赖 MITM 拦截第三方应用流量；V2 不实现。
   需要学校提供正式 OAuth/授权接口后才能恢复自动化。
2. **真实账号验证**：自动化测试全部使用 mock；真实提交需用户自行验证一次。
3. **更新签名**：需要维护者生成 minisign 密钥对，替换
   `commands/update.rs` 与 `tauri.conf.json` 中的公钥，并配置 CI Secret。
4. **平台验证**：macOS ARM64、Linux x86_64/ARM64 需在对应平台构建与运行。

## 后续建议

- 在真实账号下跑一次「预览 → 单条提交」；确认 `RemoteAnswer` 响应与 mock 一致。
- 为填写循环补一个可注入事件总线的 E2E 测试，覆盖“预览确认后提交”的完整路径。
- macOS 使用 Keychain 首次授权流程做一次人工验证。
