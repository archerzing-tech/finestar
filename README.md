# FineStar

FineStar 是一个基于 Strata 和 Tailscale 的 LLM 推理引擎。它负责推理并提供大模型访问的推理服务，并借助 Tailscale 实现本地和远程访问。界面支持简体中文与 English。

当前仓库是**最小 MVP**：本机网关、运行编排、计量看板、模型库与下载、Tailscale / Strata 一键安装与更新检查、CLI、Tauri 2 桌面外壳与全部页面已可用。

远程访问直接监听 Tailnet `100.x` 地址，不依赖 Tailscale Serve；「远程」页提供一键流程：安装 Tailscale、登录、启动模型服务、开启远程访问与防火墙放行，失败时自动调用本地模型给出诊断。Windows 防火墙默认只做诊断并给出复制命令，通过 UAC 确认后才放行端口。

## 界面预览

以下截图使用示例数据展示界面（实际运行时显示本机真实状态）。

| 总览 | 看板 |
|---|---|
| ![总览](docs/screenshots/overview.png) | ![看板](docs/screenshots/board.png) |

| 模型 | 远程 |
|---|---|
| ![模型](docs/screenshots/models.png) | ![远程](docs/screenshots/remote.png) |

| 连接 | 活动 |
|---|---|
| ![连接](docs/screenshots/connect.png) | ![活动](docs/screenshots/activity.png) |

![设置](docs/screenshots/settings.png)

## 目录

| 路径 | 内容 |
|---|---|
| `crates/core` | 领域模型、配置、状态机、网关、计量（SQLite）、实时指标、运行编排、Strata / Tailscale Provider、本机控制 HTTP 接口 |
| `crates/cli` | `finestar` CLI 与后台控制进程 |
| `crates/agent` | Linux 用户守护进程占位（后续） |
| `apps/desktop` | React + TypeScript + Vite 前端（D1 仪器台视觉）；构建产物在 `apps/desktop/dist` |
| `apps/desktop/src-tauri` | Tauri 2 桌面外壳（内嵌控制服务并打开本机界面） |
| `design/`、`design-demos/` | 设计基线、令牌与原型（`dir-1.html` 为 UI 基线） |
| `docs/` | 产品、架构、UI 设计与落地计划（`docs/05-implementation-plan.md`） |

## 快速开始

```bash
# 1. 构建 Rust 二进制
cargo build -p finestar -p finestar-desktop

# 2. 构建前端（使用镜像源）
cd apps/desktop
npm install --registry=https://registry.npmmirror.com --no-audit --no-fund
npm run build
cd ../..

# 3. 启动后台控制进程并打开本机界面
./target/debug/finestar daemon start
open http://127.0.0.1:18499

# 或者启动桌面外壳（同样会内嵌控制服务）
./target/debug/finestar-desktop
```

启动服务前，在「设置」或「模型」页填入模型名称、模型文件路径和 Strata 可执行文件，然后回到「总览」点击「启动服务」。

## CLI

```bash
finestar up | down | status [--json]
finestar stats [--range today|24h|7d|30d] [--json]
finestar logs [--limit N] [--json]
finestar connect [--json]
finestar share <on|off|status>
finestar apikey <status|show|enable|disable|rotate>
finestar daemon <start|stop|status>
```

数据目录默认是 macOS `~/Library/Application Support/FineStar`、Linux `~/.local/share/finestar`、Windows `%APPDATA%\FineStar`，可用 `FINESTAR_DATA_DIR` 覆盖。控制接口端口默认 `18499`，可用 `FINESTAR_HTTP_PORT` 覆盖。

跨平台说明：CLI 后台控制通道使用本机回环 TCP（令牌写入数据目录 `control.json`）；Windows 下启动 Strata、Tailscale、后台进程与注册表操作均使用无窗口模式，不会弹出控制台窗口。桌面外壳支持托盘、单实例、关闭到托盘与登录自启动（macOS LaunchAgent / Linux XDG autostart / Windows 当前用户 Run 键）。

## 验证

```bash
cargo test --workspace
cd apps/desktop && npm run build
```

## 最小 MVP 暂不包含

- Tailscale Funnel 公网入口
- 系统密钥链（当前密钥存于数据目录 `secrets.json`，Unix 下权限 `0600`）
- 打包签名、自动更新、Linux systemd / 守护进程
