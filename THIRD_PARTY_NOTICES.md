# 第三方组件与许可证

本项目整体采用 GPL-3.0（见 `LICENSE`）。以下为主要第三方组件，均为 GPL 兼容的
宽松许可证。发布二进制时请保留各自的许可证文本（Cargo / npm 依赖树中自带）。

## Rust

| 组件 | 用途 | 许可证 |
| --- | --- | --- |
| Tauri 2 / tauri-build | 桌面壳、IPC、打包 | MIT OR Apache-2.0 |
| tauri-plugin-updater / single-instance / opener | 更新、单实例、打开链接 | MIT OR Apache-2.0 |
| Tokio / tokio-util | 异步运行时、取消令牌 | MIT |
| reqwest / hyper / rustls | HTTP 客户端与 TLS | MIT OR Apache-2.0 / ISC |
| serde / serde_json | 序列化 | MIT OR Apache-2.0 |
| chrono | 日期时间 | MIT OR Apache-2.0 |
| thiserror | 错误类型 | MIT OR Apache-2.0 |
| tracing / tracing-subscriber | 日志 | MIT |
| keyring | 系统凭据存储 | MIT OR Apache-2.0 |
| md-5 / hex | 签名算法 | MIT OR Apache-2.0 |
| regex / rand / url / parking_lot | 通用工具 | MIT OR Apache-2.0 |
| wiremock / tempfile（仅测试） | mock server、临时目录 | MIT / MIT OR Apache-2.0 |

## 前端

| 组件 | 用途 | 许可证 |
| --- | --- | --- |
| Vue 3 / Vue Router / Pinia | UI 框架与状态 | MIT |
| Naive UI | 组件库 | MIT |
| lucide-vue-next | 图标 | ISC |
| Vite / Vitest | 构建与测试 | MIT |
| TypeScript | 类型系统 | Apache-2.0 |
| @tauri-apps/api / plugin-opener | 前端 IPC | MIT OR Apache-2.0 |

## 系统组件

| 组件 | 平台 | 说明 |
| --- | --- | --- |
| WebView2 Runtime | Windows | 系统组件，随 Windows 10/11 提供 |
| WebKitGTK | Linux | 发行版包，LGPL |
| 系统钥匙串 | 全平台 | 操作系统能力 |

## 已移除的旧依赖

Python、requests、mitmproxy、PyInstaller、.NET / WinUI 3、Flet / Flutter 引擎
均不再包含。旧版 `THIRD_PARTY_NOTICES.md` 中的对应条目不再适用于 V2。

## 字体与插画素材（济南校区试用版）

| 素材 | 来源 | 许可证 |
| --- | --- | --- |
| Barlow SemiCondensed SemiBold (`src/assets/fonts/`) | 济南校区试用版 assets/fonts | SIL Open Font License 1.1（全文见同目录 `Barlow-OFL.txt`） |
| 校园昼夜插画 `src/assets/campus/*.webp` | 济南校区试用版 assets/campus | 随试用版以 GPL-3.0 分发（见其 LICENSE） |
