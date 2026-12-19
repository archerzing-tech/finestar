# 02 架构设计

## 1. 总览

```mermaid
flowchart TB
  subgraph Remote["远程设备 · 同一 tailnet（手机 / 笔记本 / 另一台电脑）"]
    RA["任意 OpenAI / Anthropic 兼容客户端"]
  end

  subgraph Host["主机 · FineStar Desktop（macOS / Windows）或 Linux Agent"]
    UI["桌面 UI · Tauri 2 WebView"]
    subgraph Core["finestar-core · Rust"]
      GW["FineGateway · Axum<br/>本机入口 127.0.0.1:G<br/>远程入口 127.0.0.1:RG（或 100.x:G）"]
      RM["Inference Provider<br/>v1: Strata Adapter"]
      TP["Tunnel Provider<br/>v1: Tailscale"]
      TEL["Telemetry<br/>计量 · 采样 · 聚合"]
      MDL["ModelStore + DownloadManager<br/>目录 · 评分 · 镜像 · 校验 · 安装"]
      DB[("SQLite<br/>请求元数据 + 模型注册表 + 看板聚合")]
    end
    KC[("OS Keychain / 安全存储")]
    AS["登录项 / 启动项<br/>systemd --user"]
    LOG[("滚动结构化日志<br/>按来源分离 · 脱敏")]
    TS["tailscaled<br/>Serve / 手动 Funnel 入口 或 100.x 绑定"]
    STRATA["Strata 服务进程<br/>127.0.0.1:S"]
    ENGINE["Strata Engine<br/>Metal / CUDA / HIP"]
    FILES[("引擎包与模型文件")]
  end

  LOCAL["本机应用 / 编码 Agent"] -->|"http://127.0.0.1:G"| GW
  RA -->|"WireGuard；Funnel 开启时为公网 HTTPS"| TS
  TS -->|"tailscale serve 转发到 RG 或直连 G"| GW
  UI <-->|"Tauri IPC（命令 + 事件）"| Core
  GW -->|"仅白名单推理路由<br/>注入内部密钥 · 127.0.0.1:S"| STRATA
  GW -->|"每次请求的元数据"| TEL
  TEL --> DB
  STRATA --> ENGINE
  ENGINE --> FILES
  RM -->|"CLI 白名单 + HTTP 探测"| STRATA
  MDL -->|"签名目录 · 多镜像 · Range 分片 · 校验"| CATALOG["模型目录与镜像<br/>HTTPS"]
  MDL -->|"只读 --plan 校验 + 注册 revision"| STRATA
  MDL -->|"模型文件 revision"| FILES
  TP -->|"status / 专用 serve 入口"| TS
  AS -->|"登录时启动（可选服务自启）"| UI
  Core -->|"app / gateway / strata / tailscale / updater / autostart"| LOG
  Core <--> KC
  Core --> DB
```

**六条边界：**

1. **Strata 只监听回环**：外部永远不直接连接 Strata；管理、监控、控制接口不进入 tailnet。
2. **FineGateway 是唯一用户可见入口**：本机与远程使用同一个根地址格式；远程由 Tailscale 带进来。本机与远程使用两个独立监听，用于如实区分流量来源，而不是解析 IP 猜测。
3. **Provider 隔离上游**：Strata 与 Tailscale 都必须经过 `InferenceProvider` / `TunnelProvider`，Core 领域层、网关协议、UI 与数据库不依赖它们的内部字段或私有状态文件。
4. **升级先协商、后切换**：上游版本变化时先探测能力清单，兼容则运行，部分缺失则降级，未知版本不静默启动；运行时按版本并存并保留回滚。
5. **观测是一等数据面**：每次请求只写元数据与计量，不写正文；看板读取本机聚合表，不要求开启 Strata 的 API Monitor；日志按来源与稳定事件码记录，同样脱敏。
6. **UI 只是 Core 的客户端**：WebView 不直接发起推理请求，不存储密钥；所有网络、控制与统计查询由 Rust Core 完成。

## 2. 组件职责

| 组件 | 语言/形态 | 职责 | 不负责 |
|---|---|---|---|
| 桌面壳 `apps/desktop` | Tauri 2 + React/TS | 导航、展示状态、收集输入、托盘与窗口 | 进程控制、密钥、HTTP 代理 |
| `finestar-core` | Rust 库 | 服务状态机、Provider 编排、FineGateway、Key 管理、事件总线、Telemetry、SQLite | 具体 UI |
| `finestar-agent` | Rust 二进制（Linux） | 以用户守护进程运行 Core，提供本地 IPC | 桌面窗口 |
| `finestar` CLI | Rust 二进制（Linux） | 调 agent / 一次性诊断、统计与客户端测试；`--json` 输出 | 自己另写一套状态逻辑 |
| `InferenceProvider` | Core trait；v1 实现为 Strata Adapter | 能力探测、计划、启动/停止、健康、指标、模型与运行时版本管理；向上暴露规范化能力，不泄露上游私有字段 | 远程发布、用户 API Key、UI |
| `TunnelProvider` | Core trait；v1 实现为 Tailscale Provider | 探测、发布、撤销、地址与入口健康；隔离 CLI 版本差异与 Serve/Funnel 行为变化 | 推理网关、ACL 管理、Tailscale 登录 |
| `MetricsSource` | Core trait + Strata 指标映射 | 把 `/metrics`、`/slots` 等上游指标映射为规范化时序；缺失字段返回 `null` | 自行推测未知指标 |
| ModelStore / DownloadManager | `core` 内模型子系统 | 目录与验签、硬件适配评分、镜像与代理、分片续传、校验、原子安装、注册表、配额与清理、下载事件 | 推理、加载模型、修改用户目录外文件 |
| Telemetry | `core` 内异步管线 | 请求计量、来源归属、会话归并、健康采样、小时/天聚合、保留与清理 | 保存提示词/回答正文 |
| Logging | `core` 内 tracing 管线 | 结构化事件、事件码、脱敏、轮转、崩溃日志、诊断包 | 记录正文、密钥、认证头 |
| Autostart | `core` + 平台适配 | 登录项/启动项注册与检测、登录时启动顺序、失败可见性、Linux systemd 用户单元 | 提权安装系统服务、静默修改系统设置 |
| Strata 运行时 | 上游组件（可升级，预留替换） | 引擎下载与校验、模型加载、推理、OpenAI/Anthropic API、`/metrics`、`--plan` 只读校验 | 远程发布、应用层 API Key、模型目录与下载、UI |
| Tailscale | 系统服务（用户自行升级） | tailnet 组网、MagicDNS、Serve、Funnel、ACL、WireGuard | 推理网关、API Key |
| FineGateway | `core` 内 Axum 服务 | 双入口、路由白名单、可选 API Key、SSE 透传、内部密钥注入、请求计量、限额 | 管理接口、提示词存储、模型路由 |

## 3. 数据面：端口与请求链路

### 3.1 端口约定

| 符号 | 默认 | 绑定 | 说明 |
|---|---|---|---|
| `G` | `18400` | `127.0.0.1` | FineGateway 本机入口；仅本机应用使用；被占用时向上探测并持久化，UI 显示实际值 |
| `RG` | `18401` | `127.0.0.1`（Serve / Funnel 模式）；直连回退时改为 `100.x:G` | FineGateway 远程入口；同一个请求处理器，但固定标记来源为远程。Serve 与 Funnel 都转发到这里 |
| `S` | 每次启动分配 | `127.0.0.1` | Strata 内部端口；仅 Core 与 Gateway 使用 |
| `RS` | `8443`（优先 443；被占用时从 8443、10000 起探测空闲端口并持久化，或由用户指定） | Tailscale Serve 管理的 HTTPS 入口 | 仅 tailnet 可达；界面始终显示实际根地址（带端口）；属于 FineStar 专用端口，绝不重置其他 Serve 配置 |
| `R` | 无本地端口 | 无 | 远程客户端不需要本地转发进程 |

两个入口共享路由、鉴权和计量实现，但使用独立监听与 handler 上下文，因此看板可以准确区分“本机 / Tailscale / 公网”，不需要根据源 IP 猜测。`RG` 被占用时同样向上探测并持久化。Funnel 开启后，经该入口的请求统一记为“公网入口”，不尝试区分请求实际来自 tailnet 还是公网。

### 3.2 本机请求

```text
本机应用 → http://127.0.0.1:G/v1/chat/completions
        → FineGateway 本机入口（Key 关闭则跳过校验；开启则校验）
        → http://127.0.0.1:S/v1/chat/completions（内部密钥）
        → Strata Engine
```

### 3.3 远程请求

```mermaid
sequenceDiagram
  participant App as 远程客户端（手机 / 笔记本）
  participant TS as Tailscale（Serve / Funnel / 直连）
  participant GW as FineGateway 远程入口<br/>127.0.0.1:RG 或 100.x:G
  participant ST as Strata Server
  App->>TS: POST https://host.tailnet.ts.net:8443/v1/chat/completions
  TS->>GW: 转发至 127.0.0.1:RG（或直连 100.x:G）
  GW->>GW: 标记来源 → 路由白名单 → 可选 API Key 校验
  GW->>GW: 请求计量（字节、模型、端点、会话）
  GW->>ST: 注入内部密钥，转发到 127.0.0.1:S
  ST-->>GW: SSE 流（被动解析 usage）
  GW-->>TS: 逐块 flush，不缓冲
  TS-->>App: 流式响应
  GW->>GW: 完成计量（Token、TTFT、耗时、状态）
```

- API Key 关闭时，网关忽略 `Authorization` / `x-api-key`（客户端为满足 SDK 校验可填 `not-needed`）。
- API Key 开启时，网关先校验再从请求中移除客户端 Key，绝不会把用户 Key 转发给 Strata。
- 客户端断开连接时，网关取消上游请求；Strata 是否立即释放引擎槽位以其行为为准，网关不伪造“已取消”，计量中记为“流中断”而不是成功。
- 远程入口只存在于远程开关开启且服务可用期间；Tailscale 断开时入口监听关闭，已建立连接按超时结束。

### 3.4 FineGateway 路由

| 方法 | 路径 | 代理到 Strata | 说明 |
|---|---|---|---|
| GET | `/v1/models` | 是 | 连接测试、列出模型 |
| GET | `/v1/models/{id}` | 是 | 模型详情 |
| POST | `/v1/chat/completions` | 是 | OpenAI Chat，流式/非流式、工具调用 |
| POST | `/v1/responses` | 是 | OpenAI Responses（无状态），Codex CLI 等使用 |
| POST | `/v1/messages` | 是 | Anthropic Messages，流式/非流式 |
| * | 其他所有路径 | 否 | 404，不提供目录、调试或管理入口 |

待 M0 验证后决定是否加入白名单：`POST /v1/embeddings`（示例模型库含嵌入模型 `bge-m3`）与 `POST /v1/messages/count_tokens`（Anthropic SDK）。若 Strata 不支持嵌入接口，则从推荐与示例中移除嵌入模型，并在文档写明网关只代理生成接口。

明确**不代理**：`/health`、`/metrics`、`/props`、`/status`、`/slots*`、`/api-monitor`、`/api/requests`、`/mcp`、`/settings`、`/load`、`/unload`、`/v1/load`、`/v1/unload`、`/v1/status`、`/v1/vram`。这些由本机 Core 直接访问（回环 + 内部密钥）。

实现约束：

- 精确匹配方法与路径，拒绝路径穿越、双重编码与未知方法。
- 移除 hop-by-hop 头；不添加 CORS 放行头（远程默认不允许浏览器跨域调用；命令行与桌面客户端不受影响）。本机工具不经过浏览器访问网关。
- 请求体默认上限 32 MiB（可配置），连接超时保护；SSE 响应不设总时长超时；禁止压缩缓冲。
- 不记录请求/响应正文；只记录元数据（时间、来源类别、端点、状态码、字节数、Token、时长、首字节时间、是否完成）。错误日志同样不写提示词与认证头。
- 保留上游错误语义；网关自身错误使用统一 JSON，便于客户端识别 401。
- 每个响应带 `x-finestar-request-id`，错误 JSON 同样包含 `request_id`；日志、活动页与看板事件用同一 ID 关联。该 ID 不含客户端信息，可安全复制给他人排查。

### 3.5 API Key 实现

- 生成：32 字节随机数，Base64URL，前缀 `fsk_`；存原始值于系统密钥链，同时 SQLite 只存哈希用于快速校验；界面可按需显示/复制。
- 校验：开启时，同时接受 `Authorization: Bearer <key>` 与 `x-api-key: <key>`；常量时间比较；失败返回 401 并带清晰错误信息。
- 变更：通过 `ArcSwap` 热更新配置，立即生效；开启时自动生成密钥，轮换即替换旧密钥，关闭即取消校验。
- 本地和远程统一规则；网关不区分来源放行。Funnel 不改变校验规则；它只影响可达范围，开启确认流程见 §4.4。
- 这不是多租户系统：v1 一把活动密钥，不支持按设备撤销或计费；需要单独撤销时使用 Tailscale ACL 或关闭远程入口。

## 4. Tailscale Provider

### 4.1 目标

把 FineGateway 以“只对 tailnet 可见”的方式发布出去，并让 UI 能如实显示当前是否可达、通过什么地址、为什么不可达。

### 4.2 状态与检测

通过定位 `tailscale` CLI 并调用 JSON 输出完成检测（macOS 需兼顾 App 包内 CLI 路径）：

| 检测项 | 来源（示例） | 用途 |
|---|---|---|
| 安装与版本 | 定位可执行文件（macOS 需覆盖独立版与 App 内路径）、`version` | 缺失时展示安装步骤；版本变化时重新探测能力 |
| 登录与在线 | `tailscale status --json`（BackendState、Self.Online、Peer 列表） | 判断能否发布，展示 tailnet 名称 |
| 本机标识 | `Self.DNSName`、`tailscale ip -4` | 生成远程根地址 |
| Serve 能力 | `serve --help` / `serve status --json` 的字段探测 | 判断是否支持按端口创建、查询、撤销，以及 JSON 结构 |
| Funnel 能力 | `funnel --help`、tailnet 侧权限 | 决定高级开关是否可用；不满足时解释原因 |
| 版本变化 | 定期重新读取 `version` 与 `status --json` | Tailscale 升级后自动重新协商，不沿用旧的解析结果 |

检测失败不是“远程关闭”，而是具体的不可用原因：`未安装`、`未登录`、`Tailscale 未运行`、`无法读取状态`、`当前版本不支持所需 Serve 操作`。

**版本与能力策略**

- 不解析人类可读文本作为契约；只使用 `--json` 与帮助信息中的命令/flag 存在性。JSON 字段按“已知字段可选、未知字段忽略”解析。
- 维护已验证的 Tailscale 版本区间；区间内按同一适配器处理，区间外先进入“未验证”状态：仍可尝试发布，但 UI 明确标注，失败只影响远程，不影响本机推理。
- Tailscale 升级由用户完成。Provider 在检测到版本或 JSON 结构变化时，重新读取状态、重新发布 FineStar 自己的入口，并清理旧条目；不假设旧端口/旧字段继续有效。
- 不自动执行 `tailscale up/down`，不修改 ACL，不保存 Tailscale 凭据。App 重启后按持久化的入口意图重建。

### 4.3 三种暴露模式

**模式 A：Tailscale Serve（优先）**

- 在空闲的 HTTPS 端口（从 8443 起探测，或用户指定）建立 FineStar 专属入口，转发到 `http://127.0.0.1:RG`。
- 远程根地址：`https://<MagicDNS 名>:<端口>`。例如 `https://home-mac.tailxxxx.ts.net:8443`。
- 优点：HTTPS 证书由 Tailscale 提供；只对 tailnet 开放；不需要额外入站监听或修改防火墙；地址以稳定域名呈现。
- 前提：tailnet 管理后台启用了 HTTPS 证书。未启用或命令失败时自动回退到模式 B，并在 UI 解释原因。
- 所有权：Core 在数据库中记录 FineStar 创建的端口/入口；关闭时只撤销自己的条目，绝不调用 `tailscale serve reset` 或改动其他端口的配置。M0 验证当前版本 Serve 配置的增删命令是否可精确到端口。

**模式 B：Tailnet 直连（回退）**

- 远程入口监听本机 Tailscale IPv4 `100.x:G`（不绑定 `0.0.0.0`），使用远程入口 handler，来源固定标记为远程；本机入口仍只在 `127.0.0.1:G`。
- 远程根地址：`http://<MagicDNS 名 或 100.x>:<G>`。
- 链路仍被 Tailscale 的 WireGuard 加密，但浏览器或部分客户端可能不把 HTTP 视为安全上下文；对推理 SDK 通常无影响。
- 需要处理 Tailscale 地址变化与重新登录：监听失败时进入不可用状态并重试；不静默回退到局域网监听。
- 直连模式下 Windows 防火墙可能需要允许该监听；诊断中给出检测结果与指引，不自动改防火墙。

**模式 C：Tailscale Funnel（保留能力，手动开启，公网可达）**

- **默认关闭，绝不自动开启，也不作为模式 A/B 的回退**。只有用户在“远程访问 → 高级 → 公网访问（Funnel）”中主动操作并完成确认面板后才创建。
- 前提：Tailscale 已登录；tailnet 管理后台已启用 HTTPS 证书与 Funnel 权限（`tailscale funnel` 可用）。条件不满足时开关置灰并解释原因，不擅自改 tailnet 设置。
- 发布方式：在 FineStar 专用的 HTTPS 端口（优先 443；被占用则从 8443、10000 等 Funnel 允许端口中选择空闲者；最终以 M0 验证结果为准）创建带 Funnel 的入口，转发到 `127.0.0.1:RG`。
- 公网根地址：`https://<MagicDNS 名>[:端口]`；开启后该地址对公网可达，同时 tailnet 内也可访问；界面与总览链路图持续显示“公网可达”状态。
- 所有权与清理：与 Serve 一致，只记录并撤销 FineStar 自己创建的 Funnel 入口，不重置其他端口；关闭 Funnel 只撤销公网属性/入口，保留 tailnet 访问（如已开启）；关闭远程或停止服务时一并撤下 Funnel。
- 与 API Key 的关系：网关校验规则不变。开启 Funnel 的确认面板默认勾选“同时开启 API Key（推荐）”；用户若取消勾选，必须在面板内再勾选一次公网风险确认才能提交。API Key 关闭时的公网入口会在总览、远程页和连接页持续标注“公网可达 · 无需密钥”。
- CLI：`finestar share funnel on` 必须交互确认；非交互环境需显式 `--yes-public`，并提示可同时运行 `finestar apikey on`。`finestar share funnel off` 立即撤销。
- 服务重启后可恢复用户此前明确开启过的 Funnel 状态；但任何自动恢复都不得把“从未手动开启过 Funnel”的配置变成公网可达。M0 需验证 `tailscale funnel` 对专用端口的创建、状态查询、撤销及与现有 Serve 配置的共存方式。

### 4.4 生命周期

1. 用户开启远程 → Core 确认服务处于可用状态 → Provider 检测 Tailscale → 尝试模式 A → 失败则模式 B → 生成远程根地址。Funnel 不参与这一步。
2. 用户手动开启 Funnel（见模式 C）→ 在已发布的 FineStar 专属 HTTPS 入口上增加公网属性（或按 M0 验证结果创建专用 Funnel 端口）→ 远程根地址切换为公网地址并标注“公网可达”。
3. 服务停止 → 远程入口暂停（Serve/Funnel 条目移除或直连监听关闭），UI 显示“服务已停止，远程地址暂不可用”；重新启动服务且远程开关仍为开时自动恢复，Funnel 仅在用户明确开启过的情况下恢复。
4. Tailscale 断开/重启或版本变化 → Provider 监测到状态变化，关闭失效监听，重新探测命令与 JSON 能力，标记不可用/未验证；恢复后自动重新发布（含用户已开启的 Funnel，但不新增公网能力）。
5. 退出应用 → 移除 FineStar 自己的 Serve/Funnel 条目与直连监听。若进程异常退出，残留入口只会指向已关闭的回环端口（不可用），下次启动时清理残留条目；若异常退出时 Funnel 处于开启状态，不自动恢复公网入口，而是保持暂停并在远程页提示“公网访问已暂停，需重新确认开启”。
6. 关闭 Funnel → 撤销 FineStar 公网入口/公网属性，保留 tailnet 入口。
7. 远程关闭 → 只撤销 FineStar 入口（含 Funnel）；本机网关与 Strata 不受影响。

### 4.5 安全与边界

- **ACL 由用户掌控**：FineStar 不修改 tailnet ACL；UI 说明“哪些设备可访问由 Tailscale ACL 决定”，并提供打开 Tailscale 管理页的链接/说明，而不是列出未经核实的“已授权设备”。
- **Funnel 只能手动开启**：默认关闭；不通过首次启动、自动回退、重连或升级自动启用；所有入口都要求显式确认。开启面板默认建议同时启用 API Key，并明确展示公网地址与“任何知道该地址的人都能调用”的事实。即使未启用 API Key，网关仍只代理推理白名单，不暴露管理接口。
- **不接管 Tailscale 登录**：FineStar 不运行 `tailscale up/down`，不读取或复制 Tailscale 凭据。
- **身份展示**：Serve 模式下网关看到的源地址是回环；若 Serve 注入的身份头可用且可信，活动页可显示 tailnet 用户，否则只显示“Tailscale 网络”。直连模式可按源 `100.x` 地址匹配 `status --json` 中的设备名。该信息只用于展示，不参与授权，避免误把显示名当认证。

## 5. Strata 适配层

### 5.1 适配器契约

FineStar 只使用 Strata 文档化 CLI 与 HTTP API。以下是**目标调用形态**，具体 JSON 字段在 M0 用真实二进制录制并做契约测试。

| 能力 | 目标调用 | 备注 |
|---|---|---|
| 版本与能力探测 | `strata --version`、`strata launch --help` | 将关键命令/参数存在性作为兼容性门槛 |
| 硬件与模型计划 | `strata launch --plan --family ... --model ... [--context ...] --output json` | 首次准备与更换模型前预览；不猜字段，解析失败即为适配错误 |
| 已有模型检查 | `strata scan PATH --verify size --output json`、`strata models import PATH --plan --output json` | 只读，不改动用户文件 |
| 保存预设并首次启动 | `strata launch --preset finestar-<id> ... --save-preset finestar-<id> --access local --port <S> --api-key-env FINESTAR_STRATA_KEY --data-dir <dir> --yes --no-tui --output json` | 通过子进程环境注入内部密钥，不出现在 argv 中 |
| 启动已保存预设 | `strata launch --preset finestar-<id> --yes --no-tui --output json` | 地址、端口等来自预设；启动后仍需 HTTP 自检 |
| 状态 | `strata launch --status --output json` | 用于崩溃恢复与对账；以 HTTP 探测为准，CLI 状态为辅 |
| 停止 | `strata launch --stop --preset finestar-<id>` | 只停止 FineStar 自己的预设 |
| 健康与指标 | `GET /health`、`/v1/models`、`/metrics`、`/slots`、`/status`（带内部密钥） | 由 Core 直接访问 `127.0.0.1:S` |

### 5.2 能力清单与版本协商

Strata 的 Control、Engine 与 App 版本独立演进，CLI/JSON 也可能变化。FineStar 不把“安装时假设的字段”带进运行时，而是在每次启动、升级和恢复时生成一份**能力清单**：

```json
{
  "provider": "strata",
  "provider_version": "0.2.32",
  "engine_version": "0.1.81",
  "adapter_contract": "strata/3",
  "features": {
    "launch_plan_json": true,
    "preset": true,
    "api_key_env": true,
    "chat_completions": true,
    "responses": true,
    "messages": true,
    "stream_usage": "unknown",
    "metrics": ["tokens_per_second", "slots", "memory"],
    "scan": true,
    "import_plan": true
  }
}
```

协商结果分为四种状态：

| 状态 | 含义 | 行为 |
|---|---|---|
| `verified` | 落在已验证版本区间，关键能力齐全 | 全功能启动 |
| `compatible` | 版本较新但契约字段仍可解析，未跑过完整测试 | 允许启动，UI 标注“未完整验证”，核心推理可用 |
| `degraded` | 推理可用，但部分能力缺失（如无 `--plan`、无指标、无预设） | 关闭对应功能并说明；不伪造结果，不阻塞推理 |
| `unsupported` | 关键命令/参数/协议缺失，或版本低于最低要求 | 拒绝启动新服务；已运行的服务不被停止；给出已验证版本与回滚入口 |

实现约束：

- 一个 `StrataAdapter` 只暴露规范化能力，不把原始 JSON 透传给 UI；字段解析失败按“缺失”处理，不用默认值伪造。
- 适配器按契约版本分模块（如 `strata/v2`、`strata/v3`），新版本优先复用旧模块 + 显式 shim，而不是在业务代码里散落 `if version`。
- 发布时声明已验证区间（例如 `>=0.2.32, <0.3`，以 M0 为准）；CI 同时跑录制夹具解析与真实二进制冒烟。夜间任务对上游最新版本做 canary，契约差异只报告、不自动发布。
- 遇到未知版本：不自动改写或猜测参数；保留当前运行中的服务不受影响。高级设置可允许用户显式“尝试启动”，结果写入诊断，不改变默认兼容声明。
- 模型格式、量化与引擎要求记录在 profile 中；升级后若当前模型不再被支持，保留旧运行时可用，不静默换模型或改量化。

### 5.3 运行时准备

目标是用户无需预先安装 Strata：

1. Runtime Manager 从 FineStar 发布的清单中获取固定版本的 Strata Control，校验官方签名/校验和，安装到 FineStar 管理的版本化运行目录（如 `runtime/strata/0.2.32/`）。
2. 引擎包选择与下载交给 Strata 自己的启动/更新机制，保留其签名校验与硬件匹配逻辑；模型下载、空间检查、断点续传、校验与注册由 FineStar `DownloadManager` 执行（见 §6），Strata 只负责加载与推理。
3. 若上游不能以非交互方式独立安装到任意目录，M0 的退路是：调用官方安装器，或检测用户已有的 `strata` 并只做版本检查；UI 根据分支展示对应步骤。
4. 不修改系统 PATH，不要求管理员权限；不把模型文件复制进应用目录。
5. 至少保留当前与上一个已验证运行时；新版本先下载、探测、试运行，再由用户确认切换。切换失败自动回到旧版本，并保留日志与能力清单差异。

### 5.4 进程所有权与恢复

- 预设命名空间：Desktop 使用 `finestar-<uuid>`（或等价的稳定前缀），Linux CLI 使用 `finestar-<host>-<id>`；停止与恢复只操作这些前缀。
- 启动前检查：如果 FineStar 的端口或预设被其他 Strata 服务占用，不抢占、不终止；自动换端口（`S` 每次重启分配，`G`/`RG` 顺延）并提示。
- 崩溃恢复：Core 启动时读取上次运行记录，调用状态接口并探测 `127.0.0.1:S`；若确认是自己预设且密钥仍匹配，可“接管”现有 Strata 服务（重新启动 Gateway 与 Tailscale 入口）；否则标记为中断，允许用户重启。只停止验证属于 FineStar 的预设。
- 退出顺序：暂停远程入口 → 关闭 Gateway → 请求 Strata 停止（带超时）→ 必要时报告“仍在停止”。不直接按 PID 杀进程（除非 Strata 明确提供超时后的受控方式）。
- Strata 后台服务由 Strata 自行管理生命周期；FineStar 的 Gateway 与远程入口随 Core 退出而停止，因此 Core 不在时不会留下可被远程访问的入口。

### 5.5 替换 Strata 内核的边界

v1 只实现 Strata，但接口按“可替换”设计：

```rust
trait InferenceProvider {
    fn probe(&self) -> ProviderCapabilities;
    fn plan(&self, profile: &Profile) -> Result<Plan>;
    fn prepare(&self, plan: &Plan) -> Result<Prepared>;
    fn start(&self, profile: &Profile) -> Result<RunningService>;
    fn stop(&self, running: &RunningService) -> Result<()>;
    fn health(&self, running: &RunningService) -> HealthSnapshot;
    fn metrics(&self, running: &RunningService) -> MetricSnapshot;
    fn versions(&self) -> VersionInfo;
}
```

- **网关协议不变**：FineGateway、看板、UI 与 CLI 只依赖规范化路由、能力和指标；未来接入其他推理运行时（如新的 Strata 架构、MLX / llama.cpp / vLLM 适配器）不改用户地址与配置片段。
- **生命周期语义不变**：`plan → prepare → start → health → stop` 是所有 Provider 的共同状态机；Provider 特有步骤放在 UI 的可折叠“详情”，不污染主流程。
- **模型库可迁移**：profile 记录 provider 与模型标识；切换 Provider 时重新做计划与适配检查，不把旧运行时的量化/引擎假设带过去。
- **原地替换不等于原地兼容**：即使未来 Strata 改名为新核心，也必须新增适配器并通过同一套契约测试；禁止在 UI 中直接调用新的私有 API。

## 6. 模型仓库与下载管线

### 6.1 边界

模型获取是 FineStar 自己的子系统，不再委托给 Strata：

- **FineStar 拥有**：目录、硬件适配评分、镜像选择、代理、下载、校验、解压、安装、注册表、状态、配额与清理。
- **Strata 拥有**：加载模型、分配上下文与槽位、推理、暴露 `/metrics`；`--plan` 只用于加载前校验。
- **契约**：下载器与推理适配器互不知道对方内部；两者只共享 `ModelStore` 中不可变的 revision 目录与 `model_installations` 记录。这样替换引擎时只需改加载适配器，不重做下载。

### 6.2 组件

| 组件 | 职责 | 失败时 |
|---|---|---|
| `ModelCatalog` | 读取内置签名快照；联网拉取远端 manifest 并验签；合并版本与下线状态；带 `expires` 与 `etag` | 使用内置快照，界面标注“目录未更新”与时间 |
| `FitScorer` | 由硬件画像计算四级适配与理由；规则带版本号，可在界面展开 | 硬件字段缺失时降为“未知”，不猜测 |
| `ProxyResolver` | 解析系统代理（macOS `SCDynamicStore`、Windows WinINET/环境变量）→ `HTTPS_PROXY`/`ALL_PROXY` → 直连；支持本次下载覆盖 | 代理不可达时明确提示并允许本次直连重试 |
| `MirrorResolver` | 维护每个文件的镜像候选；按 EWMA 延迟、成功率、最近失败冷却排序 | 全部失败时保留进度并给出诊断 |
| `DownloadManager` | Range 分片、并发（默认 4，1–8）、断点续传、暂停/取消、限速、事件流 | 分片重试 3 次后退避并切换镜像；不产生半文件注册 |
| `Installer` | 大小 + SHA-256 校验、解压路径检查、同卷临时目录、原子 rename、写 manifest | 任一步失败即清理临时目录，状态为 `failed` |
| `ModelStore` | `models/<id>/<revision>/` 布局、`current` 指针、外部引用、引用计数、GC | 只删 FineStar 管理的 revision；保留上一版本 |
| `ModelPlanBridge` | 调 `strata launch --plan` 做只读校验，记录“可加载 / 需更多内存 / 不支持” | 不阻塞已安装模型的使用，只影响新安装的“可启动”标记 |

### 6.3 目录与签名

`catalog.json`（内置快照与远端同一 schema，`schema: 1`）：

| 字段 | 说明 |
|---|---|
| `catalog_version` / `generated_at` / `expires_at` | 目录版本与过期时间；过期后仍可离线使用，但标注 |
| `models[].id` / `display_name` / `family` / `params` / `quant` | 稳定 ID 与展示信息 |
| `models[].capabilities[]` | 中文、代码、长上下文、工具调用、视觉；仅标注已验证项 |
| `models[].license` / `source_url` | 许可证与来源页；首次下载前可展开 |
| `models[].requirements` | 最低内存、建议内存、磁盘、后端（metal/cuda/hip/cpu） |
| `models[].files[]` | 相对路径、`size`、`sha256`；下载器只接受清单内文件 |
| `models[].mirrors[]` | 每个文件的镜像 base URL；必须提供同一哈希，否则不参与 |
| `models[].revision` | 不可变 revision；更新产生新 revision，不复用目录 |

- 内置快照随应用签名一起分发，保证离线可用与可审计。
- 远端 manifest 用 Ed25519 验签（公钥内置），并校验 `expires_at`；验签失败时整份丢弃，回退内置快照。
- **v1 发布方式**：只强制内置签名快照（保证离线可用）；远端 `catalog.json` 与镜像清单是可选发布物，由发布流水线用离线保存的 Ed25519 私钥签名后上传到固定 HTTPS 地址。私钥不进仓库、不进 CI；公钥随应用发布，轮换公钥需要一次应用更新并同时接受旧公钥验证的目录版本。
- UI 不允许输入任意下载 URL 或脚本；自定义镜像只能替换 base URL，文件路径与哈希仍来自清单。
- 目录更新失败不清空本地目录缓存；错误进入 `MODEL_CATALOG_*` 事件。

### 6.4 适配评分

输入：统一内存 / 显存（macOS 取 `recommendedMaxWorkingSetSize`，Windows 取 DXGI/驱动报告）、CPU 型号与核心数、磁盘可用、引擎后端与版本、模型量化的每参数字节与 KV 缓存估算。

| 等级 | 判定（简化） | 界面 |
|---|---|---|
| 推荐 | 预计占用 ≤ 可用内存 × 0.7，且有验证记录 | “推荐”，排在前面 |
| 可运行 | 预计占用 ≤ 可用内存 × 0.9 | “可运行”，附余量 |
| 紧张 | 超过 0.9 但可借助 SSD 分层 | “紧张”，说明可能变慢 |
| 不可用 | 超出硬上限或后端不支持 | “不可用”，禁用下载并写明原因 |

- 预计占用 = 权重 + KV 缓存（按默认上下文）+ 运行时开销；在卡片上可展开公式与假设。
- 评分规则随应用版本发布（`fit_rules_version`），不静默改变历史结论；目录与评分都只在本机计算。
- 与 `--plan` 冲突时：以 Strata 的“能否加载”为准，卡片标注“引擎判定：需要更多内存”，并保留 FineStar 的估算作为参考。

### 6.5 下载与加速

```text
queued → downloading ⇄ paused → verifying → installing → ready
                    ↘ failed（可重试）        ↘ corrupted（校验失败）
```

- **分片**：按 8–16 MB 切片，`Range` 并发 4；服务端不支持 Range 时退化为单流并提示“无法续传”。
- **续传**：分片状态写入 SQLite（`model_downloads.chunks_json`），应用退出转为 `paused`，下次从已完成分片继续。
- **镜像**：每个文件独立选源；连续两次超时或 403/404 触发换源，记录 `MODEL_MIRROR_FAILOVER`；同一镜像 5 分钟内失败两次进入冷却。
- **速度与限速**：滑动窗口计算速度与 ETA；全局限速用令牌桶，暂停立即生效。
- **代理**：默认跟随系统；代理失败（407、连接重置、证书错误）提示“检查代理或本次直连”，不自动反复重试同一代理。
- **校验**：下载完成后逐文件 `sha256` 与大小校验；失败换源重下一次，再失败标记 `corrupted` 并保留原因。
- **磁盘**：开始前检查 `总量 × 1.1 + 解压峰值`；不足时阻止并列出可清理的旧 revision。

### 6.6 安装与注册

1. 在模型库同卷创建 `<id>/.incoming-<download_id>/`（同卷保证 rename 原子）。
2. 校验全部文件；解压时拒绝绝对路径、`..` 与符号链接逃逸。
3. `rename` 到 `models/<id>/<revision>/`，写 `manifest.json`（来源、哈希、安装时间、许可证）。
4. 调 `--plan` 做一次只读校验；通过则写 `model_installations`（`state=ready`），失败则 `state=installed_unverified` 并说明原因。
5. 只有 `ready` 才允许“设为当前”；“使用中”由运行中的 profile 引用，删除前必须先停止服务。
6. 任一步失败：删除 `.incoming-*`，不写注册表，状态 `failed`，保留日志与可重试入口。

### 6.7 存储与配额

| 内容 | macOS | Windows | Linux |
|---|---|---|---|
| 受管模型 | `~/Library/Application Support/com.finestar.app/models/<id>/<revision>/` | `%LOCALAPPDATA%\FineStar\models\<id>\<revision>\` | `~/.local/share/finestar/models/<id>/<revision>/` |
| 下载临时 | 同卷 `.incoming-<id>/` | 同左 | 同左 |
| 外部模型引用 | 只存路径与校验结果，不复制权重 | 同左 | 同左 |

- 每个 revision 不可变；更新写新 revision，`current` 指针切换，保留上一版供回滚。
- 删除：`从列表移除` 只删注册记录；`删除文件` 需二次确认，显示路径与释放空间；`使用中` 禁止删除。
- GC 只处理未被引用的 FineStar 管理 revision；不触碰用户目录与外部模型。
- 磁盘配额与看板“存储”卡片同源，避免两处数字不一致。

### 6.8 状态与事件

| 状态 | 可执行动作 | 事件码 |
|---|---|---|
| `queued` | 取消 | `MODEL_QUEUED` |
| `downloading` | 暂停 / 取消 | `MODEL_DOWNLOAD_START/PROGRESS` |
| `paused` | 继续 / 取消 | `MODEL_DOWNLOAD_PAUSED` |
| `verifying` | 等待 | `MODEL_VERIFY_START/OK/FAILED` |
| `installing` | 等待 | `MODEL_INSTALL_START/OK` |
| `ready` | 设为当前 / 校验 / 删除 | `MODEL_READY` |
| `in_use` | 停止服务后可删除 | `MODEL_LOADED` / `MODEL_UNLOADED` |
| `update_available` | 更新 / 稍后 | `MODEL_UPDATE_AVAILABLE` |
| `corrupted` | 删除并重下 / 查看日志 | `MODEL_CORRUPTED` |
| `failed` | 重试 / 换源 / 查看原因 | `MODEL_DOWNLOAD_FAILED` |

所有事件带 `download_id` 与 `model_id`，与请求日志共用脱敏与轮转策略。

### 6.9 安全

- 只允许 HTTPS；证书错误直接失败，不提供“忽略证书”开关。
- 目录验签 + 文件哈希双重信任；镜像不能改变文件集合。
- 解压前后都不执行模型目录内任何文件；权限 0700/0600。
- 许可证与来源在下载前可见；不内置许可不明或来源不可追溯的权重。
- 自定义镜像仅替换主机名，不允许 `file://`、内网地址或非 443/8443 端口（企业镜像可在高级设置显式放行）。

### 6.10 失败矩阵

| 现象 | 分类 | 界面 | 自动动作 |
|---|---|---|---|
| 连接超时 / 速度过低 | 网络 | “镜像响应慢”，列候选 | 30 秒低速后建议换源 |
| 403 / 404 | 镜像 | “该镜像没有这个文件” | 换下一个镜像 |
| 407 / 证书错误 | 代理 | “代理需要认证 / 证书不受信任” | 提供本次直连 |
| 校验不一致 | 完整性 | “文件损坏，已换源重试” | 换源重下一次 |
| 磁盘不足 | 本地 | “需要 5.1 GB，可用 3.2 GB” | 阻止开始，列可清理项 |
| 目录只读 | 本地 | “模型目录不可写”，给路径 | 允许改目录后重试 |
| `--plan` 不通过 | 兼容 | “引擎判定内存不足” | 不注册为 ready，保留文件供排查 |

### 6.11 可替换性

- 目录 schema 带版本；新增字段向后兼容，未知字段忽略。
- `Installer` 是唯一知道“模型如何落盘”的组件；替换 Strata 为其他引擎时，只替换 `ModelPlanBridge` 与加载适配器。
- 下载器不依赖模型格式；GGUF / safetensors / 分片目录都按文件清单处理。

### 6.12 CLI

```bash
finestar models list --json
finestar models recommend --json
finestar models download <id> [--mirror auto|<name>] [--proxy system|direct|<url>] [--limit 10MB/s]
finestar models pause|resume|cancel <download_id>
finestar models verify <id>
finestar models use <id>
finestar models remove <id> [--delete-files]
```

`--json` 输出与桌面端同一模型；下载进度走事件流，退出码区分“已排队 / 已完成 / 失败 / 取消”。

## 7. 观测与计量（看板）

看板不是日志查询的前端，而是一条独立的计量数据面：网关在请求生命周期内产生结构化计量，Telemetry 异步写入 SQLite 并生成聚合；UI 与 CLI 只读这些规范化数据。Strata 的原始指标经 `MetricsSource` 映射，不可用时返回空值，绝不填 0。

### 7.1 规范化指标

| 指标 | 定义 | 来源 | 缺失/估算时 |
|---|---|---|---|
| `requests_total` | 被网关接受的全部请求数，按来源、端点、模型、状态拆分 | Gateway | 不适用 |
| `inference_requests` | 仅 Chat / Responses / Messages 的生成请求；模型列表与连接测试单独归类 | Gateway | 不适用 |
| `request_rate` | 每分钟请求数，按选中时间粒度聚合；默认展示 `inference_requests`，可切换全部 | Telemetry | 不补点 |
| `tokens_prompt` | 输入 Token（OpenAI prompt / Anthropic input） | 上游 usage 优先 | 标记“估算” |
| `tokens_completion` | 输出 Token | 上游 usage 优先 | 标记“估算” |
| `tokens_total` | 输入 + 输出 | 计算 | 只汇总同来源口径，不混算 |
| `sessions` | 估算会话数，按来源 + 客户端指纹 + 30 分钟空闲窗口 | Telemetry | 标注“估算口径” |
| `active_requests` / `active_streams` | 当前进行中的请求与 SSE 流 | Gateway 计数器 | 重启后从 0 开始 |
| `ttft_ms` | 请求开始到首个内容增量/首个响应字节 | Gateway | 非流式标记 N/A |
| `duration_ms` | 请求开始到结束（含流完成或中断） | Gateway | 不适用 |
| `decode_tps` | `tokens_completion / (duration_ms - ttft_ms)`，窗口下限 50 ms | 计算 | 样本不足时不显示 |
| `bytes_in` / `bytes_out` | 请求体与响应体字节（含 SSE 帧） | Gateway | 不适用 |
| `bytes_rate_in/out` | 入站/出站字节速率，按桶计算；实时值来自滑动窗口 | 计算 | 样本不足显示“—” |
| `decode_tps_live` | 当前解码速度：最近 60 秒滑动窗口内输出 Token 增量 / 时间 | Gateway 内存窗口（不计入 SQLite） | 服务未运行或样本不足显示“—” |
| `request_rate_live` | 每秒请求数：最近 60 秒滑动窗口内推理请求数 / 秒 | Gateway 内存窗口 | 无数据时显示“—” |
| `slots_in_use` | 当前并发槽位（已用 / 上限） | Strata `/slots`（每秒轮询 `is_processing`） | 字段缺失显示“不可用” |
| `queue_length` | 网关等待上游可用槽位的请求数；Strata 不提供队列字段时按网关排队计数，上限未知时只显示队列数不显示分母 | Gateway 计数器 | 无定义或不可读时显示“—” |
| `active_connections` | 当前打开的网关连接数（含非推理请求） | Gateway 计数器 | 重启后从 0 开始 |
| `errors` | 按 4xx、401、429、5xx、上游错误、超时、流中断、客户端断开分类 | Gateway | 不适用 |
| `health` | 网关、Strata 进程、模型加载、探测、远程入口五项状态 | 健康采样 | 标注最后采样时间 |
| `uptime` | 探测成功样本 / 总样本，仅在 FineStar 运行期间计算 | 健康采样 | 不推断机器 uptime |
| `resources` | GPU 利用率、显存/统一内存、系统内存、上下文、槽位 | `MetricsSource` | 显示“不可用” |

来源只有三类：`local`（本机入口 `G`）、`tailnet`（Tailscale Serve / 直连）、`public`（Funnel）。Funnel 开启后经远程入口的请求统一记为 `public`，不尝试用源地址区分。

### 7.2 请求生命周期与 Token 计量

```text
接受连接 → 记录开始（来源、端点、模型、会话键、bytes_in）
        → 鉴权与路由白名单
        → 转发到 Strata，被动观察响应
        → 解析 usage；无 usage 则估算
        → 记录结束（状态、TTFT、耗时、token、bytes_out、流是否完成）
        → 异步批量写入 request_events
```

- **被动解析，不改写响应**：网关不修改客户端可见的响应体。OpenAI Chat 读取 `usage`；OpenAI Responses 读取 `response.completed` 中的 `usage`；Anthropic 读取 `message_start` 的输入 Token 与 `message_delta` 的输出 Token。
- **流式 usage**：M0 验证 Strata 是否在流中返回 usage。若默认不返回且上游支持 `stream_options.include_usage`，FineStar 可在用户未显式设置时注入该字段（作为可关闭的兼容行为），并在能力清单中记录；不支持时不强行改写，改用估算。
- **估算**：优先使用当前模型自带的分词器；不可用时用字符/字节启发式。`token_source` 记录 `upstream` 或 `estimated`，看板按比例展示“估算占比”，不把两者混成一个精确数字。
- **TTFT**：流式取首个内容增量；非流式取首个响应字节。工具调用、思考块等首个非空增量同样计入。
- **decode_tps**：按 Token 加权聚合，不能对每个请求的 tok/s 取算术平均；`duration - ttft` 过小时返回空值。
- **中断**：客户端断开、网关取消、上游流错误均记录为独立 outcome，不计入成功请求；已产生的 Token 如上游已报告则保留，否则标记未知。

### 7.3 会话归并

HTTP 推理协议本身没有统一会话概念，因此 FineStar 明确区分“显式会话”和“估算会话”：

1. 客户端传入 `x-finestar-session`（推荐，长度与字符集受限）时，按该值归并。
2. 否则若请求体含 OpenAI `user` 字段，则用 `来源 + user + 客户端指纹` 归并。
3. 否则使用 `来源 + 客户端指纹（User-Agent/协议哈希）+ 30 分钟滑动空闲窗口` 估算。

会话记录只保存随机 ID、来源、客户端指纹、起止时间、请求数、Token 合计、错误数；不保存 UA 原文和 IP。UI 标注“会话（估算）”，避免把启发式结果当成精确用户数。

### 7.4 健康与资源采样

- 每 5 秒探测网关自身与 Strata `/health`；每秒读取 `/slots` 刷新并发槽位（带内部密钥），每 30 秒读取 `/v1/models` 与 `/metrics`。
- “能完成生成”不靠高频生成探测（会占用算力）：由最近一次真实成功请求、连接页的手动“验证连接”以及启动自检共同证明；无法证明时显示“未验证”，不写“正常”。
- 健康状态变化写入 `health_samples` 并生成事件（降级开始、恢复、入口失效、Tailscale 版本未验证）；看板的时间线条目来自这些事件，不用颜色块假装连续监控。
- 资源指标按能力清单映射；Strata 重启导致计数器归零时按新基线处理，不产生负速率。睡眠/唤醒造成的时间缺口标记为 `gap`，查询时不插值。

### 7.5 聚合、保留与性能

| 数据 | 默认保留 | 说明 |
|---|---|---|
| `request_events` 原始元数据 | 14 天 | 可缩短；不含正文 |
| `stats_5m` | 48 小时 | 5 分钟桶；含直方图字段，供 ≤48 小时图与分位数 |
| `metric_samples` | 7 天 | 5–30 秒采样 |
| `health_samples` | 30 天 | 状态变化与探测样本 |
| `stats_hourly` | 90 天 | 按来源/端点/模型/状态分桶 |
| `stats_daily` | 400 天 | 长期趋势 |

- 写入走有界异步通道（约 4096 条），每 500 ms 或每 100 条批量提交；队列满时丢弃并累加 `telemetry_dropped_total`，**绝不阻塞推理请求**。
- 每小时生成小时聚合、每天生成天聚合；使用幂等 upsert，启动时补齐未完成桶；清理任务每日执行。会话数按“开始时间”归入唯一桶，跨桶不重复计数。
- 查询按范围选择桶：≤6 小时直接从 `request_events` 聚合（分钟点）；≤48 小时读 `stats_5m`（5 分钟桶）；≤90 天读 `stats_hourly`；更久读 `stats_daily`；单图最多约 500 个点，避免 WebView 卡顿。
- **分位数（P50 / P95）**：`stats_5m`、`stats_hourly`、`stats_daily` 同时保存 `ttft_hist_json` 与 `duration_hist_json` 固定对数桶（边界随 schema 版本化，例如 10/20/40/80/160/320/640/1280/2560/5120/10240 ms，超出归入尾部桶）。查询时把桶计数相加，按最近秩法从桶内线性插值得到 P50 / P95；样本不足（计数 < 20）时界面显示“—”。
- 看板 API 只通过 Tauri IPC / 本地 Agent socket 提供，不挂到 FineGateway，也不暴露给 tailnet；远程客户端无法读取使用统计。
- 导出 CSV/JSON 带 schema 版本、时间范围、时区与“无正文”声明。

### 7.6 隐私与数据完整性

- 不保存提示词、回答、工具参数或文件内容；`Strata API Monitor` 与看板完全解耦，默认关闭。
- 不保存原始 IP；`client_fp` 使用应用本地随机盐做 HMAC，盐存系统密钥链。删除请求记录后无法反推客户端。
- API Key 只参与鉴权，不进入统计维度；v1 只有一把活动 Key，不需要按 Key 计量。
- 时长使用单调时钟，分桶使用墙钟；跨睡眠、时区变化与 DST 的桶要有明确边界，不生成虚假的平滑曲线。
- 看板的每个总数都能回溯到 `request_events` 或聚合桶；UI 提供“数据口径”说明，避免把“请求数”误读为“用户数”。

### 7.7 日志与诊断

日志与看板共享“不含正文”的底线，但用途不同：看板回答“用了多少、是否健康”，日志回答“为什么失败、发生在哪一步”。

**日志分层**

| 来源 | 内容 | 默认级别 |
|---|---|---|
| `app` | 应用生命周期、配置变更、自启动、窗口/托盘、数据库迁移 | info |
| `gateway` | 请求 ID、来源、端点、状态码、耗时、字节、错误分类；不含正文与认证头 | info |
| `strata` | 进程启动参数（脱敏）、stdout/stderr、退出码、健康探测结果、模型加载阶段 | info |
| `tailscale` | CLI 调用、版本/能力探测、Serve/Funnel 创建与撤销、状态变化；不记录凭据与完整 `tc`/认证 URL | info |
| `updater` | 检查、下载、校验、试运行、切换、回滚、能力差异 | info |
| `autostart` | 登录项/启动项注册与移除、系统阻止、登录时启动结果、失败原因 | info |

- 结构化输出：每行包含 `ts`、`level`、`component`、`event`（稳定事件码，如 `STRATA_START_TIMEOUT`、`PORT_IN_USE`、`TS_NOT_LOGGED_IN`）、`run_id`/`request_id`（适用时）、`message`、`fields`。人类可读文本由查看器渲染，日志文件保留结构化字段。
- 事件码稳定，便于搜索与文档链接；错误附带一个可执行建议，不把原始堆栈作为唯一信息。
- 默认 `info`；诊断模式可临时升到 `debug`，重启后自动回退，避免长期高开销与隐私风险。
- panic/未捕获异常写入独立崩溃日志，包含版本、能力清单摘要与最近事件，不包含请求正文。

**写入与轮转**

- 使用 `tracing` + 文件 appender，按天轮转并设单文件与总量上限（默认单文件 20 MB、总量 500 MB、保留 14 天）；磁盘不足时优先保留错误与启动事件。
- 写入在独立阻塞线程/有界队列中完成，日志满时丢弃低级别日志并计数，不阻塞推理。
- Strata 的 stdout/stderr 由 Core 捕获到按运行 ID 命名的文件，避免与 FineStar 自己的日志混在一起；退出后保留最近若干次运行。
- 所有敏感字段在进入 appender 前脱敏：`Authorization`、`x-api-key`、内部密钥、Tailscale 凭据/认证 URL、提示词与回答。日志中不出现完整 Base URL 查询参数。

**用户可见路径**

- macOS：`~/Library/Logs/FineStar/`
- Windows：`%LOCALAPPDATA%\FineStar\logs\`
- Linux：`~/.local/state/finestar/logs/`
- 应用内“活动 → 日志”读取同一批文件；CLI `finestar logs` 通过 Agent 或直接读取文件，UI 不可用时仍能排查。
- 诊断包导出日志、版本、能力清单、配置摘要与数据库 schema 版本；导出前显示文件清单与脱敏说明。

## 8. 进程模型与生命周期

### 8.1 桌面端

- Tauri 应用单实例运行（单实例插件 + 文件锁），避免两个 Core 争抢端口和预设。
- Core 在应用进程内启动：启动 Gateway 与调度器，恢复数据库状态，检查上次服务，再按设置恢复/提示远程入口。
- 关闭窗口：若服务或远程开启，默认留在托盘并保持运行（可在设置中改为“关闭即停止并退出”）；退出应用时弹确认。
- 托盘：图标随状态变化（灰=停止、琥珀=本机可用、琥珀+蓝=远程入口开启、警示=降级/错误），菜单提供打开、启停、复制本机/远程地址、查看日志、退出。
- 系统睡眠/唤醒：唤醒后重新探测 Strata、Gateway 与 Tailscale，必要时重建远程入口。
- 自启动模式：带 `--autostart` 启动时只创建托盘与 Core，不抢焦点、不弹首次引导；若服务未准备好，托盘显示警示并提供原因。

### 8.2 Linux Agent

- `finestar service install` 生成 `~/.config/systemd/user/finestar.service`，ExecStart 为 `finestar-agent --foreground`；`systemctl --user enable --now finestar.service`。
- 默认仅在用户登录后启动；无桌面/无登录场景可显式 `finestar service linger on`（`loginctl enable-linger`）。开启 linger 时提示：系统密钥链可能不可用，密钥将退化为 `0600` 文件，且服务会在无用户会话时运行。
- CLI 通过 `$XDG_RUNTIME_DIR/finestar/agent.sock`（目录 0700、socket 0600）调用 Agent；无 systemd 环境（容器）可直接前台运行 Agent，CLI 仍可连接。
- 客户端一次性命令（`hosts test`、`connect` 打印）不依赖 Agent；若 Agent 未运行，提示 `finestar service install` 或 `finestar agent --foreground`。
- 日志同时写入 FineStar 文件日志与 systemd journal；`finestar logs` 优先读文件日志，`journalctl --user -u finestar` 可查看进程级输出。

### 8.3 自启动机制

| 平台 | 应用自启动 | 服务自启动 | 失败可见性 |
|---|---|---|---|
| macOS | 登录项（优先 SMAppService；Tauri autostart 作为兼容路径）；仅当前用户，不需管理员 | 应用启动后由 Core 按设置启动模型；不安装 LaunchDaemon | 登录项被系统关闭时设置页显示“被系统阻止”；服务启动失败写 `autostart` 日志并在托盘警示 |
| Windows | 当前用户登录启动项（`HKCU\...\Run` 或任务计划“登录时”）；不写 HKLM | Core 按设置启动模型；不安装 Windows 服务 | 启动项被策略/任务管理器禁用时显示检测结果；失败原因写入日志 |
| Linux CLI | `systemd --user` 单元，默认登录后启动 | 同一 Agent 进程按设置启动服务；可选 linger | `systemctl --user status`、`finestar autostart status`、文件日志三处一致 |

- **两级开关互不强制**：只开“登录后打开应用”时，应用在托盘等待用户点“启动服务”；只有再开“登录后自动启动服务”才会加载模型。
- **启动顺序**：注册/登录项 → 应用单实例检查 → 读取设置与上次成功配置 → 检查密钥链、端口、运行时、Tailscale → 启动 Gateway → 启动服务 → 恢复远程入口 → 记录 `autostart.completed` 或 `autostart.failed`。
- **重试策略**：自动启动最多重试 1 次（指数退避，上限 30 秒）；仍失败则停止重试并保持可见错误，避免登录时反复拉起占满 CPU。
- **不静默修改系统设置**：系统阻止时只显示状态和打开系统设置的入口，不反复重写登录项。
- **Funnel 与自启动**：仅当用户此前明确开启过 Funnel、且上次是正常退出时，才按既有意图恢复；异常退出后保持暂停，需重新确认。从未开启过的配置不会因自启动而变成公网可达。
- **日志**：每次自启动生成独立 `run_id`，记录触发来源（登录项/手动/CLI）、耗时、失败阶段与事件码；诊断包包含最近几次自启动记录。

## 9. 技术栈与工程结构

```text
FineStar/
├─ apps/
│  └─ desktop/
│     ├─ src/                 # React + TypeScript + Vite
│     └─ src-tauri/           # Tauri 2 外壳、命令、托盘、窗口
├─ crates/
│  ├─ core/                   # 领域模型、状态机、Gateway、Provider、Telemetry、日志、自启动、存储
│  │  ├─ providers/inference/ # StrataAdapter；未来其他 InferenceProvider
│  │  ├─ providers/tunnel/    # TailscaleProvider；未来 tailcat 等
│  │  ├─ telemetry/           # 计量、会话归并、健康采样、聚合、保留
│  │  ├─ logging/             # 结构化日志、轮转、脱敏、诊断包
│  │  └─ autostart/           # 登录项/启动项/ systemd 用户单元
│  ├─ agent/                  # Linux 用户守护进程（bin: finestar-agent）
│  └─ cli/                    # Linux CLI（bin: finestar）
├─ docs/
└─ scripts/                   # 发布、签名、契约夹具、打包
```

| 层 | 选择 | 说明 |
|---|---|---|
| 桌面壳 | Tauri 2 + Rust | 小体积；官方插件：single-instance、updater、autostart、notification、dialog、window-state、opener；macOS 13+ 评估 SMAppService 以正确反映系统审批状态；能力权限最小化 |
| 前端 | React + TypeScript + Vite + Zustand + TanStack Query | 页面数据通过 Tauri 命令/事件获取；无直接 HTTP 到网关或外网 |
| 样式与组件 | CSS 变量 + CSS Modules；Radix 无样式原语；自定义图表（SVG/Canvas） | 保证视觉系统独特且可访问，不引入大而全的组件库外观；图表提供表格替代 |
| Core | Tokio、Axum、Reqwest/Hyper、Serde、ArcSwap | 异步进程管理、流式代理、热更新配置、事件广播 |
| 观测 | `metrics` 风格计数器 + 自建聚合；SQLite WAL | 请求计量不阻塞推理；桶查询有索引；指标缺失显式为空 |
| 存储 | SQLite（rusqlite + 迁移，WAL）、OS Keychain（keyring crate） | 元数据、聚合与密钥分离；迁移前备份；聚合可重建 |
| 日志 | `tracing` + `tracing-appender`，结构化字段，按天/大小轮转；Linux 可同时进 journald | 写入前脱敏；有界队列；崩溃日志独立；诊断包统一收集 |
| IPC | Tauri 命令 + 事件；建议用 tauri-specta 生成 TS 类型 | 命令只接受结构化 DTO，不暴露任意 shell 字符串；看板 API 仅本地 |
| Linux | clap、Unix socket、systemd 用户单元、可选 linger | 与桌面共享 Core；`finestar logs/stats/autostart` |
| 外部工具 | `strata`、`tailscale` CLI（绝对路径/受控搜索） | 参数数组调用、超时、无 shell 拼接；对输出做大小限制；能力探测而非版本字符串猜测 |

平台目标：macOS 15+ Apple Silicon（与 Strata Mac 支持一致）、Windows 10/11 x64、Linux x86_64 CLI（ARM64 视 Strata 支持情况作为附加目标）。Tailscale 不随 FineStar 打包，由用户安装并登录；FineStar 负责检测与引导。

## 10. 数据模型与存储

### 10.1 目录

| 内容 | macOS | Windows | Linux |
|---|---|---|---|
| 配置与数据库 | `~/Library/Application Support/com.finestar.app/` | `%APPDATA%\FineStar\` | `~/.config/finestar/` |
| 受管运行时与缓存 | 同上 `runtime/<provider>/<version>/` | `%LOCALAPPDATA%\FineStar\runtime\` | `~/.local/share/finestar/runtime/` |
| 日志 | `~/Library/Logs/FineStar/` | `%LOCALAPPDATA%\FineStar\logs\` | `~/.local/state/finestar/logs/` |
| 模型 | 受管库默认在应用数据目录 `models/`；外部模型只存引用 | `%LOCALAPPDATA%\FineStar\models\` | `~/.local/share/finestar/models/` |

密钥不写入 SQLite 或日志：FineStar API Key 原文、Strata 内部密钥、保存的远端主机 Key 都进入系统密钥链；Linux 无 Secret Service 时退化为 `0700` 目录下 `0600` 文件，并在 UI 标注。

### 10.2 SQLite 表（核心字段）

| 表 | 字段（示例） | 说明 |
|---|---|---|
| `service_profiles` | id, name, provider, strata_preset, family, model, model_revision, context, parallel, vision, data_dir, provider_requirement, extra_json, created_at, updated_at | 一个服务配置；`provider` v1 为 `strata`；`strata_preset` 以 `finestar-` 开头；记录模型对运行时/引擎的最低要求 |
| `service_runs` | id, profile_id, provider, provider_version, adapter_contract, state, strata_port, gateway_port, remote_ingress_port, started_at, ended_at, last_error | 一次运行记录；用于恢复、历史与版本归因 |
| `runtime_installations` | id, provider, version, path, checksum, state (staged/verified/active/previous/broken), capabilities_json, installed_at, last_probed_at | 版本化运行时；至少保留 active 与 previous，支持回滚 |
| `provider_capabilities` | provider, version, adapter_contract, state (verified/compatible/degraded/unsupported), capabilities_json, probed_at | 每次启动/升级/恢复后的能力清单快照；UI 与诊断读取这里 |
| `remote_settings` | enabled, provider, mode, serve_port, remote_ingress_port, owned_serve_entry, public_mode (off/funnel), funnel_port, owned_funnel_entry, root_url_ref, updated_at | `root_url` 含 tailnet 名与端口，不含秘密；`public_mode` 记录用户手动开启的 Funnel 意图；不存 Tailscale 凭据 |
| `api_keys` | id, key_hash, key_ref, active, created_at, rotated_at | `key_ref` 指向密钥链；原文可显示/复制 |
| `remote_hosts` | id, name, root_url, key_ref (nullable), last_ok_at, last_latency_ms, last_error | 客户端保存的远端主机；Key 在密钥链 |
| `app_settings` | key, value_json | 主题、语言、托盘、启动行为、端口偏好、保留策略等 |
| `request_events` | id, started_at, ended_at, session_id, source (local/tailnet/public), remote_mode (serve/direct/funnel/null), endpoint, protocol, model, http_status, outcome (ok/error/canceled/interrupted), stream, bytes_in, bytes_out, prompt_tokens, completion_tokens, token_source (upstream/estimated/null), ttft_ms, duration_ms, decode_tps, client_fp, error_class | 仅元数据；定期滚动清理，正文与原始 IP 从不落库 |
| `sessions` | id, source, client_fp, started_at, last_seen_at, request_count, prompt_tokens, completion_tokens, error_count | 由归并规则维护，便于会话列表查询；不保存 UA 原文 |
| `metric_samples` | ts, metric, value, unit, provider, quality (ok/unavailable) | 规范化资源与运行时指标；`unavailable` 不写成 0 |
| `health_samples` | ts, gateway_ok, strata_ok, model_loaded, probe_ok, probe_latency_ms, remote_entry_ok, note | 健康探测与状态变化 |
| `stats_5m` / `stats_hourly` / `stats_daily` | bucket_start, source, endpoint, model, status, requests, errors, prompt_tokens, completion_tokens, bytes_in, bytes_out, sessions, duration_sum, ttft_count, ttft_sum, duration_hist_json, ttft_hist_json | 聚合桶；幂等 upsert；直方图桶边界随 schema 版本化，保留策略见 §7.5 |
| `model_installations` | id, model_id, revision, display_name, quant, path, size_bytes, source, license, state (ready/in_use/update_available/corrupted/installed_unverified), external, verified_at, last_used_at, installed_at | 已安装模型注册表；`external=1` 表示只引用不复制 |
| `model_downloads` | id, model_id, revision, state (queued/downloading/paused/verifying/installing/failed/corrupted), bytes_total, bytes_done, speed_bps, mirror, chunks_json, error_class, started_at, updated_at | 下载任务与断点；应用重启后恢复为 paused |
| `model_catalog_cache` | catalog_version, fetched_at, expires_at, signature_ok, payload_json | 远端目录缓存；验签失败不写入 |
| `telemetry_state` | key, value_json | 聚合水位、丢弃计数、保留策略版本、schema 版本 |

## 11. 安全模型

| 风险 | 场景 | 控制 |
|---|---|---|
| tailnet 内其他设备调用 | 默认无 API Key，ACL 又较宽 | 这是明确接受的行为；UI 明示；提供 API Key 开关；ACL 是主边界；日志可按来源显示 |
| Tailscale 账号/设备被攻破 | 攻击者加入 tailnet | 依赖用户保护 Tailscale 账号与设备；可关闭远程或启用 API Key；建议 ACL 限制到个人设备 |
| Strata 管理面外泄 | 远程直接访问 Strata 端口 | Strata 只监听 127.0.0.1；远程只到 FineGateway；路由白名单拒绝管理/监控路径 |
| 公网暴露 | 用户手动开启 Funnel 后，任何知道公网地址的人都能调用 | 默认关闭；只能从高级设置手动开启并二次确认；确认面板默认勾选同时开启 API Key，取消勾选需额外确认；开启后全应用持续显示“公网可达”；不自动开启、不自动回退到 Funnel；关闭即撤销；网关仍只放行推理白名单 |
| 局域网暴露 | 误绑 `0.0.0.0` | 只绑定回环或 `100.x`；代码审计与集成测试断言无 `0.0.0.0` 监听 |
| 提示词/回答泄漏到日志 | 日志或导出包含正文 | Gateway 只记元数据；诊断包默认脱敏；Strata API Monitor 默认关闭且仅显式开启；看板与导出复用同一脱敏白名单 |
| 看板泄漏使用画像 | 统计被远程读取或导出 | 看板 API 只走本机 IPC / Agent socket，不挂网关；不保存 UA 原文与 IP；客户端指纹加盐哈希 |
| 版本升级引入未知行为 | 新 Strata/Tailscale 改变参数或 JSON | 能力清单 + 版本矩阵 + 试运行 + 保留上一版本；未知字段按缺失处理；`unsupported` 不杀运行中服务 |
| 日志文件被其他本地用户读取 | 多用户机器或共享目录 | 日志目录 0700、文件 0600；使用系统日志目录；导出前预览并脱敏；不写密钥/认证头/正文 |
| 模型下载被投毒 | 镜像返回篡改文件 | 目录签名 + 逐文件 SHA-256；镜像只能替换 base URL；校验失败不注册；HTTPS 且不提供忽略证书 |
| 模型体积耗尽磁盘 | 用户连续下载大模型 | 开始前检查总量 × 1.1 + 解压峰值；显示可释放空间；只清理 FineStar 管理的旧 revision |
| 代理导致“卡住” | 系统代理失效或需认证 | 默认跟随系统代理但带超时；失败提供本次直连；日志记录代理来源与错误码 |
| 自启动项被篡改或指向错误路径 | 恶意程序替换登录项 | 注册时记录可执行文件路径与签名摘要；启动自检发现不匹配时禁用自启动并提示，不静默修复 |
| 自启动绕过用户预期 | 用户只想打开应用却自动加载模型 | 两级开关分离；服务自动启动默认关闭且需明确确认；设置页持续显示真实状态 |
| API Key 泄漏 | 截图、日志、命令历史 | 密钥链存储；UI 默认遮罩；CLI `show` 显式才打印；不写入 argv；日志脱敏 |
| 密钥轮换/关闭不生效 | 缓存旧配置 | `ArcSwap` 热更新；测试覆盖即时 401/放行 |
| 未授权本地进程 | 同用户其他程序直接访问回环 | 同用户视为同一信任域，不承诺防御同用户恶意软件；Strata 内部密钥仍避免裸奔 |
| 浏览器跨域/DNS 重绑定 | 恶意网页调用本机 18400 | 不返回 CORS 放行头；无 API Monitor；关闭 Key 时仅影响网络可达来源，网页仍受同源策略限制 |
| 远程大请求/滥用 | 单设备占满槽位 | 请求体上限、连接超时、Strata 并发槽位；日志可观察；必要时 Tailscale ACL/关闭远程/开启 Key |
| 主机侧工具被远程触发 | 用户给 Strata 配置了 MCP/工具 | v1 FineStar 不配置主机侧 MCP 工具；文档提示不要在共享推理服务上挂可执行本机操作的工具 |
| 供应链 | Strata 运行时/更新被替换 | 固定版本、官方签名/校验和；CI 构建与签名；保留已验证版本与回滚说明 |
| Serve 配置冲突 | 误删用户已有的 Tailscale 服务 | 只管理 FineStar 自有端口/条目；不调用全局 reset；操作前读取并记录；失败不扩大修改范围 |

## 12. 可靠性与失败处理

| 场景 | 行为 |
|---|---|
| Strata 启动超时 | 超时后停止重试并展示日志尾部与“重试”；不无限加载 |
| Strata 进程崩溃 | 健康探测发现 → 本机服务标记失败 → 远程入口暂停 → 提供重启与日志 |
| Gateway 启动失败 | 服务不进入可用；远程不发布；UI 指出端口/权限问题 |
| Tailscale 未安装/未登录 | 远程状态显示具体原因；不提供假地址；本机服务不受影响 |
| Serve 入口失败 | 自动尝试直连模式；都失败则远程标记不可用并给出下一步 |
| 远程主机不可达 | 保存的远端仍保留；测试显示具体分类（Tailscale/地址/服务/认证） |
| 设置损坏/迁移失败 | 保留旧库备份；进入可恢复状态；不覆盖模型文件 |
| 应用崩溃 | Gateway 随进程消失；残留 Serve 条目指向关闭的端口；下次启动清理；Strata 自有服务按恢复策略处理 |
| 计量写入失败/队列满 | 推理继续；累加 `telemetry_dropped_total`；看板显示“有 N 条未记录”，恢复后不伪造补齐 |
| 看板数据库损坏 | 服务与本机推理不受影响；可重建聚合（原始事件仍在时）或从空统计开始；不删除模型与配置 |
| 运行时升级失败 | 自动回到上一已验证版本；当前服务按用户选择恢复或保持停止；记录能力差异与失败原因 |
| Tailscale 升级后入口失效 | 远程标记“当前版本未验证/不兼容”；本机推理与看板继续；提示回退或改用直连 |
| 指标字段变化或计数器重置 | 该指标显示“不可用”或从新基线计算；不产生负速率、不补零 |

## 13. 版本兼容与升级

上游至少有三条独立演进线：Strata Control、Strata Engine、Tailscale；此外还有模型格式、应用自身与数据库 schema。FineStar 把“升级”定义为受控的、可验证、可回滚的状态迁移，而不是替换二进制后祈祷兼容。

### 13.1 版本清单与兼容矩阵

| 层次 | 谁负责升级 | FineStar 的行为 |
|---|---|---|
| FineStar 应用 | Tauri Updater，用户确认 | 安装包签名；启动时检查，不强制；保留上一安装包 |
| 数据库 schema | FineStar | 向前迁移 + 迁移前备份；旧版本应用遇到新库时只读或拒绝，不破坏数据 |
| Strata Control | FineStar Runtime Manager | 版本化目录并存；下载、校验、探测、试运行、用户确认、切换、回滚 |
| Strata Engine | Strata 自身的准备/更新机制 | FineStar 只读取版本与能力，不替换引擎内部文件 |
| 模型与量化 | 用户选择 + Strata 计划 | profile 记录运行时要求；升级后不兼容时保留旧运行时，不静默换模型 |
| Tailscale | 用户系统 | 只检测、重新协商、重建 FineStar 自己的入口；不捆绑、不自动更新 |

发布时维护一份机器可读的 `compatibility.json`：应用版本、已验证的 Strata 区间、最低/最高 Tailscale 版本、适配器契约、已知问题。CI 和诊断包都引用同一份清单。

### 13.2 升级流程

1. 检查：读取上游版本与发布清单，展示当前版本、目标版本、已验证状态与变更摘要。
2. 下载：进入版本化暂存目录，校验签名/校验和；失败不覆盖现有运行时。
3. 探测：执行 `--version`、关键 `--help`、`--plan`（dry-run），生成能力清单；不启动模型。
4. 试运行：在空闲端口启动最小服务并做健康探测；失败自动清理，不触碰当前服务。
5. 确认：服务运行中不自动切换；明确提示会中断进行中的请求，用户确认后停止 → 切换 → 启动 → 自检。
6. 回滚：保留当前与上一版本；自检失败自动回滚，或用户一键回到上一版本。回滚不要求重新下载。
7. 记录：升级事件、能力差异、失败原因写入活动与诊断包；不包含密钥或正文。

### 13.3 Tailscale 升级与替换

- 允许三种现实情况：Tailscale 自动升级、用户手动升级、用户改用其他 Tunnel Provider。
- 检测到版本变化时：重新读取 `version` 与 `status --json`；重新探测 Serve/Funnel 能力；撤销并重建 FineStar 自己的入口；更新看板中的入口状态。
- 若新版本不再支持当前入口方式：远程进入“不可用：当前 Tailscale 版本不支持”，本机推理与看板继续工作；提示可回退版本或改用直连模式。
- `TunnelProvider` 是替换点：未来 tailcat、Cloudflare Tunnel 或其他方案实现同一 `probe/publish/unpublish/status` 契约即可，不修改 UI 主流程和看板指标定义。
- 不自动执行 `tailscale up/down`，不修改 ACL，不读取凭据；升级后的首次发布必须仍只针对 FineStar 自有端口。

### 13.4 故障与降级原则

- **推理优先**：任何 Stats、看板、远程入口或可选功能失败，都不能阻止已准备好的本机推理继续服务。
- **未知即降级**：上游字段/命令未知时关闭该能力并明确说明，不用猜测值填充；`unsupported` 只阻止新启动，不杀正在运行的服务。
- **可观测**：能力清单、适配器版本、降级原因、最后成功探测时间都可在“设置 → 关于与诊断”与看板中查看。
- **可回滚**：应用、运行时与配置迁移都保留上一可用状态；回滚路径在发布前验证，不留给事故现场发明。

## 14. 里程碑与验证

### M0：关键假设验证（先做，不写完整 UI）

1. **Strata 契约与升级**：用发布包验证安装到受管目录的可行路径；录制 `--plan`、启动、`--status`、`--stop` 的真实 JSON；验证 `--api-key-env`、后台启动、SSE 取消；用两个版本验证能力清单、并存目录与回滚。
2. **Tailscale Serve / Funnel 所有权与版本变化**：确认当前版本查询/新增/删除单入口的命令与 JSON；确认仅清理 FineStar 条目可行；确认未启用 HTTPS 证书时的失败形态；验证直连 `100.x` 绑定在 macOS/Windows 上可用；验证 Funnel 手动开启、状态识别、撤销及共存；模拟 Tailscale 版本/JSON 变化，确认重新探测与入口重建。
3. **Gateway 兼容性与计量**：OpenAI SDK、Anthropic SDK、Claude Code、Codex CLI、OpenCode 在“无 Key（占位值）”与“有 Key”两种模式下各完成一次流式与工具调用测试；验证 Chat / Responses / Messages 的 usage 字段、流式 usage、TTFT 与中断分类；验证双入口来源归属正确。
4. **模型下载与目录**：验证目录验签、镜像切换、Range 续传、代理回退、校验失败清理与原子安装；在两个平台验证磁盘配额与同卷 rename；确认 `--plan` 可对已下载文件做只读校验。
5. **看板与日志**：验证 1 万条请求下聚合与查询性能；Token 估算占比标注；日志轮转、脱敏、崩溃日志与诊断包；日志中不出现正文、密钥与认证头。
6. **自启动**：macOS 登录项与 Windows 登录启动项在重启/重新登录后的实际行为；系统阻止时的检测；密钥链未解锁、端口冲突、Tailscale 未登录时的失败可见性；托盘不抢焦点。
7. **Tauri 打包**：密钥链读写、托盘常驻、单实例、签名/公证路径、Windows WebView2 与防火墙行为。

### M1：本机可用

首次准备、模型推荐 / 下载 / 校验 / 库管理（含镜像与代理）、模型与配置、服务启停、FineGateway、可选 API Key、本机 Base URL、连接页与复制配置、总览/看板/服务/活动、结构化日志与诊断包、登录后打开应用与自动启动服务、双入口来源归属。

### M2：远程可用

Tailscale Provider 的 Serve / 直连两种 tailnet 模式、远程地址、二维码、远程开关、保存远端主机与测试、远程诊断、托盘与退出确认、崩溃恢复；Funnel 手动开启流程（确认面板、默认联动 API Key、公网标识、独立撤销）；自启动时恢复远程入口与 Funnel 的既有意图。

### M3：交付与 Linux

Linux Agent/CLI/systemd 与可选 linger、`finestar autostart` / `finestar logs` / `finestar stats`、安装包与自动更新、站点文档、许可证与第三方声明、无损升级验证、完整验收测试。

### 后续候选

tailcat Provider、多 API Key 与命名、按来源分别要求 Key、自动写入编码工具配置、Tailscale 身份展示增强、Funnel 访问审计与告警增强。

## 15. 主要风险

| 风险 | 影响 | 应对 |
|---|---|---|
| Strata CLI/JSON 漂移 | 集成中断 | 版本门禁、契约夹具、真实集成冒烟、遇到未知版本不猜测 |
| Strata 安装无法完全无人值守 | 首次体验变差 | M0 先定分发路线；退路是官方安装器或复用已有安装，并在 UI 如实说明 |
| Serve 管理命令随版本变化 | 无法精确清理/创建入口 | M0 验证；所有权记录；失败回退直连；绝不使用 reset |
| Windows 直连模式防火墙 | 回退地址不可达 | 诊断提示 + 优先 Serve；文档给出允许规则，不自动改防火墙 |
| SSE 代理缓冲/取消缺陷 | 用户感知“卡住”或浪费算力 | 专门集成测试：首 token 时间、逐块到达、断开取消、长输出、错误中途 |
| 用户误解“无 Key” | tailnet 内他人可调用 | UI 持续显示访问边界与当前校验状态；开启 Key 一键完成；文档讲清 |
| Apple Silicon 限定 | Intel Mac 无法运行 | 明确支持矩阵；下载页按架构校验，不提供不可用安装包 |
| 模型许可证 | 合规风险 | 下载前展示来源与许可证链接；不把模型打包进应用 |
| 自启动被系统阻止 | 用户以为会自启，实际没有 | 设置页显示真实状态与系统入口；登录时记录结果；失败通知与托盘警示；不静默重试 |
| 登录时密钥链未解锁 | 自动启动拿不到密钥，服务失败 | 分离“应用启动”与“服务启动”；密钥不可用时保持托盘可见并提示解锁后重试；不降级为明文写入 |
| 自启动拖慢登录 | 模型加载占用资源 | 默认只开应用、不开服务；自动启动服务需显式开启；重试上限 1 次；托盘不抢焦点 |
| 日志磁盘增长或泄漏 | 磁盘占满、敏感信息入日志 | 轮转 + 总量上限 + 保留期；结构化脱敏在写入前完成；诊断包导出前预览；测试覆盖密钥/认证头/正文 |
| Token 估算被当成精确值 | 用户误判成本或用量 | `token_source` 分栏与估算占比；UI 标注口径；聚合不与上游 usage 混算 |
| 看板聚合漂移 | 统计与真实请求不一致 | 幂等 upsert；启动补齐水位；原始事件可回溯；一致性校验任务与测试 |
