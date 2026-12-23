# 融合方案 D 续做落地（2026-12-23）

> 承接 `docs/08-fusion-landing-2026-12-22.md` 的「下次接着做」清单，完成双域看板、统一连接、三标签设置、切换中状态与旧视图页清理。

## 已完成

1. **看板双域化（`apps/desktop/src/pages/Board.tsx`）**
   - 语言域：新增服务卡片（请求 / 成功率 / 平均解码 / 显存峰值），保留 6 个 KPI、请求分布、服务健康、来源/端点/速率卡，新增显卡占用时间带与错误列表。
   - 视图域：按 `design-demos/fusion/d.html` 落地服务卡片（任务数 / 成功率 / 平均时长 / 显存峰值）、4 个 KPI（任务总数 / 成功率 / 平均时长 / 等显卡）、任务分布、服务健康（tela / FFmpeg / 模型 / API 服务 / 视图队列 / GPU 0）、显卡占用时间带、错误列表。
   - 真实模式用 `fetchMediaJobs()` + `fetchMediaSnapshot()` 按时间区间聚合任务数、成功率、时长、P95、排队等待、显存峰值、类型分布与错误；演示模式提供对应示例数据。
   - 时间带在真实模式标注「实时采样 · 仅显示当前占用」，不伪造历史。

2. **连接统一接入点（`apps/desktop/src/pages/Connect.tsx`）**
   - 接入地址表合并语言行（OpenAI Base / Anthropic Base / 局域网 Base）与视图行（Media Base 本机 / 局域网 / 端点清单），当前域正常显示、另一域变暗，保留远程入口行与逐行复制按钮。
   - 调用示例改为双栏 curl（语言聊天补全 + 视图提交任务），当前域示例高亮。
   - 保留 API Key 管理、环境变量、Windows 防火墙诊断与一键修复。

3. **设置三标签（`apps/desktop/src/pages/Settings.tsx`）**
   - 顶部标签为「语言运行环境 / 视图运行环境 / 通用」，默认与切换顶栏域联动。
   - 视图运行环境从已删除的 `Studio.tsx` 迁移：tela 可执行文件、模型目录、输出目录、FFmpeg 目录、显卡模式、视图 GPU、自动互让、重新检测 / doctor、引擎与 FFmpeg 安装进度、运行信息。
   - 通用标签新增显卡策略 / 自动互让 / 手动切换状态卡，下方保留原高级设置（端口、API Key、下载加速、诊断、应用更新）。

4. **切换中状态（`App.tsx`、`Overview.tsx`、`i18n.ts`）**
   - 顶栏接管按钮触发 handoff 时显示「切换中 · 卸载 → 加载」，接管按钮与总览主按钮禁用，直到服务交接与显卡占用稳定（演示模式最短显示 1.1s，真实模式最短 0.9s）。
   - 总览标题、meta、描述与按钮同步显示切换态。

5. **清理与样式**
   - 删除 `apps/desktop/src/pages/Studio.tsx`；移除 `types.ts` 的 `'studio'`、`App.tsx` 的 `NavIcon('studio')` 及 `Overview.tsx` 遗留的 `onGo('studio')`（改为按视图模型就绪情况跳转活动页或模型页）。
   - 从 `design-demos/fusion/mock.css` 移植 `.score-row` / `.score-metrics` / `.mk-ico` / `.chart-legend` / `.mk-chart` / `.mk-ready` / `.ep-table` / `.curl-col` / `.svc-chain` 等样式到 `styles.css`。
   - 新增 `vboard.*`、`conn2.*`、`set2.*`、`vset.*`、`gen.*`、`switch.*`、`top.switching` 中英文词条。

## 设计文档 UI 全量补齐（同日续）

按 `docs/03-ui-design.md` 与 `design-demos/fusion/d.html`、`e.html` 补齐剩余 UI：

- **确认对话框体系**：新增 `apps/desktop/src/ConfirmDialog.tsx`（焦点陷阱、Esc 关闭、D1 扁平样式）与 `dlg.*` 中英文案，接入停止服务、开启/关闭/轮换 API Key、关闭远程入口、切换模型、取消下载、显卡冲突等场景（对应 `03 §5.9`）。
- **图表无障碍**：看板视图域与语言域分布图均提供「图表 / 表格」切换、可读摘要与 `aria-label`；补充统一焦点环（`03 §6.3`）。
- **中英文补齐**：模型页视频图片类区块、演示数据、显卡冲突对话框等硬编码中文改为 i18n key（`03 §6.4`）。
- **响应式**：补 1200 / 1120 / 1040 / 1000px 断点，顶栏不换行、窄屏隐藏主机与次要状态、看板 KPI 6→3×2、分布/健康/时间带单列、双栏 curl 与设置表单降为单栏、侧栏 <1040px 收起为图标栏（`03 §6.3`、`04 A6`）。
- **设计细节对齐**：总览补「接口」入口按钮；活动页事件流增加任务取消/重试/详情行内操作，详情抽屉改为标签外共享，日志时间排序修正；看板视图域服务卡片与错误文案本地化。

## 验证状态

- `cd apps/desktop && npm run build`（含 `tsc --noEmit`）通过。
- 7 页 × 双域 × 中英文 × 1360×840 / 1100×700 遍历检查：无页面异常、顶栏维持 52px、无横向溢出；确认对话框、图表表格切换、事件流操作与详情抽屉已在浏览器验证。
- 演示模式（1360×840）检查：语言/视图看板、视图连接、视图与通用设置、英文态、停止态、切换中态，无横向溢出。
- 真实后端模式（临时数据目录 + `FINESTAR_UI_DIR=apps/desktop/dist`）检查：视图看板空数据、连接真实地址、视图运行环境读取真实配置，无页面异常；本机未安装 tela / FFmpeg，因此真实显卡占用、队列与任务取消/重试未在本机执行端到端验证。

## 下次可继续

- 在已安装 tela / FFmpeg 且具备 GPU 的机器上验证视图任务提交、显卡占用与自动互让、任务取消/重试。
- 视图看板的时间带若有后端历史采样，可接入真实区间数据替换当前「实时采样」单段展示。

## 依赖后端的剩余项补齐（同日续）

- **首次启动 4 步引导**：新增 `apps/desktop/src/Onboarding.tsx`（检查这台电脑 → 选择模型 → 访问方式 → 准备并启动），首次运行（未选模型且未完成引导）时替代主界面显示；支持运行时安装、模型目录下载/已有文件、4 步清单状态与重试/更换模型、完成页复制 Base URL。引导完成状态写入 `localStorage` 的 `finestar.onboarded`。
- **远程访问 Funnel**：`AppConfig` 新增 `public_enabled`；`TailscaleProvider` 新增 `funnel_on` / `funnel_off`；运行时新增 `POST /api/public`，开启时按需开启 API Key，成功后将远程地址切换为 `https://<dns>:<serve_port>/v1`，关闭或停服时回退到 tailnet 直连。远程页高级区新增 Funnel 开关与开启/关闭确认对话框（含“同时开启 API Key”与无密钥二次确认）。
- **已保存的远程主机**：`AppConfig` 新增 `remote_hosts` / `active_remote_id`，远端 Key 存入 `secrets.json` 的 `remote_keys`；新增 `/api/remote-hosts`（列表/保存/删除/设为当前/测试）接口，测试包含 `/v1/models` 与一次最小生成。远程页改为「共享这台电脑 / 访问其他主机」双标签，客户端标签支持添加/编辑/测试/设为当前/移除；连接页新增目标切换，选中远程主机后地址、代码片段与“验证连接”改用该主机。
- **设置通用**：新增关闭窗口行为（`close_behavior`: tray / quit，Tauri 关闭事件按配置隐藏到托盘或停服退出）、日志与统计保留天数（`log_retention_days`，1–90 天，写入 `telemetry` 清理阈值）与“清除日志”按钮（`POST /api/logs/clear`，清空日志文件、内存日志与统计库）。
- 验证：`cargo check -p finestar-core`、`cargo check --tests -p finestar-core`、`cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml` 与 `cd apps/desktop && npm run build` 通过；未在浏览器/真实 Tailscale 环境做界面与 Funnel 端到端验证。

## 下载代理与并发、存储管理、运行时回滚（同日续）

- **下载代理与并发**：`AppConfig` 新增 `download_proxy`（`system` 默认 / `direct` / `http(s)://` 或 `socks5(h)://` URL，非法回退 `system`）与 `download_concurrency`（1–8，默认 1）。`DownloadManager` 的活跃任务从单任务改为任务 map，支持并发上限；超限直接返回“并发已满”错误不排队。模型下载 `reqwest` 客户端按代理构建，Strata 安装子进程按代理设置 `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY` 或 `NO_PROXY`。设置通用页新增下载代理（跟随系统/直连/手动地址）与下载并发。
- **存储管理**：新增 `GET /api/storage`（模型库位置、模型/日志/数据目录体积、磁盘可用与总量、模型列表、未引用 `.part` 分片统计）、`POST /api/storage/clean`（只删除不被进行中或暂停下载占用的 `.part` 分片）、`POST /api/storage/open`（打开模型/日志/数据目录）。设置通用页新增存储面板：模型库位置与浏览、占用统计、模型表格、清理确认对话框、打开目录按钮。
- **运行时回滚**：仅针对 Strata。升级安装前把当前解析到的 Strata 二进制备份到 `<data_dir>/runtime/strata-previous.bin`，元数据写入 `strata-previous.json`（version/target_path/saved_at）。新增 `GET /api/runtime`（当前/上一版本、是否可回滚）与 `POST /api/runtime/rollback`（停服、临时文件 + rename 覆盖目标、探测版本、按原状态重启服务，保留备份）。设置依赖页 Strata 行显示上一版本与备份时间，提供“回滚到上一版本”按钮与确认对话框。
- 验证：`cargo check -p finestar-core`、`cargo check --tests -p finestar-core`、`cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml`、`cargo test -p finestar-core --lib config::tests`（6 passed）、`cd apps/desktop && npx tsc --noEmit`、`npm run build` 通过。未做界面截图、真实代理/并发下载与真实 Strata 回滚的端到端验证（本机无 strata 可执行文件）。

## 全应用风格与交互一致性（同日续）

- **顶栏域切换**：抽出 `apps/desktop/src/DomainSwitch.tsx` 作为单一分段开关组件，滑块使用缓动曲线滑动（`--ease`），开启「减少动态效果」时关闭过渡；标签页下划线、分段按钮、导航轨、芯片、开关与普通按钮统一加上缓动过渡。
- **总览就绪标签可点击**：环境 / 模型 / GPU / 端口 / 远程标签改为按钮，分别跳转设置对应标签（`finestar.settingsTab` 提示）、模型页对应标签与远程页；远程标签按真实状态显示已开启 / 未开启。
- **按钮与危险动作**：补齐 `.btn.err` 危险按钮样式（清理、移除主机等破坏性确认），取消下载确认改用危险样式；确认对话框按钮补 `type="button"`。
- **标签页与交互**：模型页语言 / 媒体切换改用统一 `.tabs`；设置、远程、活动页标签补 `role="tablist"` / `tab` / `aria-selected`；活动页事件流行内按钮改为与表格一致的 `xs` 尺寸；请求行补键盘焦点环。
- **样式收敛**：媒体模型卡片、进度条、文件列表从内联样式改为统一 CSS 类与字号变量；空状态统一 `.emptycell`；滚动条宽度统一为 6px。
- **远程文案**：远程页标签「共享这台电脑 / 访问其他主机」改为「其他设备访问本机 / 本机访问其他主机」（英文 Access from other devices / Access other hosts），避免把本机当作共享盘理解。
- 版本号升至 `0.2.10`。
