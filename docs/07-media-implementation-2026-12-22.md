# 07 原生创作台实现设计

> 配套 `docs/06-tela-studio-integration-2026-12-22.md`。本文件写到可以直接拆任务实现的粒度。
> 范围：M0–M2.5（引擎适配、队列与 GPU 互斥、界面、模型一条龙）。M3/M4 只列接口预留。

## 1. 现状对齐

| 现有机制 | 位置 | 复用方式 |
|---|---|---|
| 本地控制 HTTP（UI 只调 `/api/*`） | `crates/core/src/http.rs` | 新增 `/api/media/*` 路由 |
| 运行时状态、配置、启停 | `crates/core/src/runtime.rs` | 加 `media` 字段与模块；启停 Strata 和媒体队列共用一个 `GpuArbiter` |
| 配置 | `AppConfig` + `config.json` | 增加 `media_*` 字段，全部 `#[serde(default)]` |
| 密钥 | `SecretFile` + `secrets.json` | 增加 `hf_token`（只在访问 huggingface.co 时发送） |
| 模型下载 | `downloads.rs` + `downloads.json` | 抽出通用单文件任务，媒体模型复用 Range/断点/校验/暂停 |
| 安装器 | `install.rs` | 复用下载、SHA-256、解压、原子移动 |
| GPU 读数 | `resources.rs`（`nvidia-smi`） | 扩展为 GPU 列表（索引、名称、显存、计算能力） |
| SQLite | `telemetry.rs`（`telemetry.sqlite`，单写线程） | **不混入**。新建 `media.sqlite`，由 media 模块自己管理 |
| 网关 | `gateway.rs`、`routes.rs` | 白名单新增媒体远程路由；鉴权、来源标记、request id、计量复用；媒体请求由 Core 本地处理，不代理到 Strata |
| 下载加速 | `accel.rs`（`hf_endpoint` 默认 `hf-mirror.com`、GHSpeed GitHub 镜像池） | 媒体模型下载、引擎安装直接复用 |
| 事件/日志 | `runtime.log(level, component, event, msg)` | `component = "media"`，事件码见 §9 |
| 前端 | `api.ts` / `types.ts` / `App.tsx` / `pages/*` | 新增导航项 `studio` 与 `pages/Studio.tsx` 等 |

约束回顾：不引用 Tela-H3-Studio 代码；`tela` 引擎、FFmpeg、模型权重由下载器按官方来源获取或用户已有；不修改 `tela` 与模型目录里用户已有的文件。

## 2. 文件与模块清单

```
crates/core/src/
  gpu.rs                 显卡枚举、租约、冲突判断（新）
  media/
    mod.rs               对外导出、MediaSnapshot
    config.rs            MediaConfig（AppConfig 子结构）
    provider.rs          MediaProvider trait、MediaCaps、MediaProbe、MediaDoctor
    tela.rs              定位 tela、版本/help/doctor/scan、run_render
    recipe.rs            MediaRecipe、MediaRef、校验与预检
    compiler.rs          MediaRecipe → argv（纯函数）
    queue.rs             持久队列、工作循环、状态机、取消、重启恢复、进度解析
    store.rs             media.sqlite（jobs/outputs/recipes/model_installs）
    outputs.rs           作品文件、元数据快照、缩略图、导出/删除
    catalog.rs           media_catalog.json 类型、加载、验签、适配评分、bundle
    models.rs            模型就绪检查、扫描已有目录、HF token 下载入口
    prompt.rs            （M3 占位）引用解析与 AI 助手接口
apps/desktop/src/
  pages/Studio.tsx       工作区外壳与子导航
  pages/studio/Generate.tsx
  pages/studio/Queue.tsx
  pages/studio/Gallery.tsx
  pages/studio/EngineModels.tsx
  pages/studio/SetupWizard.tsx
  pages/studio/RecipeForm.tsx     按 kind 渲染字段
  pages/studio/RefPicker.tsx      图片/视频/音频引用
  mediaApi.ts                     /api/media/* 的 TS 包装
```

`AppPaths` 增加：`media_db_path: data_dir.join("media.sqlite")`、`media_dir: data_dir.join("media")`、`media_leases_path: data_dir.join("gpu_leases.json")`。

## 3. 配置（`AppConfig` 新字段）

| 字段 | 默认 | 说明 |
|---|---|---|
| `media_tela_bin` | `"tela"` | 可执行文件名或绝对路径；空 = 自动探测（`TELA_ROOT/bin`、`PATH`、`~/.tela/bin`） |
| `media_models_dir` | `""` | 空 = `~/.tela/models`；传给 tela 的 `TELA_MODELS` |
| `media_output_dir` | `""` | 空 = `data_dir/media/outputs` |
| `media_gpu_mode` | `"exclusive"` | `exclusive`（单卡互斥）/ `partition`（按卡分工） |
| `media_gpu_device` | `null` | 创作使用的 GPU 索引；空 = 自动选 |
| `llm_gpu_device` | `null` | LLM 使用的 GPU 索引；空 = 0 |
| `media_auto_yield` | `false` | 自动互让（只对空闲引擎生效） |
| `media_ffmpeg_dir` | `""` | 空 = 自动探测 |
| `media_vram_budget_gb` | `null` | 传给 `--vram-budget`；空 = 不传 |
| `media_setup_done` | `false` | 完成过首次向导 |
| `media_remote_max_queued` | `8` | 远程 API 同时排队 + 运行的任务上限，超出返回 429 |
| `media_remote_priority` | `10` | 远程任务优先级数值（越大越先；本机交互默认 0，实际用反向排序：数值小的先跑）|
| `media_upload_max_mb` | `1024` | 远程上传素材大小上限（MB） |

下载加速不新增字段：继续用现有 `hf_endpoint`（默认 `https://hf-mirror.com`，内置预设 `hf-mirror.com` / `huggingface.co`）和 `github_mirror`（默认 `ghspeed`，可填镜像前缀或 `direct`）。

`secrets.json` 新字段：`hf_token: Option<String>`。

配置校验：`partition` 模式下 `media_gpu_device != llm_gpu_device`，否则保存失败并提示；`exclusive` 模式忽略两者差异，统一使用 `media_gpu_device`（LLM 用 `llm_gpu_device`，都为空则都视为 0）。

## 4. GpuArbiter（`gpu.rs`）

### 4.1 类型

```rust
pub enum GpuOwner { Llm, Media }

pub struct GpuLease {
    pub owner: GpuOwner,
    pub device: u32,
    pub pid: Option<u32>,
    pub label: String,          // "LLM 服务" / "创作任务 <id 前 8 位>"
    pub acquired_at: i64,
}

pub struct GpuInfo { pub index: u32, pub name: String, pub vram_total_mb: u64,
                     pub vram_used_mb: u64, pub arch: Option<String> }

pub enum LeaseResult {
    Granted(GpuLease),
    Busy { holder: GpuLease, reason: BusyReason },
}
pub enum BusyReason { Use, Idle }   // Use = 持有者有进行中的工作；Idle = 空闲可让出
```

`GpuArbiter { state_path, leases: Mutex<Vec<GpuLease>>, list: Mutex<Vec<GpuInfo>>, notify: tokio::sync::Notify }`

方法：

- `snapshot() -> GpuView`（给 `/api/snapshot`）
- `refresh_gpus() -> Vec<GpuInfo>`：`nvidia-smi --query-gpu=index,name,memory.total,memory.used,compute_cap --format=csv,noheader,nounits`；解析失败 → 空列表，不报假数据。
- `request(owner, device, label) -> LeaseResult`：同卡已有其他 owner 的租约则 `Busy`；同 owner 已持有则直接返回已有租约。
- `release(owner, device)`、`release_all()`。
- `reconcile()`：启动时和应用退出时调用；租约里记录的 pid 已不存在 → 清除；持久化到 `gpu_leases.json`。
- `update_label(owner, device, label)`：媒体任务切换时更新显示。

`BusyReason::Use/Idle` 由调用方决定，不放在 `gpu.rs` 里，避免循环依赖：

- LLM 是否忙碌：`ServiceState` 为启动中/运行中且有活动请求（`live.active_streams > 0`）或启动过程中 → `Use`；服务已运行且无活动请求 → `Idle`。
- 媒体是否忙碌：队列有 `running` 任务 → `Use`；只有 `queued` 或空闲 → `Idle`。

### 4.2 与现有启停的接入点

**Strata 启动（`runtime.start_service`）**

1. 在真正 spawn Strata 前计算 `device = cfg.llm_gpu_device.unwrap_or(0)`。
2. `request(Llm, device, "LLM 服务")`。
3. `Busy` 时不启动，返回错误类型 `StartError::GpuBusy { holder, reason }`。HTTP `/api/service/start` 映射为 409：
   ```json
   { "ok": false, "code": "gpu_busy", "data": { "holder": {...}, "reason": "use|idle" } }
   ```
   `api.ts` 的 `postAction` 识别 `code`，`App.tsx` 弹确认框：
   - `reason=use`：显示“创作任务 <label> 正在使用 GPU <n>（阶段、已用时间）”。选项：关闭 / 等到完成后自动启动（前端定时重试，最多每 3 秒一次，用户可取消等待）。
   - `reason=idle`：选项：`停止创作队列并启动`（调用 `POST /api/media/queue/pause` + `POST /api/media/gpu/yield` 后重试启动）/ 取消。
   - `cfg.media_auto_yield` 且 `reason=idle`：直接执行让出再启动。
4. 启动成功后 `update_label(Llm, device, format!("LLM · {}", model_name))`。
5. `stop_service` 在 Strata 进程确认退出后调用 `release(Llm, device)`（失败路径同样释放）。

**媒体队列（`media::queue` 工作循环）**

1. 取下一个 `queued` 任务，计算 `device = media_device()`。
2. `request(Media, device, "创作任务 <id>")`。
3. `Granted` → 开始执行。
4. `Busy { holder, reason }`：
   - `reason=Use`（Strata 启动中或有请求）：任务保留在队列，原因写 `waiting_gpu: "llm_busy"`；`auto_yield=false` 时发事件让 UI 显示提示，工作循环等待 `Notify` 或 2 秒轮询重试。UI 给用户按钮“停止 LLM 并开始”：先 `POST /api/service/stop`，再 `POST /api/media/queue/resume`。
   - `reason=Idle`（Strata 运行但空闲）：`auto_yield=true` → 队列调用 `AppRuntime::stop_service()`（走现有流程，会同时释放租约），再申请；`false` → 同 `Use` 的等待方式，UI 显示“LLM 服务空闲，停止后开始”。
   - 说明：队列不直接调用内部函数，`media` 只依赖一个注入的 `MediaHost` 接口（`is_llm_idle()`, `stop_llm()`），由 `runtime.rs` 实现，避免模块循环依赖。
5. 任务结束（成功/失败/取消）→ `release(Media, device)`。所以每个 `tela render` 进程只在运行时占租约。下载、队列等待不占租约。

**多卡 `partition`**

- 不判断另一张卡；`request` 只按 `device` 索引查租约。LLM 启动只检查 `llm_gpu_device`，媒体只检查 `media_gpu_device`。
- `exclusive` 模式仍按卡发租约，只是两边默认用同一张卡才会冲突；如果用户只改了一边设备号，等价于自动分工。

**顶栏与快照**

- `Snapshot` 增加 `gpu: { llm_device, media_device, mode, leases: [{owner, device, label}], media_running: bool }`。
- `App.tsx`：`gpu` 中有 Media 租约且当前 `ls` 是 LLM 启动按钮时，按钮置灰，`title` 写占用原因。停止按钮始终可用。
- 应用退出：`quit_with_service` 现有流程里追加 `media_stop_all()`（终止正在运行的渲染子进程组、`release_all()`）。

### 4.3 冲突边界

- 同卡共用显存：v1 不提供。
- 正在运行的渲染任务不被自动杀死。取消只能用户显式操作。
- 系统内存检查放在媒体预检里（读取可用内存与估算需求），超限给警告并要求确认；不纳入租约。
- 租约崩溃残留：启动时 `reconcile()`；发现同一 GPU 实际已被外部 `tela` 或 Strata 进程占用（`nvidia-smi` 计算进程），记录日志 `GPU_EXTERNAL_USE`，UI 提示但不自动归类。

## 5. 数据模型（`media.sqlite`）

新建库，打开时执行迁移：

```sql
CREATE TABLE IF NOT EXISTS schema_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE IF NOT EXISTS media_jobs (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,                  -- video | image | swap | upscale
  status TEXT NOT NULL,                -- queued | preparing | running | finishing | succeeded | failed | canceled | interrupted
  waiting_reason TEXT,                 -- gpu_llm_busy | gpu_llm_idle | none
  recipe_json TEXT NOT NULL,
  argv_json TEXT,                      -- 实际参数（不含密钥）
  engine_version TEXT,
  model_id TEXT,
  seed INTEGER,
  progress REAL,                       -- 0..1，可为空
  phase TEXT,
  exit_code INTEGER,
  error_code TEXT,
  error_detail TEXT,
  output_path TEXT,
  priority INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  finished_at INTEGER,
  elapsed_ms INTEGER
);

CREATE TABLE IF NOT EXISTS media_outputs (
  id TEXT PRIMARY KEY,
  job_id TEXT NOT NULL,
  kind TEXT NOT NULL,                  -- video | image
  path TEXT NOT NULL,
  thumb_path TEXT,
  bytes INTEGER,
  width INTEGER, height INTEGER, duration_ms INTEGER,
  starred INTEGER NOT NULL DEFAULT 0,
  deleted INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS media_recipes (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  recipe_json TEXT NOT NULL,
  builtin INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS media_model_installs (
  model_id TEXT PRIMARY KEY,
  path TEXT NOT NULL,
  source TEXT NOT NULL,                -- managed | scan
  revision TEXT,
  size INTEGER,
  sha256 TEXT,
  state TEXT NOT NULL,                 -- ready | missing | corrupt
  verified_at INTEGER
);
```

索引：`media_jobs(status, priority, created_at)`、`media_outputs(created_at desc)`、`media_outputs(starred, created_at)`。

队列恢复规则：启动时 `UPDATE media_jobs SET status='interrupted', phase='app_restart' WHERE status IN ('preparing','running','finishing')`。不自动重跑，UI 提供“重试”。

状态机：

```
queued ──(拿租约/预检通过)──▶ preparing ──▶ running ──▶ finishing ──▶ succeeded
  ▲                              │                │
  └──(取消/等待可重排)            └──失败/取消─────┴──▶ failed / canceled
preparing/running/finishing ──(应用重启)──▶ interrupted ──(用户重试)──▶ queued
```

## 6. 配方与编译器

### 6.1 `MediaRecipe`（JSON 存库，`schema: 1`）

公共字段：

```rust
pub struct MediaRecipe {
    pub schema: u32,                 // 1
    pub kind: MediaKind,             // video | image | swap | upscale
    pub prompt: String,
    pub model_id: String,            // 对应目录 id，如 "minimax_h3_ref2va_int8"；空 = 按 kind 自动选就绪的首选
    pub refs: Vec<MediaRef>,         // 顺序即 <Picture N>/<Video N>/<Audio N> 编号
    pub steps: Option<u32>,
    pub cfg: Option<f32>,
    pub sampler: Option<String>,     // euler | lcm | ...
    pub shift: Option<String>,       // 如 "6/3"
    pub preset: Option<String>,      // 采样预设，如 "pika-6step"
    pub knots: Vec<f32>,             // 非空时传 --knots
    pub loras: Vec<LoraRef>,         // { model_id 或文件, strength, fold }
    pub seed: Option<i64>,           // None = 随机，入库后固定记录实际 seed（-1 也行）
    pub vram_budget_gb: Option<u32>,
    pub quant: QuantSpec,            // dit / text / vae_video_dec
    pub size: Option<(u32, u32)>,    // 或由图片档位换算
    pub mp_tier: Option<f32>,        // 0.1 / 0.4 / 0.5 / 0.7 / 0.98 / 1.5 / 2.0 ...
    pub frames: Option<u32>,         // 与 duration_secs 二选一
    pub duration_secs: Option<f32>,
    pub audio: Option<AudioMode>,    // none | generate | forced
    pub upscale: Option<UpscaleSpec>,
    pub output: OutputSpec,          // format, crf, metadata
}
```

按 `kind` 的字段约束（由 `recipe.rs::validate` 检查）：

| kind | 必填 | 禁止/示例 |
|---|---|---|
| `video` | prompt、model（Ref2VA 或 FL2VA） | 有音频引用或角色图 → Ref2VA；首尾帧 → FL2VA；`refs` 角色：`image/video/audio/first_frame/last_frame` |
| `swap` | 至少 1 个角色图或视频 + 1 个引导视频 | 使用 Ref2VA / Viggle 预设 |
| `image` | prompt、model（Image 或任意） | 只需图片引用；`frames=1` 由编译器推导 |
| `upscale` | `refs` 1 个源文件（视频或图片）、upscale 规格 | 不需要 prompt/checkpoint 时编译器走 `--upscaler` 独立命令 |

`MediaRef { path: String, role: RefRole, target: Option<String> }`，`path` 必须在允许的目录内（作品库、上传素材目录 `data_dir/media/inputs/`，或用户通过文件选择器选中的文件，启动时再校验文件仍存在且为普通文件）。

### 6.2 `RecipeCompiler`（纯函数）

```rust
pub fn compile(recipe: &MediaRecipe, caps: &MediaCaps, env: &CompileEnv)
    -> Result<CompiledJob, Vec<RecipeIssue>>
```

- `CompiledJob { argv: Vec<String>, env: Vec<(String,String)>, output_ext: String, expects_video: bool }`
- 只使用绝对路径与 `caps` 声称支持的参数名；不支持的能力返回 `RecipeIssue { code, field, message }`，不静默丢参数。
- 不猜模型：`model_id` 必须在 `caps.models` 中找到就绪路径；找不到返回 `issue(code="model_missing")` 并带建议模型/下载 id。
- `--prompt` 超长时写 `data_dir/media/tmp/<job_id>/prompt.txt`，传 `--prompt @<path>`；任务结束后由 Core 删除临时目录。提示词正文不写日志。
- 输出路径由 Core 生成：`<tmp>/<job_id>.<ext>`；成功后移动到 `outputs/<YYYY-MM-DD>/<job_id>.<ext>`，旁边写 `<job_id>.meta.json`（`schema: 1`，内容：recipe、argv、engine_version、耗时、seed、尺寸、模型 revision）。
- 示例（视频 FL2VA）：
  ```
  tela render --checkpoint <abs path> --quant dit=int8 --quant text=int8
    --lora <abs>:1.0:fold --size 736x1312 --frames 73 --audio generate
    --seed 42 --prompt @<tmp>/prompt.txt -o <tmp>/<job>.mp4
  ```
  参数名与写法以 `tela --help` 实测为准，夹具放在 `crates/core/tests/fixtures/media/`。

### 6.3 预检 `preflight(recipe, &caps, &store, gpu) -> Vec<PreflightItem>`

按序检查，返回 `{level: ok|warn|error, code, message, action?}`：

1. 平台：Windows/Linux，且 `gpu.list` 非空；macOS → `unsupported`。
2. 引擎：`tela` 可执行 + 版本在支持区间 + `doctor` 关键项通过。
3. 模型：所需 checkpoint、文本编码器、VAE、LoRA、放大器文件存在且 `state=ready`，引擎架构/显存适配。缺项附 `download_model_ids`。
4. 显卡：当前 GPU 空闲显存 / 总显存与估算占用；不足给出建议（换 INT4/降低档位/设 vram-budget）；租约冲突提示。
5. 磁盘：输出盘空间 ≥ 100 MB（视频按时长倍数）；模型盘在下载时另算。
6. 系统内存：可用内存 + 估算模型加载内存；不足警告。
7. 输入：引用文件存在、类型与角色匹配、分辨率/时长符合引擎规则。
8. 渲染限制：帧数规则、分辨率上限、分镜/提示词长度限制。

`POST /api/media/jobs` 顺序：validate → preflight；有 `error` 默认拒绝并返回全部检查项；界面可带 `force: true` 只对 `warn` 和显存/内存不足放行，`unsupported`/`model_missing` 不能强制。

## 7. 媒体模型目录与下载

### 7.1 `media_catalog.json`

随应用内置（`include_str!`，仿 `catalog.rs`），结构：

```json
{
  "schema": 1,
  "catalog_version": 1,
  "generated_at": "2026-12-20T00:00:00Z",
  "models": [
    {
      "id": "h3_ref2va_int8",
      "display_name": "MiniMax-H3 Ref2VA INT8",
      "role": "dit",
      "filename": "minimax_h3_ref2va_pruned_int8_convrot.safetensors",
      "subdir": "diffusion_models",
      "repo": "Comfy-Org/MiniMax-H3",
      "revision": "<pinned commit>",
      "subpath": "diffusion_models/minimax_h3_ref2va_pruned_int8_convrot.safetensors",
      "size": 22548578304,
      "sha256": "<from HF LFS oid>",
      "license": "见模型页",
      "license_url": "https://huggingface.co/Comfy-Org/MiniMax-H3",
      "gated": false,
      "precision": "int8",
      "min_arch": null,
      "min_vram_gb": 8,
      "recommended": true
    }
  ],
  "bundles": [
    {
      "id": "video_standard_int8",
      "display_name": "视频生成 · 标准 INT8",
      "purpose": ["video"],
      "model_ids": ["h3_ref2va_int8", "h3_fl2va_int8", "qwen3vl_32b_int8", "h3_video_vae_int8", "h3_audio_vae_fp32", "lora_lightx2v_8step"],
      "min_vram_gb": 16,
      "min_arch": null
    }
  ],
  "runtime_assets": {
    "ffmpeg_windows": { "url": "...", "sha256": "...", "archive": "zip" }
  }
}
```

- `sha256` 与 `size` 用生成脚本从 Hugging Face 固定 revision 的 LFS 元数据拉取后提交仓库；发布流程与 LLM 目录一致（内置快照 + 可选远端验签更新）。未知哈希不得写假值，条目降级为“仅大小校验 + 完成后 `tela doctor` 确认”。
- 内置 bundle 最少 4 个：`video_standard_int8`、`video_low_vram_int4`、`image_16mp_int8`、`upscale`（RelayVSR）；角色替换可后加。`NVFP4` 条目标 `min_arch: "sm_120"`。实际文件名、大小、revision 在实现时按官方仓库逐个核对。
- 适配判定 `fit(bundle, gpu, disk) -> Fit { ok | vram_low | arch_unsupported | disk_low }`；只推荐 `ok` 的，其他显示原因。

### 7.2 下载器改造（`downloads.rs`）

- 先从现有 `start()` 中抽出通用请求：
  ```rust
  pub struct FileDownload {
      pub job_id: String,
      pub display_name: String,
      pub kind: String,              // "media_model" | "media_engine" | "media_runtime"
      pub dest_path: PathBuf,
      pub urls: Vec<String>,
      pub total_bytes: Option<u64>,
      pub sha256: Option<String>,
      pub bearer_host: Option<String>, // 只在匹配 host 时加 Authorization
  }
  ```
- `DownloadJob` 增加 `model_id: Option<String>`、`group_id: Option<String>`（套餐/向导 id）。
- 现有 `DownloadManager` 同一时刻一个活动任务；媒体套餐按文件顺序排队即可（实现简单，进度按文件累加显示总进度）。不新增并发控制，除非之后实测太慢。
- **下载加速（复用 `accel.rs`）**：
  - Hugging Face：每个文件生成候选 URL 列表：`AppConfig.hf_endpoint`（默认 `https://hf-mirror.com`，用户可选 `huggingface.co` 或自定义）优先，另一个官方/镜像作备用。统一格式 `{endpoint}/{repo}/resolve/{revision}/{subpath}?download=true`。
  - 镜像失败（连接超时、5xx、返回 HTML、校验失败）时自动切下一个候选，保留 `.part` 断点续传；每个候选记录失败冷却时间（同类做法参考 `MirrorResolver`）。UI 显示当前来源。
  - 所有镜像内容必须通过 `media_catalog.json` 的同一 SHA-256（无哈希时为同一大小）才接受；校验失败拒绝安装。
  - 可在下载设置里临时选择“本次直连官方”，不改全局 `hf_endpoint`。
  - 引擎/FFmpeg 的 GitHub Release 下载走现有 `github_mirror`（默认 GHSpeed 镜像池，其次直连），同样校验 SHA-256。
  - 状态栏与设置页显示当前加速方式（如“Hugging Face：hf-mirror.com｜GitHub：GHSpeed”），便于排查。
- 重定向：跟随 302 到 CDN 时不携带 `Authorization`（只对 `huggingface.co` 域名附加 `hf_token`）。校验失败删除 `.part` 并标记 `failed`，保留错误信息。
- 兼容提醒：镜像站不提供 LFS 文件或返回错误页时，降级为直连官方；不改变已有 LLM 模型下载逻辑（抽出的 `FileDownload` 保持原行为）。
- 暂停/取消/断点续传沿用现有实现；应用重启后未完成的媒体下载保持 `paused`，用户可继续。
- 已存在文件：大小一致且（有哈希时）SHA-256 一致 → 不发请求，直接 `mark_ready` 并写 `media_model_installs`。

### 7.3 已有模型扫描

- 优先解析 `tela doctor --json` / `tela scan`（输出字段在 M0 录制；解析器按 `probe` 记录的能力开关决定是否启用）。
- 解析不可用时回退目录扫描：遍历 `media_models_dir` 与配置的 ComfyUI 根下的 `diffusion_models/`、`text_encoders/`、`vae/`、`loras/`、`upscaler/` 等，按文件名 + 大小匹配目录条目，命中写 `media_model_installs(source='scan', state='ready')`。只读，不链接、不复制。
- 扫描结果只作登记；引擎是否认可以 `tela doctor` / 首次渲染为准，失败时把对应安装标为 `missing` 并提示重新校验。

### 7.4 环境向导

`GET /api/media/setup` 返回检查列表（每项 `{id, state: ok|warn|missing|unsupported, detail, action}`）：

| id | 检查 | 修复动作（`POST /api/media/setup/apply {step}`） |
|---|---|---|
| `platform` | 系统 + NVIDIA GPU 存在 | 无 |
| `engine` | `tela` 版本与支持区间 | 下载官方 Release 对应构建（按 GPU 架构选 cu134/cu128）到 `data_dir/runtime/tela/<ver>/`，校验 SHA-256，解压，探测 |
| `cuda` | `tela doctor --json` 的 CUDA 运行库/内核项 | 第一版只展示缺失项和驱动/CUDA 修复说明；能在运行库缺失时下载受信任运行库压缩包再放行（以 M0 实测为准） |
| `ffmpeg` | 可执行存在或配置了目录 | 下载 `runtime_assets.ffmpeg_*` 到 `data_dir/runtime/ffmpeg/`；只对 tela 子进程设置 PATH |
| `models` | 已安装模型与所选用途 | 跳转到套餐下载 |

引擎安装也可以在设置里填已有路径（如 `D:\Tela\bin\tela.exe`）。向导完成写 `media_setup_done=true`。每步失败都停在当前步骤，可重试；不阻塞其它步骤。

### 7.5 就绪与清理

- `media::models::readiness()`：对每个已安装条目执行“文件存在 + 大小匹配”；`tela doctor --json` 可用时以它为准更新 `state`。生成页和预检都读它。
- 删除模型：只删 `source='managed'` 且不在运行中任务依赖里的文件；`scan` 来源只移除登记。
- 下载事件进现有下载中心列表（`kind` 过滤显示图标），也写日志 `MEDIA_MODEL_QUEUED/READY/FAILED`。

## 8. HTTP API（`http.rs` 新增，全部 JSON）

| 方法 | 路径 | 请求 / 说明 |
|---|---|---|
| GET | `/api/media/snapshot` | `MediaSnapshot`：platform、engine probe、doctor 摘要、gpu 列表与租约、queue 计数、模型就绪摘要、setup 状态 |
| PUT | `/api/media/settings` | `MediaSettings`：对应 §3 字段（不包含 `hf_token`） |
| POST | `/api/media/setup/apply` | `{ "step": "engine"|"ffmpeg"|"cuda" }` 启动对应修复（异步，进度走 `/api/downloads` 或 `/api/install/progress`） |
| POST | `/api/media/doctor` | 重新跑 `tela doctor --json`，返回 `MediaDoctor` |
| POST | `/api/media/scan` | 重新扫描已有模型目录，返回登记变化 |
| GET | `/api/media/catalog` | 套餐 + 条目 + 适配判定 |
| POST | `/api/media/models/download` | `{ "bundle_id": "..." }` 或 `{ "model_ids": [...] }` |
| POST | `/api/media/models/remove` | `{ "model_id": "..." }` |
| POST | `/api/media/secret/hf-token` | 设置/清除 HF token（写密钥文件，不回显） |
| GET | `/api/media/jobs` | `?status=queued,running&limit=50`；返回任务列表（含排队原因） |
| POST | `/api/media/jobs` | `{ "recipe": {...}, "force": false }` → 预检结果或入队后的任务；预检 `error` 返回 422 + `issues` |
| POST | `/api/media/preflight` | 只预检不入队 |
| POST | `/api/media/jobs/{id}/cancel` | 取消（运行中则终止子进程组） |
| POST | `/api/media/jobs/{id}/retry` | 复制为新任务或重新入队 |
| POST | `/api/media/jobs/{id}/reorder` | `{ "priority": n }` 或 `{ "before": "id" }` |
| POST | `/api/media/queue/pause` / `resume` | 暂停/恢复队列（不打断当前任务） |
| POST | `/api/media/gpu/yield` | 尝试让出 Media 租约：有运行中任务返回 409 `media_busy`；否则暂停队列并释放 |
| GET | `/api/media/outputs` | `?kind=video|image&starred=1&limit=&offset=` |
| POST | `/api/media/outputs/{id}/star` | `{ "starred": bool }` |
| POST | `/api/media/outputs/{id}/delete` | 删除 FineStar 管理的作品文件与记录 |
| POST | `/api/media/outputs/{id}/export` | `{ "dir": "..." }`（目录来自现有 `/api/dialog/folder`）|
| POST | `/api/media/outputs/{id}/reuse` | 返回该作品的 `recipe_json` |
| POST | `/api/media/prompt/assist` | M3；预留：输入草稿与引用，调用所选 LLM 接口返回润色后的提示词 |

上传素材（M2 可选）：`POST /api/media/inputs` 用现有文件选择器选择图片/视频/音频，Core 复制到 `data_dir/media/inputs/` 并返回路径（不接收任意路径上传）。

错误统一 `{ ok: false, code, error, data? }`；`code` 枚举：`gpu_busy`、`media_busy`、`preflight_failed`、`model_missing`、`unsupported`、`not_found`、`invalid`。

以上 `/api/media/*` 只在本机控制端口提供，**不进入网关白名单**（不开放到局域网/远程）。

### 8.1 远程媒体 API（经 FineGateway）

复用现有已验证的本地 / 局域网 / 远程访问能力：同一监听入口、同一 API Key 校验（`Authorization: Bearer fsk_...` 或 `x-api-key`）、同一 Tailscale Serve/Funnel 流程、同一来源标记（local / tailnet / public）、同一 request id。不新增端口、不新增密钥、不改现有远程开关与 Funnel 确认流程。网关不代理到 Strata 的路由：`/v1/media/*` 在 Core 内直接处理，其余 LLM 白名单路由保持原样。

**远程白名单（`routes.rs` `UpstreamRoute` 新增）**

| 方法 | 路径 | 作用 |
|---|---|---|
| GET | `/v1/media/models` | 可用模型/套餐与就绪状态摘要（只给 id、名称、类型、是否就绪，不泄露本机路径）|
| POST | `/v1/media/assets?name=<文件名>` | 上传素材（图片/视频/音频），请求体为文件原始字节（首版直接用请求体，后续可换 multipart）；返回 `asset_id` |
| GET | `/v1/media/assets/{id}` | 查询素材信息（不返回文件内容）|
| POST | `/v1/media/jobs` | 提交渲染任务，body 为 `{ recipe, force? }`，`refs[].path` 改为 `asset_id`；返回任务 id 与状态 |
| GET | `/v1/media/jobs` | 列出任务（`?status=&limit=&cursor=`，按创建时间倒序）|
| GET | `/v1/media/jobs/{id}` | 任务状态：`queued/preparing/running/finishing/succeeded/failed/canceled/interrupted`、阶段、进度、排队原因、输出信息（宽高、时长、大小）|
| POST | `/v1/media/jobs/{id}/cancel` | 取消排队或运行中的任务（幂等）|
| GET | `/v1/media/jobs/{id}/content` | 任务成功时下载产物；支持 `Range` 与 `HEAD`，带 `Content-Type`、`Content-Disposition` |

不开放远程：队列排序、暂停队列、引擎/模型安装与删除、设置、作品库收藏/删除/导出、日志、预检以外的管理能力。这些仍只在本机 `/api/media/*`。

**来源与记录**

- 网关入口 handler 上下文带 `source`（本机 / Tailscale / 公网），提交任务时写入 `media_jobs.source`（新增列）和日志；输出端不因来源不同改变权限。
- 远程提交走同一个持久队列。优先级：`priority = media_remote_priority`（默认 10），本机界面提交为 0，队列按 priority 升序（同优先级先后到）。
- 配额：`queued + running` 的远程任务达到 `media_remote_max_queued`（默认 8）时返回 429 `remote_queue_full`；上传超过 `media_upload_max_mb` 返回 413。
- 与 LLM 争显卡：远程任务不能替用户点头。`auto_yield` 开启且 LLM 空闲时自动让出并执行；否则任务留在队列 `waiting_gpu`，接口返回排队原因，客户端轮询；本机界面仍可提示用户处理。
- 计量与活动：媒体请求带 `x-finestar-request-id`，网关记一条元数据（来源、端点、状态码、耗时、字节数；无 token 统计）；看板 LLM Token 统计不混入，活动页可按来源查看媒体请求。

**上传与素材**

- 新表 `media_assets(id, filename, mime, bytes, sha256, source, created_at)`；文件存 `data_dir/media/inputs/<asset_id>/<safe_name>`。
- 类型白名单：图片 png/jpeg/webp、视频 mp4/mov/webm、音频 wav/mp3/flac；拒绝路径分隔符、超长文件名、未知类型。
- 远程上传素材与远程任务不会被本机作品库导出/删除接口误操作；清理：未被执行任务引用的远程素材 7 天后清理（启动时执行），引用中的不删。
- 远程 `recipe` 的引用只能用 `asset_id`，不接受本机绝对路径（返回 400 `invalid_ref`）。

**兼容现有能力**

- 现有 LLM 路由、鉴权、来源分类、远程开关、Funnel 规则、接入地址与示例代码全部不变；只新增白名单分支。
- 网关路由匹配测试补充：确认 `/v1/media/*` 仅白名单内路径可过，`/api/media/*`、`/v1/media/jobs/x/../../settings` 等被拒。
- `Connect` 页面新增“媒体 API”区块：给出本机/远程同一个根地址的 curl 示例（上传→提交→轮询→下载），与现有 LLM 示例并列。

## 9. 日志与事件

- `component = "media"`；`GPU_LEASE_ACQUIRED / GPU_LEASE_RELEASED / GPU_LEASE_DENIED / GPU_LEASE_RECONCILED / GPU_LEASE_STALE / GPU_EXTERNAL_USE`。
- `MEDIA_PROBE / MEDIA_DOCTOR / MEDIA_SETUP_STEP / MEDIA_JOB_QUEUED / MEDIA_JOB_STARTED / MEDIA_JOB_PHASE / MEDIA_JOB_FINISHED / MEDIA_JOB_FAILED / MEDIA_JOB_CANCELED / MEDIA_JOB_INTERRUPTED / MEDIA_MODEL_QUEUED / MEDIA_MODEL_READY / MEDIA_MODEL_FAILED / MEDIA_OUTPUT_SAVED`。
- 不记录提示词、文件内容、HF token。路径可记录，但用户主目录前缀按现有日志脱敏方式处理（若现有代码无脱敏，则只记录相对路径与文件名）。

## 10. 前端设计

### 10.1 导航与全局

- `types.ts`：`Page` 增加 `'studio'`；`NAV = ['overview','board','models','studio','remote','connect','activity','settings']`；`data-divider` 改为最后一个项（`settings`）前。
- 新图标：胶片/场记板样式，与现有 18px 线性图标一致。
- 国际键：全部用 `st.*` 前缀，中英文同时加（按 `i18n.ts` 现有结构）。
- `App.tsx`：
  - 渲染 `Studio` 页面，传入 `snapshot`、`lang`、`onToast`、`onLive`、`onGo`。
  - 顶栏根据 `snapshot.gpu`：有 Media 租约时启动按钮禁用并设置说明；状态区加 GPU 占用小标（不占现有状态文字）。
  - `/api/service/start` 返回 `code=gpu_busy` 时显示冲突确认框（组件 `GpuConflictDialog`，放 `pages/studio/` 共用）。
  - 退出清理由 Core 完成，前端无需改动。

### 10.2 创作工作区

`Studio.tsx`：顶部子标签 `生成 / 队列 / 作品库 / 引擎与模型`，右上显示引擎状态与 GPU 占用。`snapshot` 独立用 `GET /api/media/snapshot` 每 1.5 秒轮询（页面可见时），任务运行时用 `/api/media/jobs?status=queued,preparing,running` 每 1 秒轮询；不把媒体状态塞进全局 `ServiceSnapshot`（除 `gpu` 小对象）。

**生成页 `Generate.tsx`**

- 首次进入且 `media_setup_done=false` 或引擎未就绪 → 显示 `SetupWizard`（可跳过）。
- 顶部模式切换：视频 / 角色替换 / 图片 / 放大。模式决定下方表单与就绪模型；缺模型时在按钮上方显示缺项 + “下载模型”链接。
- 左列素材与提示词：
  - `RefPicker`：文件选择、角色下拉（参考图/首帧/尾帧/引导视频/音频）、缩略图、排序编号（对应 `<Picture N>` 等）。
  - 提示词文本域 + 引用插入按钮（图片/视频/音频/台词模板）；字数提示。
- 右列参数（基础/专业切换，状态记 localStorage 仅作界面偏好）：
  - 基础：模型（按就绪过滤）、分辨率档位、时长/帧数、步数预设、seed（随机/固定）、音频开关。
  - 专业：quant、采样器、cfg、shift、knots 编辑、LoRA 多选（带强度）、vram budget、crf、metadata。
  - 参数变更即时做客户端轻量校验（必填、数值范围），提交时仍以 Core 预检为准。
- 底部：显存读数（来自 snapshot gpu）、`预检并加入队列`。提交后：预检失败弹问题列表；需要强制确认时列出警告并二次确认；成功后跳到队列页并 toast。
- 若 GPU 被 LLM 占用，预检结果里说明；提交按钮点击后由 Core 返回等待/冲突原因，前端展示 `GpuConflictDialog`（等到完成 / 停止 LLM 并开始）。

**队列页 `Queue.tsx`**

- 分组：运行中（阶段、进度条或不确定动画、已用时间、取消）、等待中的显卡原因、排队（取消、上移）、历史（最近 50，状态、耗时、查看日志、重试、复用参数）。
- 顶部控制：暂停/恢复队列、清空已完成记录（只清列表不删作品）。
- 日志查看：打开任务详情抽屉，显示 `logs/media/<job_id>.log` 末尾 200 行（新增 `GET /api/media/jobs/{id}/log`，只读文本，不含提示词）。

**作品库 `Gallery.tsx`**

- 响应式网格，视频用 `<video preload="metadata" muted>` + poster 缩略图，图片直接显示。
- 过滤：类型、日期、收藏；点击打开详情：预览、参数快照、seed、模型、耗时、“复用参数”（跳生成页并填充）、“收藏”、“导出”、“删除”。
- 删除二次确认，只删 managed 文件。

**引擎与模型 `EngineModels.tsx`**

- 引擎卡：版本、路径、`doctor` 摘要（GPU/CUDA/内核/FFmpeg/模型数）、重新检测、查看原始诊断（复制文本）。
- 显卡与模式：设备选择、`exclusive/partition`、自动互让开关、当前租约与释放按钮。
- 模型套餐：列表 + 适配标签 + 总大小 + 磁盘剩余；展开文件清单；下载/暂停/继续/取消；已安装条目可删除、可重新校验。
- 已有目录扫描按钮和结果；HF token 设置（输入框只写不读，显示“已设置/未设置”）。

**`SetupWizard.tsx`**

- 6 步：平台/GPU → 引擎 → 运行库与 FFmpeg → 用途 → 套餐 → 完成。每步显示检测状态与单一主按钮；`engine`/`ffmpeg` 步骤调用 `/api/media/setup/apply`，进度从下载中心或安装进度接口读取。
- 完成后置 `media_setup_done=true` 并进入生成页。

### 10.3 前端请求层

`mediaApi.ts`：封装全部 §8 接口，返回类型定义在 `mediaApi.ts`，避免把大量媒体类型塞进 `types.ts`。轮询失败静默重试，连续 3 次失败在页面顶部提示“无法连接本地核心”。

## 11. 实现顺序与验收

### M0 适配验证（先做，1 个任务可跑通）

1. `media/provider.rs`、`media/tela.rs`：定位、`--version`、`--help`、`doctor --json`、`scan`、`render` 子进程执行与输出读取。
2. 用真实 `tela` 录制 `docs/fixtures` 样例，确定：doctor JSON 字段、`scan` 输出、进度行格式、错误格式、所需模型所在子目录、FFmpeg/CUDA 缺失时报错文本。
3. 手工跑通一条 `video` 配方（命令行参数固定），产物落盘并写快照。
4. 验收：Windows + NVIDIA 实机能从 Core 内部完成一次生成；取消能终止子进程；日志不含提示词。

### M1 Core（队列 + GPU 互斥）

1. `config.rs` 新字段与默认值、`sanitize`。
2. `media/store.rs` 建库、迁移、增删查；`recipe.rs` + `compiler.rs` + 单元测试（夹具快照 argv、预检规则）。
3. `gpu.rs` 类型、租约、持久化、`nvidia-smi` 枚举与解析测试；接入 `start_service/stop_service`、Swagger 409 映射、`Snapshot.gpu`。
4. `media/queue.rs`：工作循环、`MediaHost` 注入、取消、等待显卡原因、重启恢复、输出移动。
5. `media/outputs.rs`：元数据、`outputs/` 列表、收藏、删除、导出；缩略图（有 ffmpeg 时抽帧，无则留空）。
6. 验收：假 `tela` 脚本夹具（`crates/core/tests`，非 Windows 也能跑）覆盖入队→运行→成功/失败/取消/重启中断；单卡测试：占租约时 Strata 启动被拒，释放后成功；多卡互不影响。

### M1.5 远程媒体 API（复用现有入口）

1. `routes.rs` 新增 `/v1/media/*` 白名单分支；`gateway.rs` 在鉴权/来源标记之后将媒体请求交给 `media` 处理（不经 Strata），补 request id 与计量。
2. `media_assets` 表、上传/清理、远程任务 `asset_id` 解析、配额与优先级、`source` 记录。
3. 远程 job/content 接口（Range/HEAD）、`x-finestar-request-id`；活动页展示媒体请求。
4. `Connect` 页新增“媒体 API”示例；验证局域网与远程 Tailscale 地址均可用，原有 LLM 接口回归不变。
5. 验收：在远程设备上用同一个 API Key 完成 上传→提交→轮询→下载 全流程；镜像/验证不影响；随机测试原有 LLM 路由与远程开关、Funnel 行为不变。

### M2 界面

按 §10 完成 `Studio` 与 4 个子页、导航/顶栏改动、冲突弹窗、i18n；运行中界面不刷新不丢状态。
验收：不打开任何外部页面完成 视频/图片 一次生成、查看队列和作品库。

### M2.5 一条龙

1. `media_catalog.json`（内置条目 + 4 个 bundle）+ 生成脚本 + 解析/校验/适配评分测试。
2. `downloads.rs` 抽出 `FileDownload`，现有模型下载改走它（回归验证）；接入媒体模型下载、group 进度、HF token 重定向策略。
3. `media/models.rs`：就绪、扫描已有目录、删除；`setup` 检查与 `engine`/`ffmpeg` 下载安装（复用 `install.rs`）。
4. 向导与 `EngineModels` 页面。
5. 验收：干净 Windows + NVIDIA 机器，从打开应用到生成第一个作品只需点击向导，不输入任何命令；已有 ComfyUI 模型目录时不重复下载；断网恢复后断点续传成功；SHA 不符时拒绝安装。

### M3/M4 预留

- `prompt.rs`：引用解析、`@` 补全数据、AI 助手（走本机网关或远程，失败不影响生成）。
- 分镜（多镜头）作为 `video` 的 `shots` 扩展或新 `kind`，不预先设计表结构。
- 无限画布：独立表，复用 jobs/outputs。
- 常驻 `tela serve`：只换 `tela.rs` 执行层，队列/租约/界面不变；租约随 serve 生命周期。

## 12. 测试与检查

- `cargo test -p finestar-core`：新增单元测试（compiler、recipe、gpu、catalog fit、model path safety、queue recovery with fake provider）。
- 前端：`npm run build`（沿用现有脚本）；不改 ESLint 配置。
- 真实设备手测只在 M0、M2、M2.5 做，记录在 `docs/` 的实现记录里。
- 夹具不包含真实模型或权重；测试只依赖假 `tela` 脚本与 JSON 夹具。

## 12.1 第一版落地记录

已实现并通过 `cargo test`（含新增单元测试）与 `npm run build`：

- `crates/core/src/gpu.rs`：GPU 枚举（`nvidia-smi`）、按设备租约、持久化、过期 pid 清理；单元测试覆盖。
- `crates/core/src/media/`：`recipe.rs`（配方/校验/帧数规则）、`compiler.rs`（配方 → `tela render` 参数，含放大模式）、`store.rs`（`media.sqlite` 四张表 + 素材表）、`tela.rs`（定位/`--version`/`doctor --json`/运行渲染、进度解析、取消杀进程树）、`service.rs`（持久队列、预检、输出移动与元数据快照、资产与作品管理）。
- 配置：`AppConfig` 新增全部 `media_*` / `llm_gpu_device` 字段并持久化，不影响旧配置读取。
- 运行时：`AppRuntime` 持有 `GpuArbiter` 与 `MediaService`；`start_service` 先申请 LLM 租约，占用时 `/api/service/start` 返回 `code=gpu_busy`（现有错误 toast 会显示原因）；`stop_service`/失败路径释放租约；`Snapshot` 增加 `gpu`；`main.rs` 启动时 `attach_media()`，退出时取消渲染并释放租约。
- 本地接口：`/api/media/*`（snapshot、probe、doctor、preflight、jobs 列表/创建/取消/重试/日志、队列暂停/恢复、GPU 让出、outputs 列表/收藏/删除/导出/文件预览）。
- 远程接口：`routes.rs` 白名单新增 `/v1/media/*`（models、assets、jobs 提交/列表/详情/取消、content），`gateway.rs` 复用现有鉴权/来源标记/计量，不代理到 Strata；远程列表只能看到非 local 来源的任务；配额 `remote_queue_full` 返回 429。
- 导航修复：`i18n.ts` 补充 `nav.studio`（创作 / Studio），不再显示成异常标签。
- 创作就绪引导：`media/catalog.rs` 内置 13 个模型与 5 个套餐（均固定 revision + SHA-256，下载优先 `hf_endpoint` 镜像、失败切官方、完成后校验）；`service.rs` 新增模型套餐队列下载、tela 引擎自动下载安装（`github_mirror` 镜像 + SHA-256 + 自动解压并写回路径）；`/api/media/catalog`、`/api/media/models/download`、`/api/media/setup/engine`。`MediaSnapshot` 增加 `readiness`（环境/引擎/模型就绪）、`engine_setup` 进度、`model_download` 进度；预检新增 `model_missing`。
- 前端：导航新增“创作”，`Studio.tsx` 四个页签（生成/队列/作品库/引擎与模型），顶部三张可视化就绪卡片（运行环境 / tela 引擎 / 模型），未就绪时给出“下载引擎”“下载推荐模型套餐”按钮与进度条，全部就绪前禁止提交任务；模型改为仅列出已安装文件。中英文既有页面未改；`AppConfig` 类型同步新字段，保存配置不会丢媒体字段；构建通过。
- 稳定旧行为：现有 LLM 路由、鉴权、远程、模型下载未改；并为网关重启监听增加了短暂重试（修复测试中的端口复用竞争）。

尚未实现（下一步）：

- 已有模型复用：`catalog::locate_model` 先查 tela 模型目录，再只读查找 `COMFYUI_MODELS` / `COMFYUI_ROOT` / `~/ComfyUI/models`（兼容 `unet`、`clip`、`upscaler` 等目录）与 Hugging Face Hub 缓存（按固定 revision 或任一 snapshot），命中即视为已安装，不复制文件。
- LLM 启动冲突弹窗：`/api/service/start` 返回 `gpu_busy` 时不再只弹错误提示，而是弹出确认框；创作空闲时“让出显卡并启动”，渲染中时需用户确认“停止创作任务并启动服务”，随后自动取消活动任务、等待 `gpu/yield` 成功并重试启动。
- FFmpeg 一条龙：`GET /api/media/setup` 输出检查清单（platform/engine/ffmpeg/cuda/models），`POST /api/media/setup/apply {step:"engine"|"ffmpeg"}`；FFmpeg 从 BtbN/FFmpeg-Builds 经 `github_mirror` 下载，按同目录 `checksums.sha256` 校验，解压到 `data_dir/runtime/ffmpeg`，仅写入 tela 子进程 PATH；`POST /api/media/models/delete` 只删除本机模型目录中托管且无运行任务的模型。
- 首次向导：进入创作页且 `media_setup_done=false` 时弹出环境向导，逐步显示运行环境/引擎/FFmpeg/模型状态并提供下载按钮，全部就绪后可点“完成并进入创作”。
- M2.5 状态：内置目录、套餐下载与镜像校验、已有 ComfyUI/HF 缓存扫描、引擎与 FFmpeg 下载安装、模型删除、首次向导已实现；CUDA 按设计只展示驱动说明；真实干净 Windows + NVIDIA 机器验收待实机执行。
- 远程结果 `Range`/`HEAD`、`Connect` 页媒体 API 示例、活动页媒体请求展示。
- 专业参数 UI（LoRA、采样器、knots、提示词辅助）、缩略图、作品参数复用。
- 真实 Windows + NVIDIA 实机验证（M0）尚未执行。

已知差异：远程素材上传按原始请求体（`?name=`）实现，非 multipart；`--ref` 引用的目标尺寸等高级参数尚未暴露。

## 13. 已定默认决策

| 问题 | 决定 |
|---|---|
| 首版平台 | Windows + NVIDIA 完整实现与验证；Linux 编译通过、界面同一套，标注未验证；macOS 显示不支持 |
| 提示词助手 | M3；默认本机 FineStar 网关，可配置外部地址 |
| 远程访问创作台 | 支持。复用现有本地/局域网/远程入口、API Key、来源标记与 Tailscale/Funnel 规则；只开放任务提交、状态、取消、素材上传、结果下载，管理接口只在本机（§8.1） |
| 下载加速 | 复用 `hf_endpoint`（默认 hf-mirror.com）+ `github_mirror`（GHSpeed）；镜像失败自动切直连，统一 SHA-256 校验 |
| 模型并发下载 | 复用现有串行队列，先简单可靠 |
| 已有能力保护 | 不改变本地/局域网/远程访问、API Key、Tailscale、Funnel、现有 LLM 路由与 LLM 模型下载的行为；改动只做新增 |
| 同卡共享显存 | 不做 |
| 启动时已有运行中的 LLM | 媒体任务等待或提示用户停止，不自动杀 |
