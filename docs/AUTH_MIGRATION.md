# 凭据获取与安全边界（AUTH_MIGRATION）

获取登录凭据有两种方式：**自动抓取**（本机临时代理）与**手动导入**。
自动抓取在 Windows、macOS 与 Linux 上实现。Linux 需要 GNOME 或 KDE Plasma
的系统代理管理工具；两者都不可用时返回明确错误，并提示改用手动导入。

## 1. 自动抓取怎么工作

1. 用户在账号页确认后，应用生成一个本地 CA（`QLIT Capture CA`），
   私钥保存在应用数据目录 `mitm/ca.key.pem`（Unix 下 0600）。
2. 把 CA 安装到当前用户信任库（Windows：`certutil -addstore Root`；
   macOS：先解析 `security login-keychain` 返回的带引号路径，再
   `security add-trusted-cert -r trustRoot` 写入登录钥匙串的用户信任设置。
   系统可能弹出确认框；Linux：用 `certutil` 写入 `~/.pki/nssdb`，供
   Chromium / 微信 Linux 使用。若当前是 root，或图形会话里有可用的
   PolicyKit 代理，再同步写入系统证书库：Debian/Ubuntu 用
   `update-ca-certificates`，Fedora/Arch 用 `update-ca-trust`。
   NSS 成功而系统库未能更新时继续抓取，并在日志中说明只更新了一处）。
3. 快照当前系统代理（及 Windows 的 WebView2 环境变量），
   写入恢复快照 `capture-state.json`，再把系统代理设为 `127.0.0.1:<随机端口>`，
   Windows 同时给 WebView2 加 `--proxy-server` 参数。Linux 会同时处理
   已检测到的 GNOME（`org.gnome.system.proxy*`）与 KDE（`kioslaverc`）设置。
4. 用户完全退出微信（含托盘）后重新打开，在微服务里完成登录；
   代理只对 `pass.qlit.edu.cn` 做 TLS 解密，并校验其请求 Cookie 中的
   `JSESSIONID`，校验通过才结束抓取。其他域名走原始 TCP 直通，不解密。
5. 结束或取消后恢复代理与环境变量、移除系统信任库中的抓取证书、清快照。

抓取不到时最多等 300 秒（前端可停）。若微信里残留旧 Cookie 校验失败，
代理继续等待，不会误存。

## 2. 为什么这样设计（相对旧版 mitmproxy 方案的收敛）

旧版捆绑 mitmproxy 并做全量解密。本版改为 Rust 原生实现，范围收敛为：

| 旧版 | 本版 |
| --- | --- |
| 捆绑 mitmproxy 二进制（+Python 运行时） | 无外部二进制，单 exe |
| 解密途径流量 | 只解密 `pass.qlit.edu.cn`，其余直通 |
| CA 长期保留在信任库 | 结束/取消后移除；设置页可随时清除 |
| 凭据文件另行落盘 | 只写系统安全存储，日志只记状态 |

仍需用户注意：装 CA 与改系统代理是系统级副作用，所以必须用户显式确认、
全程可取消、异常退出后下一次启动会自动按快照恢复。

## 3. 手动导入（兜底）

1. 在自己的浏览器里登录 `pass.qlit.edu.cn`。
2. 开发者工具 → Cookies → 复制 `JSESSIONID`。
3. 在账号页粘贴（纯值或整段 `JSESSIONID=...` 均可），应用探活通过后存钥匙串。

## 4. 凭据存储

| 平台 | 后端 |
| --- | --- |
| Windows | Credential Manager（当前用户） |
| macOS | 登录钥匙串 |
| Linux | Secret Service；不可用时仅内存，不回落明文 |

## 5. 旧版数据：只检测，不自动处理

| 旧数据 | V2 行为 |
| --- | --- |
| `~/.campus_auth/session.txt` | 只检测；用户点击导入后才读取、校验、存钥匙串；不删文件 |
| `~/.campus_auth/settings.json` | 合并非敏感键（仅新版设置不存在时合并一次） |
| 其中明文 `ai_key` | 只提示，不自动导入 |
| `session.dpapi` / `ai_key.dpapi` | 只提示，不解密 |

## 6. 验证状态

代理核心（CONNECT 直通、qlit 域名解密转发、Cookie 捕获与校验门控）有
自动化测试；Windows 已于 2026-12-15 在真实微信登录环境端到端验证通过
（h2 解密 + 重定向透传 + 链式原代理）。macOS 钥匙串路径解析已在本机复现并修正；
真实微信登录抓取仍需用本人账号再走一遍。Linux 已在 Ubuntu 环境验证
GNOME 代理快照/应用/恢复与 NSS 证书安装/删除；真实微信 Linux 登录仍需实机确认。
无 GNOME/KDE 代理工具、无 `certutil`、或非图形会话无法提权时，应改用手动导入。
