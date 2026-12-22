# 06 融合设计：原生创作台（借鉴 tela / Tela-H3-Studio 思路）

> 状态：设计稿，未实现。实现级细化见 `docs/07-media-implementation-2026-12-22.md`。
> 原则：Finestar 自己用 Rust + React 原生实现。只借鉴 tela 引擎的 CLI 能力和 Tela-H3-Studio 的产品思路，不复制它的代码、界面、文案或资源。
> 引擎 `tela`、模型权重、CUDA/FFmpeg 由用户自行安装；Finestar 只调用 `tela` 的命令行，和它对 Strata 的方式一致。

## 1. 目标

把本地视频/图片创作能力做成 FineStar 的一个独立工作区，并比 Tela-H3-Studio 做得更好：

| 方面 | Tela-H3-Studio 的做法 | FineStar 的做法 |
|---|---|---|
| 运行形态 | Python Web 服务 + 浏览器页面 | Core 内原生模块 + React 页面，无额外服务 |
| 任务队列 | 进程内队列，关闭页面易丢 | SQLite 持久化队列，重启可恢复，可暂停/取消/重试 |
| 参数组织 | 大量表单字段直接拼命令行 | 强类型 `MediaRecipe` + 编译为 `tela` 参数的独立编译器，可校验、可记录、可复现 |
| 渲染前检查 | 多页诊断 + 手动修复 | 统一预检：显存预算、模型是否就绪、分辨率/帧数限制、磁盘空间 |
| 模型获取 | 自带下载器 + 扫描 ComfyUI | 复用 FineStar 的 `ModelStore / DownloadManager`（分片、校验、断点续传、签名目录），保留扫描已有 ComfyUI 目录 |
| 状态与统计 | 页面内展示 | 写入同一套 SQLite 与事件码，进活动页/看板/日志/诊断包 |
| 提示词助手 | 调外部 OpenAI 接口 | 可选调用本机 FineStar 网关（Strata）或用户配置的接口，默认本地 |
| 画布与设置 | 存在浏览器 localStorage | 存 SQLite，跟随应用备份与迁移 |
| 语言与主题 | 自己一套 | 跟随 FineStar 现有中英文与主题 |
| 与 LLM 抢显存 | 无协调 | `GpuArbiter` 与 Strata 互斥占用 GPU |

不做的事：不复制上游代码。创作任务接口复用现有远程入口（FineGateway + Tailscale + API Key），管理接口只在本机。实现细节见 `docs/07-media-implementation-2026-12-22.md` §8.1。

## 2. 总体架构

```
┌──────────────────── FineStar Desktop (React) ─────────────────────┐
│ 导航：概览 / 看板 / 模型 / 创作 / 远程 / 连接 / 活动 / 设置          │
│ 创作工作区                                                          │
│   ├─ 生成：视频 / 角色替换 / 图片 / 放大 / 分镜                    │
│   ├─ 队列：运行中、排队、历史                                      │
│   ├─ 作品库：缩略图、收藏、对比、复用参数                          │
│   └─ 引擎与模型：tela 版本、显卡、显存预算、模型就绪状态           │
└───────────────────────────────┬────────────────────────────────────┘
                                │ Tauri IPC
┌────────────────────────── finestar-core ───────────────────────────┐
│ media 子系统（新增）                                                │
│   MediaProvider (trait)                                            │
│     └─ TelaProvider：probe / doctor / scan / compile / spawn        │
│   RecipeCompiler：MediaRecipe → tela render 参数                    │
│   MediaQueue：SQLite 持久化队列 + 单 GPU 工作线程 + 进度解析        │
│   OutputStore：作品元数据、缩略图、收藏、清理                       │
│   MediaCatalog：视频/图片模型条目，接入现有 DownloadManager         │
│   PromptEngine：引用标记、分镜、@ 补全、可选 AI 助手                │
│   GpuArbiter：与 Strata 互斥占用 GPU（按设备）                      │
│ 现有 gateway / telemetry / logs / downloads / models 复用或扩展    │
└───────────────┬──────────────────────────────┬──────────────────────┘
                │ 子进程                        │ 只读/管理
        ┌───────▼──────────────┐        ┌──────▼──────────┐
        │ tela（用户自备）      │        │ models/ outputs/ │
        │ render / doctor / scan│       │ SQLite 元数据    │
        └───────┬──────────────┘        └─────────────────┘
                │ CUDA
        ┌───────▼──────────────┐
        │ NVIDIA GPU（与 Strata 仲裁）│
        └──────────────────────┘
```

### 2.1 Core 模块

| 新文件 | 职责 |
|---|---|
| `crates/core/src/media/mod.rs` | 模块入口、对外命令、事件 |
| `crates/core/src/media/provider.rs` | `MediaProvider` trait 与规范化能力清单 |
| `crates/core/src/media/tela.rs` | 定位 `tela`、版本与特性探测、`doctor --json`、`scan`、子进程执行 |
| `crates/core/src/media/recipe.rs` | `MediaRecipe` 类型、校验、预检规则 |
| `crates/core/src/media/compiler.rs` | `MediaRecipe` → `tela render` 参数数组（不经过 shell） |
| `crates/core/src/media/queue.rs` | 持久化队列、状态机、进度解析、取消、恢复 |
| `crates/core/src/media/outputs.rs` | 输出目录、缩略图、收藏、元数据 |
| `crates/core/src/media/catalog.rs` | 媒体模型目录，映射到现有 `ModelStore` |
| `crates/core/src/media/prompt.rs` | 提示词解析（`<Picture N>`、`<Video N>`、`<Audio N>`、分镜）、补全、AI 助手 |
| `crates/core/src/gpu.rs` | GPU 查询与租约 |
| `apps/desktop/src/pages/Studio.tsx` + `pages/studio/*` | 创作工作区 |

复用与扩展：`resources.rs`（显存、磁盘）、`downloads.rs`（模型下载）、`models.rs`（安装记录）、`logs.rs`（新来源 `media`）、`telemetry.rs`（任务耗时统计）、`dialog.rs`（文件选择）、`i18n.ts`（新文案）。

## 3. 数据模型（SQLite 新表）

- `media_jobs`：`id`、`kind`（video/swap/image/upscale/storyboard）、`status`（queued/running/succeeded/failed/canceled）、`recipe_json`、`engine_version`、`model_revision`、`argv_snapshot`（实际命令，脱敏后的路径）、`progress`、`phase`、`created_at`、`started_at`、`finished_at`、`elapsed_ms`、`seed`、`error_code`、`error_detail`、`output_paths`。
- `media_outputs`：`id`、`job_id`、`kind`（video/image）、`path`、`width`、`height`、`duration_ms`、`bytes`、`thumb_path`、`starred`、`created_at`。只记录 FineStar 输出目录内的文件；用户指定的其他位置只记路径不管理。
- `media_recipes`：保存的预设配方（名称、类型、recipe_json、是否内置）。
- `media_model_installs`：`id`、`model_id`、`path`、`source`（managed/scan）、`revision`、`size`、`sha256`、`state`（ready/missing/corrupt）、`verified_at`。
- `media_canvas`（后续）：画布图（节点、连线、分组）存 SQLite，不存浏览器。
- 不写 `tela` 自己的任何数据文件；`tela` 目录保持只读；模型目录只写 FineStar 管理的文件。

## 4. 引擎适配（MediaProvider）

- 定位：设置里指定或自动探测 `tela` 可执行文件（`PATH`、`TELA_ROOT`）。用户自备引擎和模型，Finestar 不包含也不改写它们。
- 探测：`tela --version`、`tela --help`、`tela doctor --json`（显卡、CUDA、内核状态）、`tela scan`（已有模型目录、ComfyUI 目录）。解析失败按“能力缺失”处理，不猜字段。
- 版本协商：沿用 FineStar 对 Strata 的四态：`verified` / `compatible` / `degraded` / `unsupported`。缺失的能力在 UI 关闭对应选项并说明。
- 执行：v1 每个任务启动一个 `tela render` 子进程，参数数组直传（不经 shell），工作目录与输出路径由 Core 决定，输出文件先写任务临时目录，成功后原子移动到作品库。取消即终止子进程组。后续可选 `tela serve` 常驻模式减少模型重复加载；接口不变。
- 进度：解析 `tela` 输出中的进度行（按版本适配），失败时至少给出“运行中/已完成”和耗时，不伪造百分比。

## 5. 配方、编译器与预检

- `MediaRecipe` 按内容建模，不按表单字段堆叠：
  - 通用：`mode`（t2v/i2v/fl2va/swap/image/upscale）、checkpoint、quant、lora 列表、采样（steps、cfg、sampler、shift、knots/preset）、seed、分辨率档位、时长/帧数、音频策略、vram_budget、后处理。
  - 素材：图片、视频、音频引用，各自带顺序与目标尺寸；画布/遮罩/局部重绘。
  - 输出：格式、crf、metadata。
- `RecipeCompiler` 是纯函数：输入配方 + 能力清单 → 参数数组 + 警告。所有参数名来自适配器，UI 不拼命令。
- 校验分三层：
  1. 表单级：必填引用、模式与模型是否匹配（如音频引用需要 Ref2VA）、分辨率对齐。
  2. 预检（渲染前必过）：模型文件存在且校验通过、显存放得下（或可流式）、磁盘空间、帧数/时长规则、GPU 空闲。
  3. 引擎侧：`tela doctor --json` 报告的 CUDA/内核问题。
- 预设：内置常用配方（不同步数/采样、低显存、0.1MP 草稿等），由 Finestar 自己定义；用户可保存/复制/导入导出 JSON（不含模型与作品路径）。
- 每个任务保存 `argv_snapshot` 和 `recipe_json`，作品库可“复用参数”一键回到生成页。

## 6. 两套推理如何不冲突

两套推理是 Strata（LLM，文本）和 tela（视频/图片）。冲突点有三个：显卡显存、系统内存、引擎开关状态。核心原则：**一个物理 GPU 同一时刻只给一个引擎用**。不做同卡共用显存，v1 不抢占正在运行的任务。

### 6.1 GpuArbiter：唯一的显卡分配者

- 租约单位是**物理 GPU 设备号**，不是整台机器。租约字段：`owner`（`llm` / `media`）、`device`、`pid`、`acquired_at`、`state`（free / held / pending_switch）。写入配置并在启动时校验进程是否还活着，崩溃残留自动清理。
- 由 Core 的 `GpuArbiter` 统一发放。Strata 启动、媒体任务开始前都必须申请，不能绕过。
- 申请结果只有三种：`granted`（拿到）、`busy`（被别人占用，附占用者与原因）、`unsupported`（显卡不可用）。

### 6.2 三种使用模式（用户在设置里选）

| 模式 | 适用 | 行为 |
|---|---|---|
| **按卡分工（推荐，多卡）** | 有 2 张及以上 NVIDIA 卡 | 设置每张卡的角色：`LLM` / `创作` / `未分配`。Strata 用 `LLM` 卡，tela 用 `--device <创作卡>`。两边可同时运行，互不影响。 |
| **单卡互斥（默认，单卡）** | 只有 1 张卡，或不愿分工 | 同一时刻只有一个引擎持有租约。另一个引擎启动前需用户确认停止前者，或排队等待。 |
| **挂起切换（可选自动）** | 用户开启“自动互让” | 切换时先看占用者是否空闲：Strata 无进行中的请求 → 自动停止；创作队列无运行中任务 → 暂停队列并释放。正在运行的任务/请求不会被自动打断，只提示等待或由用户手动取消。 |

### 6.3 具体规则

**Strata 启动时：**
- 目标卡空闲 → 发放租约，`owner=llm`，正常启动。
- 目标卡被创作占用：
  - 有运行中的创作任务 → 弹窗“创作任务正在使用显卡（任务名、阶段、已用时间）”，选项：等到完成后启动 / 取消。不自动取消任务。
  - 创作空闲（无运行中任务）→ 选项：“停止创作队列并启动 LLM”（释放租约）/ 取消。开启“自动互让”时直接执行前者。
- 顶栏“启动”按钮在 `busy` 时禁用，并显示占用原因。

**媒体任务开始时：**
- 队列调度器只对“已拿到租约的卡”弹出任务。拿不到就留在 `queued`，状态显示“等待显卡”。
- 目标卡被 Strata 占用：
  - Strata 有进行中的请求 → 提示“LLM 正在处理请求，稍后自动开始 / 立即停止并开始”（停止走现有 stop 流程，等租约释放，超时则任务失败并说明）。
  - Strata 空闲 → 默认提示确认；开启“自动互让”时直接停止 Strata 后开始。
- 用户选“稍后” → 任务留在队列，Strata 释放后自动开始。

**租约持有期间：**
- 顶栏状态区显示显卡占用者，例如“GPU 0 · LLM”“GPU 0 · 创作任务”，看板/概览的资源卡显示同一信息。
- 另一引擎的相关操作禁用并写明“显卡由创作台占用”或“显卡由 LLM 服务占用”。
- 生成页显示当前显卡空闲显存、`--vram-budget` 设置和预估占用。

**释放时机：**
- 媒体：v1 每个任务一个 `tela render` 进程，进程退出即释放。队列继续用同一张卡时重新申请，避免长时间占卡。
- Strata：服务停止或用户点击停止时释放。
- 应用退出：停掉自己启动的引擎并释放全部租约。
- 定期核对：用 `nvidia-smi` 查实际进程与显存；发现租约与真实情况不符则修正并写日志 `GPU_LEASE_*`。

**系统内存与磁盘（次要冲突）：**
- tela 加载 20 GB 级模型还会大量占用内存和磁盘读。预检时检查可用内存与输出盘空间，不足时给出警告或阻止开始；同一机器另一张卡在跑 LLM 时，内存检查按两边合计估算。
- 内存只做提示，不做硬锁（硬锁只针对 GPU 设备）。

**单卡显存不够时：**
- 预检给出建议：换 INT4/NVFP4 权重、降低分辨率或帧数、设 `--vram-budget`、或先用 LLM 或创作其中一个。
- 任何“仍然尝试”都必须显式确认，结果写进任务日志。

### 6.4 队列本身

- 单个媒体工作线程按优先级执行；队列持久化，应用重启后把 `running` 标记为“已中断”（未完成的临时文件清理），用户可重试或重新排队。已完成任务不重跑。
- 任务状态：`queued → preparing → running → finishing → succeeded / failed / canceled`；`queued` 附带原因“等待显卡 / 等待队列”。
- 取消：终止子进程组，清理临时输出，不产生半成品记录。暂停队列只阻止新任务开始，不中断当前任务。
- 完成后：写 `media_outputs`、发系统通知和应用内 toast（沿用现有机制），事件码 `MEDIA_JOB_*`。
- 平台限制：仅 Windows/Linux + NVIDIA。macOS 显示不可用原因。没有 `tela` 或 `doctor` 失败时给出具体步骤。

## 7. tela 模型一条龙

目标：用户不用看命令行和 Hugging Face 页面，在 FineStar 里完成“装引擎 → 备运行库 → 选套餐 → 下载模型 → 校验就绪”。

### 7.1 tela 的目录约定（适配基础）

- 模型根目录由 `TELA_MODELS` 指定，默认 `~/.tela/models`。子目录：`diffusion_models/`、`text_encoders/`、`vae/`、`loras/`、`refmods/`、`plato_keys/`、`model_patches/`、`latent_upscale_models/`、`vae_approx/`、`dials/`。
- `tela` 解析只给文件名时依次查：`TELA_MODELS` → 用户可选的 ComfyUI 目录（只读）→ Hugging Face 缓存（只读）。
- 所以 FineStar 下载的模型写入用户选定的 `TELA_MODELS`，沿用其子目录结构；已有的 ComfyUI/缓存文件只登记、不复製不移动。

### 7.2 环境向导（首次进入创作）

按顺序检查，每一步失败都给出原因和单一修复动作：

1. **显卡与驱动**：`nvidia-smi` 读型号、显存、驱动、计算能力（`sm_86 / sm_89 / sm_120 / sm_121`）。没有 NVIDIA 卡 → 说明不支持。
2. **tela 引擎**：已安装则读取版本；没有则推荐对应 CUDA 构建（cu128 / cu134），从官方 Release 下载压缩包并校验 SHA-256，解压到 FineStar 管理目录（默认 `~/.tela/bin/`）。也允许用户指定已有 `tela`。
3. **运行库与 FFmpeg**：以 `tela doctor --json` 的结果为准，列出缺项；缺 FFmpeg 时从受信任来源下载并只对 tela 子进程生效，缺 CUDA 运行库时引导对应修复。
4. **用途**：视频生成 / 角色替换 / 高清图片 / AI 放大（可多选）。
5. **推荐套餐**：按显卡架构与显存给出 1 个推荐套餐 + 可选低显存或高显存套餐，显示总大小、磁盘剩余、预计下载时间；可展开逐文件调整。
6. **一键下载**：进入下载中心执行；完成后自动跑 `tela doctor --json` 和模型清单核对，全部就绪即进入生成页。

任何时候可跳过向导，在“引擎与模型”页单独安装或修复某一项。

### 7.3 媒体模型目录与套餐

- 新增带签名的 `media_catalog.json`（`schema: 1`，内置快照 + 远端验签更新，沿用 LLM 目录做法）。
- 模型条目字段：`id`、`role`（dit / text_encoder / vae / audio_vae / image_vae / lora / upscaler）、`filename`、`subdir`、`repo`（Hugging Face `org/repo`）、`revision`、`size`、`sha256`、`license`、`gated`、`min_arch`、`min_vram_gb`、`precision`（int8 / int4 / nvfp4 / bf16）、`mirrors`。
- 套餐（bundle）是按用途组合的一组模型，例如：
  - 视频·标准 INT8：Ref2VA DiT + FL2VA DiT + Qwen3-VL 32B INT8 文本编码器 + 视频 VAE + 音频 VAE + LightX2V 8 步 LoRA（约 80 GB 级）。
  - 视频·低显存 INT4：INT4 版 DiT 与文本编码器 + 必需的 VAE/LoRA（约 40 GB 级），适合 6–16 GB 卡。
  - 图片·16MP：Image DiT + 2D Image VAE（Ostris）。
  - Blackwell NVFP4：仅 `sm_120/121`，条目在不支持时置灰并说明。
  - 角色替换、AI 放大（RelayVSR / SeedVR2）各自独立套餐。
- 每个套餐显示：总大小、文件清单、许可证、是否有许可门、适配判定（适配 / 显存偏低 / 架构不支持）。
- 条目里的文件名与子目录以 `tela` 官方文档和 `tela doctor` 能识别的为准；目录随 `tela` 升级会变化，按版本分段维护。

### 7.4 下载与安装

- 复用现有 `DownloadManager`：多镜像、Range 分片并发、断点续传、暂停/取消、限速、系统代理、下载事件。
- 下载前：检查磁盘空间（总大小 + 安装余量），不足则阻止并显示可清理项；检查文件是否已存在（大小 + SHA-256 一致直接登记为已就绪，不重复下载）。
- 来源：`huggingface.co` 的 LFS 文件，支持 Range。可选镜像（用户配置）必须提供同一 SHA-256 才参与。
- 下载中：先写 `.part` 临时文件到同盘目录，完成后校验 SHA-256，再原子改名为目标文件名；不产生半成品注册。
- 许可门模型（如 Ideogram 4.6）：不代替用户同意。界面给出打开许可页面的按钮和步骤；用户在浏览器接受后，可粘贴只读 access token（存系统密钥链，只在访问 `huggingface.co` 时发送，不写日志）完成下载；或检测其 Hugging Face 缓存中已有文件时直接登记。
- 已有资产：调用 `tela scan` / `doctor --json` 或扫描配置的 ComfyUI 目录与 HF 缓存，把已有文件登记为 `source=scan`，不移动、不复制、不删除用户文件。
- 下载与渲染可并行（网络与 GPU 不冲突），但校验和安装不阻塞正在运行的渲染；同一模型正在被任务使用时不允许删除。
- 管理：模型页显示每个套餐/文件的已安装、缺失、损坏（校验失败）；支持单文件修复、清理 FineStar 管理的文件、查看占用。删除只删 `source=managed` 的文件。

### 7.5 就绪与依赖

- 安装完成后更新 `media_model_installs`，再跑一次 `tela doctor --json`，只有 doctor 认可且校验通过才标为“就绪”。
- 生成页按模式检查依赖：例如“角色替换”需要 Ref2VA DiT + 文本编码器 + VAE；缺什么就在预检里列出并能直接打开下载。
- 模型升级：目录用固定 `revision`；新版本写新条目，不自动替换正在用的文件，由用户确认后切换。
- 全部下载与校验状态进下载中心和事件日志（`MEDIA_MODEL_*`），不进 LLM 模型统计。

## 8. 作品

- 默认在 FineStar 数据目录的 `media/outputs/<日期>/`，每个作品旁边写 JSON 快照；生成缩略图（视频抽帧）；作品库按类型、日期、收藏过滤；支持删除（只删 FineStar 管理的文件）、对比查看、导出到用户选择的位置。
- 元数据快照格式由 Finestar 定义（`schema: 1`），与上游 meta.json 无关。

## 9. 界面

导航在“模型”后新增 **创作**。工作区顶部是该模块独有的状态条（引擎就绪 / 未安装 / GPU 忙），不影响现有全局状态。

| 视图 | 内容 |
|---|---|
| 生成 | 左侧素材与提示词，右侧参数。基础模式只露常用项；专业模式显示全部采样、量化、LoRA、显存预算。按模式切换表单（视频、角色替换、图片、放大、分镜）。底部“预检并加入队列”。 |
| 队列 | 运行中（阶段、进度、预计耗时、取消）、排队（拖动排序、暂停）、历史（重试、查看日志、复用参数）。 |
| 作品库 | 网格缩略图、过滤、收藏、详情、复用参数、删除、导出。 |
| 引擎与模型 | `tela` 路径与版本、`doctor` 结果、GPU 选择、显存/内存预算、模型就绪清单、扫描目录。 |

提示词编辑器：引用资产显示为 chips，输入 `@` 或 `＠` 补全引用，分镜以镜头卡片组织；语法高亮只为可读性，不影响最终字符串。这些是产品思路，代码与界面全部自行编写。

## 10. 路线图

| 阶段 | 内容 | 验收 |
|---|---|---|
| M0 适配验证 | 用已安装的 `tela` 和模型：Core 完成定位、版本探测、`doctor --json`、一次 `tela render`，解析输出并生成作品记录 | 命令行能跑通的配方，通过 FineStar 也能跑通并拿到产物 |
| M1 Core | `MediaRecipe`、编译器、SQLite 表、持久队列、取消、输出与缩略图、GpuArbiter（单卡互斥 + 按卡分工） | 重启后队列可恢复；Strata 与创作任务不会同时占同一张卡；多卡可各用一张 |
| M2 界面 | 创作页：生成（视频/图片）、队列、作品库、引擎与模型 | 全程不打开外部页面即可完成一次生成 |
| M2.5 一条龙 | 环境向导（显卡→引擎→运行库/FFmpeg）、媒体模型目录与套餐、下载/校验/已有目录扫描、就绪检查 | 新机器按向导完成安装后，不输入命令即可生成第一个作品；已有 ComfyUI 模型不被重复下载 |
| M3 专业功能 | 角色替换/放大/分镜、LoRA 与采样编辑、预设、预检、提示词引用与 AI 助手、通知 | 复用参数能复现同一结果（固定 seed 时） |
| M4 扩展 | 本地 LLM 提示词助手；可选常驻 `tela serve`（租约随服务生命周期）；无限画布 | 画布数据存 SQLite 并可恢复 |

## 11. 边界与风险

- 不复制上游代码或资源；若未来要直接复用某段实现，先确认许可证再单独评审。
- `tela` 的 CLI 参数会随版本变化。适配器按版本分段，用真实二进制录制夹具做契约测试；未知版本不猜参数。
- 进度解析依赖 `tela` 输出格式，格式变化时降级为阶段显示。
- GPU 显存估算不保证准确，预检失败允许用户显式“仍然尝试”，结果写日志。
- 引擎、CUDA、模型权重由用户自备，许可与安装责任清晰。

## 12. 待确认

1. 目标平台是否只做 Windows 验证？Linux 是否同步？
2. 首版是否只做 Windows + NVIDIA，macOS 显示不可用？
3. AI 提示词助手默认用本机 Strata 还是外部接口？
4. ~~是否需要远程（手机/Tailscale）查看作品或提交任务？~~ 已确定：支持。复用现有远程入口和 API Key，见 `docs/07-media-implementation-2026-12-22.md` §8.1。
