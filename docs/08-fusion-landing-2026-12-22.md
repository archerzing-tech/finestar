# FineStar 融合方案 D 落地进度（2026-12-22）

> 基于 `design-demos/fusion/` 的方案 D（7 页融合 + 单卡互斥）与 `e.html`（总览最新版）落地。
> 本文记录已完成内容、当前代码状态与下次继续的入口。

## 已完成

1. **顶栏域切换与 GPU 占用（`apps/desktop/src/App.tsx`）**
   - 顶栏新增「语言 / 视图」域切换（带图标），持久化到 `localStorage('finestar.domain')`。
   - 新增 `GPU 0 语言占用 / 视图占用 / 空闲` 芯片；实时轮询 `fetchMediaSnapshot()` 的 `gpu.leases` 判断视图占用。
   - 状态行随当前域与占用方变化：`服务运行中` / `视图运行中 · 占用显卡` / `语言待命 · 等显卡` / `视图待命 · 等显卡`。
   - 原顶栏电源键改为「切到视图 / 切到语言」接管按钮：切到视图时停止语言服务让出显卡；切到语言时启动服务（显卡冲突走既有冲突弹窗）。
   - 移除顶栏模型芯片与旧电源键。

2. **总览页（`apps/desktop/src/pages/Overview.tsx`）**
   - 按 `e.html` 重做启动台：半圆解码表盘、状态标题/meta、chips、运行链路、实时吞吐、显存占用、另一域卡片。
   - 引入 `owner` / `active` 语义：`owner = 运行中的语言服务 ? lang : 视图任务运行中 ? view : null`；当前域非占用方时显示待命态。
   - GPU 芯片逻辑：当前域被另一域占用显卡时显示 `launch.gpuHeld` 告警；其余显示 `launch.gpu`。
   - 视图域待命时：指示灯转琥珀、meta 显示 `WAITING FOR GPU 0`、描述显示未加载模型与排队任务数。
   - 显存卡片按实际占用方着色与标注；「另一域」卡片补充排队/运行任务信息；页头增加单卡互斥说明。
   - 跳转模型页前按当前域预设 `finestar.modelsTab`。

3. **视图服务台（`apps/desktop/src/pages/Studio.tsx`）**
   - 已由旧创作向导重写为视图服务面板（总览 / 接口 / 任务 / 设置四标签），对应 `d.html` 视图域设计。
   - 当前不在导航中渲染（导航已去掉独立「创作/视图」页），等待把「任务」并入活动页、「接口」并入连接页、「设置」并入设置页后清理。

4. **导航与类型（`App.tsx`、`types.ts`）**
   - `NAV` 收敛为 7 页：总览、看板、模型、远程、连接、活动、设置。
   - 新增 `Domain = 'lang' | 'view'`；`Page` 中 `'studio'` 暂保留（供后续清理）。

5. **模型页（`apps/desktop/src/pages/Models.tsx`）**
   - 接收 `domain`；域变化时自动切到 `语言类`（lang）或 `视频图片类`（view）标签。
   - 视频/图片模型文案改为服务视图用途，下载按钮改为琥珀主按钮。

6. **活动页（`apps/desktop/src/pages/Activity.tsx`）**
   - 新增第三个标签「视图任务」：真实 `fetchMediaJobs()` / `fetchMediaSnapshot()` 轮询，支持类型筛选、搜索、取消、重试、详情、暂停/恢复队列。
   - 「日志」标签改为统一事件流：合并语言日志、视图任务与显卡切换相关日志，支持 全部 / 语言 / 视图 / 显卡切换 筛选。
   - 默认标签跟随顶栏域：语言 → 请求，视图 → 视图任务。

7. **样式与国际化（`styles.css`、`i18n.ts`）**
   - 扁平化覆盖（去阴影/渐变/大圆角）、`.domain-seg`、`.gpu-top`、总览 `.ov-*` 启动台样式。
   - 移植共用样式：`.pill.lang` / `.pill.view`、`.row-status`、`.mk-ev`、`.jobdetail`。
   - `.pagehead` 标题与副标题改为不换行+省略号，修复英文长文案换行。
   - 新增中英文词条：`domain.*`、`launch.*`、`pipe.*`、`card.*`、`other.*`、`top.*`（视图/等待/GPU）、`act.*`（视图任务与事件流）。

## 下次接着做

1. **看板 `Board.tsx`（当前仅声明 `domain` prop，未消费）**
   - 按 `d.html` 实现语言域 / 视图域两套看板。
   - 视图域：顶部服务卡片（任务数、成功率、平均时长、显存峰值）、4 个 KPI（任务总数、成功率、平均时长、等显卡）、任务分布图、服务健康（tela / FFmpeg / 模型 / API 服务 / 视图队列 / GPU 0）、显卡占用时间带、错误列表。
   - 数据来源：真实模式用 `fetchMediaJobs()` + `fetchMediaSnapshot()` 聚合；演示模式用示例数据（可参考 `Studio.tsx` 里的视图数据结构）。
   - 需要从 `design-demos/fusion/mock.css` 移植 `score-row` / `score-metrics` / `mk-kpi` / `mk-ready` / `d-tl` 等样式到 `styles.css`。

2. **连接 `Connect.tsx`（当前仅声明 `domain` prop）**
   - 改为统一接入点表：语言行（OpenAI Base / Anthropic Base / 局域网 Base）与视图行（Media Base 本机 / 局域网 / 端点列表），当前域行高亮、另一域变暗；保留远程入口行。
   - 调用示例改为双栏 curl（语言聊天补全 + 视图提交任务），当前域对应示例高亮。
   - 保留现有 API Key 管理、防火墙修复、诊断复制功能（可放在表下方或独立卡片）。

3. **设置 `Settings.tsx`（当前仅声明 `domain` prop）**
   - 重构为 3 个标签：`语言运行环境` / `视图运行环境` / `通用`，默认标签跟随顶栏域。
   - 视图运行环境：从 `Studio.tsx` 的「设置」标签迁移（tela 可执行文件、FFmpeg 目录、模型目录、输出目录、显卡模式、视图 GPU、自动互让、重新检测 / doctor、引擎与 FFmpeg 安装进度）。
   - 语言运行环境：现有依赖 / 模型 / 启动设置。
   - 通用：现有高级设置、API Key、加速、诊断、应用更新等。

4. **切换中状态**
   - 顶栏与总览在服务停止 / 启动交接期间显示「切换中 · 卸载 → 加载」，接管按钮禁用。

5. **清理**
   - 迁移完成后移除 `Studio.tsx`（或改为内部复用组件），清理 `types.ts` 的 `'studio'` 与 `App.tsx` 的 `NavIcon('studio')` 分支。

6. **联调与验证**
   - 真实后端模式验证视图域 GPU 占用、队列、任务取消/重试、连接地址。
   - `npm run build`（含 `tsc --noEmit`）；demo 模式下检查 1360×840 语言 / 视图 / 已停止 / 英文态。

## 设计参考

- `design-demos/fusion/e.html`：总览最新版（启动台 + 单卡互斥状态）。
- `design-demos/fusion/d.html`：7 页融合方案 D 完整原型（看板 / 活动 / 连接 / 设置）。
- `design-demos/fusion/mock.css`：方案 D 专用样式来源。
- `design-demos/fusion/shots/`：各状态参考截图。

## 验证状态

- `cd apps/desktop && npm run build` 通过（2026-12-22）。
- 已在 demo 模式检查总览的语言运行 / 视图待命 / 已停止 / 英文态；活动页新增标签与事件流已通过类型检查与构建，待浏览器实机细查。
