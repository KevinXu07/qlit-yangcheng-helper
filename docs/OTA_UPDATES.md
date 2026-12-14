# OTA 更新（Tauri Updater）

V2 使用 Tauri 官方 updater 取代旧 Windows 版的 `update.json + SHA-256` 自定义协议。
旧清单（`https://api.kevinxu.cn/yangcheng/win/update.json`）只服务 1.x 客户端。

## 1. 当前状态

- 代码已接入 `tauri-plugin-updater`，支持运行时覆盖 endpoint、进度事件、
  安装与错误分类。
- **签名公钥仍是占位符**，因此 `update_check` 返回 `not_configured`，
  不会伪装成“已是最新”。发布前必须完成第 3 节。
- 默认 `createUpdaterArtifacts=false`，普通开发构建不需要签名私钥；
  发布构建通过 `src-tauri/tauri.updater.conf.json` 打开。

## 2. 客户端配置

`src-tauri/tauri.conf.json`：

```json
{
  "bundle": { "createUpdaterArtifacts": false },
  "plugins": {
    "updater": {
      "pubkey": "REPLACE_WITH_MINISIGN_PUBLIC_KEY",
      "endpoints": [
        "https://github.com/KevinXu07/qlit-yangcheng-helper/releases/latest/download/latest.json"
      ],
      "windows": { "installMode": "passive" }
    }
  }
}
```

运行时鉴权以 `src-tauri/src/commands/update.rs` 的 `UPDATER_PUBKEY` 常量为准
（通过 `UpdaterBuilder::pubkey` 注入）。发布时**两处都要替换**为同一公钥。

设置页可填写自定义 endpoint，必须为 HTTPS；留空则使用内置地址。
端点支持 Tauri 的 `{{target}}` / `{{current_version}}` 模板变量（可选）。

## 3. 生成签名密钥

```bash
# 只生成一次；私钥离线保存，绝不提交
corepack pnpm tauri signer generate -w ~/.tauri/qlit-yangcheng-helper.key
```

- 公钥：写入上面的 `pubkey` 与 `UPDATER_PUBKEY`。
- 私钥与密码：只放 CI Secret（`TAURI_SIGNING_PRIVATE_KEY`、
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`）或本地环境变量。
- `.gitignore` 已忽略 `*.key`、`.env*`。

## 4. 发布清单

静态 `latest.json` 示例（由 CI 的 release 任务生成或手动维护）：

```json
{
  "version": "2.0.1",
  "notes": "修复若干问题。",
  "pub_date": "2026-12-20T12:00:00Z",
  "platforms": {
    "windows-x86_64": {
      "url": "https://github.com/KevinXu07/qlit-yangcheng-helper/releases/download/v2.0.1/qlit-yangcheng-helper_2.0.1_x64-setup.exe",
      "signature": "<.sig 文件内容>"
    },
    "darwin-aarch64": {
      "url": "https://github.com/KevinXu07/qlit-yangcheng-helper/releases/download/v2.0.1/qlit-yangcheng-helper_aarch64.app.tar.gz",
      "signature": "<.sig 文件内容>"
    },
    "linux-x86_64": {
      "url": "https://github.com/KevinXu07/qlit-yangcheng-helper/releases/download/v2.0.1/qlit-yangcheng-helper_amd64.AppImage.tar.gz",
      "signature": "<.sig 文件内容>"
    }
  }
}
```

- `signature` 是 updater 工件旁的 `.sig` 文件内容（不是手工 SHA-256）。
- 不提供的平台可以省略对应 key。
- 清单与工件都必须使用公开 HTTPS 地址。

## 5. 构建与发布

```bash
# 本地/CI：带签名工件的发布构建
export TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/qlit-yangcheng-helper.key)"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
corepack pnpm tauri build --config src-tauri/tauri.updater.conf.json
```

1. 同步 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 的版本号。
2. 构建三平台产物（CI `.github/workflows/release.yml`）。
3. 上传安装包与 `.sig` 到 GitHub Release。
4. 更新 `latest.json` 并确保 `releases/latest/download/latest.json` 可访问。
5. 用户在“设置 → 自动更新”中检查、下载、安装。

## 6. 失败处理

| 情况 | 行为 |
| --- | --- |
| 未配置公钥 | `UPDATE_NOT_CONFIGURED`，提示查看本文档 |
| endpoint 非 HTTPS | `VALIDATION` |
| 网络失败 / 404 | `UPDATE_ERROR`，可重试 |
| 签名校验失败 | 插件拒绝安装，返回错误 |
| 下载中断 | 不安装，保留当前版本 |
| 已有更新在下载 | `UPDATE_ERROR`（并发锁） |

## 7. 与旧版差异

| 旧 Windows 自定义流程 | V2 |
| --- | --- |
| SHA-256 哈希比对 | minisign 签名验证 |
| 仅 exe 安装包 | NSIS / app.tar.gz / AppImage |
| 手动启动安装程序 | 插件下载并安装，重启生效 |
| 固定 URL | 可配置 endpoint + 模板变量 |
| 无 macOS/Linux | 跨平台 |
