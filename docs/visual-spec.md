<!-- starcode:context-document
{
  "schemaVersion": 1,
  "id": "visual-spec",
  "title": "KFL 视觉与交互基线规格 — ShadowEncoder",
  "applicability": {
    "modules": [
      "ui",
      "visual-spec",
      "upscale",
      "player-preview",
      "queue-presets-dit"
    ],
    "paths": [
      "app/src/App.tsx",
      "app/src/components/**",
      "app/src/styles/**",
      "app/src/lib/themeAccent.ts",
      "app/src/lib/muiTheme.ts",
      "app/src/lib/modalLayer.ts"
    ]
  },
  "dependsOn": [],
  "sections": [
    {
      "id": "context",
      "title": "上下文与范围",
      "global": true
    },
    {
      "id": "design-contract",
      "title": "设计契约",
      "global": true
    },
    {
      "id": "kfl-baseline",
      "title": "KFL 规则基线与当前核查状态",
      "global": false
    },
    {
      "id": "verification-guide",
      "title": "变更与验证指引",
      "global": false
    }
  ]
}
-->

<!-- starcode:section context -->
# KFL 视觉与交互基线规格 — ShadowEncoder

> 本文档遵循 **Kasidia Frontend Law (KFL)** 模板，沉淀 ShadowEncoder 已批准的视觉设计系统、语义 Token、布局与组件契约。所有后续前端开发与 Starcode 视觉审查（G1/G2/G3）默认以本文档作为 **Inherit（继承）** 基线。

---

## 1. Context（上下文与范围）

- **Mode / Stage**：Baseline Record（日常新增页面、修复与增强默认采用 `Change` / `Build` + **Inherit** 路径）
- **Scope**：主应用外壳（`App.tsx`）、13 个功能工作页、统一 UI 控件库（`ui.tsx`）、预设系统（`presetSystem.tsx`）、输出设置（`OutputSettings.tsx`）、素材选择弹窗（`MediaPickerDialog.tsx`）、原生播放器（`VideoPlayer.tsx`）、节点流程画布（`WorkflowEditor.tsx`）与超分工作页（`UpscaleTab.tsx`）
- **Visual Path**：**Inherit**（已有成熟上线产品视觉体系；除非用户明确要求整站改版，否则禁止重开 Explore 视觉探索或生成模仿设计图）
- **Authorization**：继承已发布版本 `v2.2.0`–`v2.2.9` 确立的视觉语言与 [AGENTS.md](../AGENTS.md) 中的真实运行验证规则

| 主题 | 已确立事实 / 来源 |
| --- | --- |
| 核心任务与主操作 | 桌面端媒体批量处理工作站：将素材导入共享队列 → 配置/套用预设参数 → 预览确认 → 启动处理并实时追踪日志与进度 |
| 支持平台、输入与窗口范围 | Windows 10/11 桌面端为主（键鼠 + 拖拽 + 右键菜单 + 快捷键），默认窗口 `1360×820`，最小尺寸 `1200×760`；**不含移动端/320px/375px 断点** |
| 真实内容与数据 | 本地媒体文件路径、ffprobe 元数据、SQLite 真实预设与任务状态；Fresh install 预设为空，禁止注入虚假演示数据 |
| 品牌、主题与几何语言 | 名称 `ShadowEncoder`，标志 `./icon.svg` + 放射星芒（`BrandRayField`）；默认深色主题「黑底 · 低饱和紫 · 零圆角」，同时支持浅色、跟随系统、高对比度与 6 档强调色 |
| 现有系统与视觉参考 | 真实界面截图 [docs/screenshot.jpg](./screenshot.jpg)、令牌源码 [app/src/styles/theme.css](../app/src/styles/theme.css)、强调色推导 [app/src/lib/themeAccent.ts](../app/src/lib/themeAccent.ts)、MUI 镜像 [app/src/lib/muiTheme.ts](../app/src/lib/muiTheme.ts) |
| 图标族、语言与阅读方向 | 定制线性 SVG 图标集（[app/src/components/icons.tsx](../app/src/components/icons.tsx)，14–20px）；简体中文（LTR） |
| 必须保留的既定决策 | 零圆角（`--radius: 0`）、三栏可拖拽工作区、无全局任务遮罩、细贴边 4px 滚动条、MUI 与 CSS Token 同步 |

**Consequential open questions**：无（新增 `UpscaleTab` 属于 Inherit 路径内的同系页面，仅需在真实桌面端完成常规视觉与交互验收）。

---

<!-- starcode:section design-contract -->
## 2. Design Contract（设计契约）

### 2.1 视觉意图与优先级

1. **硬朗、专业、低干扰的暗房工作台气质**：以极深紫灰底色衬托视频画面与时间轴，用低饱和度主题色承担聚焦与主动作，避免花哨渐变、圆润卡片和营销化装饰文案。
2. **信息密度与效率优先**：同一窗口内完成选材、调参、预览与结果追踪；三栏宽度支持拖拽微调与侧栏收缩，不强迫用户频繁切换页面。
3. **诚实状态反馈**：不制造虚假成功或静默覆盖；任务执行时锁止冲突操作但允许随时查看结果与中止任务。

### 2.2 布局所有权与共享边界

- **主框架（`app/src/App.tsx` + `ColumnLayoutProvider`）**：
  - **左侧固定导航轨**：宽 `--rail-w: 68px`，13 个功能项固定高 `52px`，小窗口仅功能区纵向滚动。顶部标志打开设置，底部保留更新入口和版本号；滚动条出现时高亮仍铺满左右全宽。
  - **三栏工作区**（中间以 `ResizeHandle` 分隔）：
    1. **共享素材栏**：树形文件列表 + 会话态分组 + 右键菜单 + 拖入/拖拽排序。
    2. **功能参数与预设栏**：可折叠参数分组 + 统一预设条 + 底部操作条（启动/停止）。
    3. **预览与结果栏**：原生 `libmpv` 播放器（或超分图像预览）/ 流程节点画布 / 任务进度条与结构化日志，支持完全收缩；三栏列宽（`ColumnLayoutProvider` 默认 `wFiles=280`、`wParams=400`）仅保留在当前 React 会话态，不跨应用重启持久化。

### 2.3 排版与语义 Token 契约

- **字体**：
  - 正文：`--font: "PingFang SC", "Microsoft YaHei UI", "Noto Sans CJK SC", system-ui, sans-serif`（基准 `13px`）
  - 等宽：`--font-mono: "Cascadia Mono", Consolas, "PingFang SC", "Microsoft YaHei UI", monospace`（用于时间码、分辨率、日志、路径与校验信息）
- **几何与控件尺寸**：
  - 统一零圆角：`--radius: 0`（MUI `shape.borderRadius: 0`）
  - 统一表单控件高度：`--ctrl-h: 34px`
  - 统一微过渡：`--transition: 140ms cubic-bezier(0.2, 0.7, 0.3, 1)`
  - 中文字形对齐校正：横向图文按钮（`.se-btn-with-icon > svg` 等）图标微调 `top: -1px` 以与中文字形视觉中心对齐。
- **核心色阶（默认紫 `#6d5da5` 基线，可由 `themeAccent.ts` 动态推导）**：

| 语义角色 | Dark 默认值 | Light 默认值 | 用途 |
| --- | --- | --- | --- |
| `--bg` | `#0d0b11` | `#f3f2f6` | 最底层应用背景 |
| `--surface` / `--surface-2` / `--surface-3` / `--surface-4` | `#15131a` / `#1b1921` / `#232029` / `#2c2834` | `#ffffff` / `#f7f5f9` / `#ece9f0` / `#ded9e4` | 面板、控件、悬浮与滚动条阶梯表面 |
| `--text` / `--text-dim` / `--text-muted` / `--text-faint` | `#ece8f2` / `#c6bfd1` / `#8d8498` / `#605870` | `#211d28` / `#4f4858` / `#696171` / `#99919f` | 主文、次文、辅助与禁用文本 |
| `--primary` / `--primary-hover` / `--primary-bright` | `#6d5da5` / `#7e6fb6` / `#a89ccf` | `#6d5da5` / `#5f5094` / `#554785` | 主操作、焦点边框、选中与强调 |
| `--border` / `--border-strong` | `#2a2731` / `#3d3946` | `#ddd8e3` / `#c9c2d1` | 弱分割线与控件描边 |
| `--success` / `--warning` / `--error` / `--info` | `#35c37c` / `#e5b04e` / `#e05a4f` / `#5aa2f0` | `#237a50` / `#956511` / `#b23d36` / `#286fae` | 状态徽章、校验与日志语气 |

- **内置 6 档强调色**：默认紫 `#6d5da5`、冷蓝 `#3578a8`、青绿 `#23858c`、松绿 `#3f7f5f`、琥珀 `#9b6a2f`、玫红 `#a24f63`（运行时动态派生完整明暗表面色阶，并支持高对比度目标比提升：主文 9:1、次文 7:1、禁用与语义色 4.5:1）。
- **焦点与滚动条**：键盘聚焦沿用 `:focus-visible` 的边框、背景或文字颜色变化；细滚动条 `4px`，hover 显主题色。

### 2.4 共享组件所有权

| 组件 / 文件 | 共享职责与约束 |
| --- | --- |
| `app/src/components/ui.tsx` | 全应用基础表单与反馈原语（`Button`、`ComboBox`、`StatusBadge`、`AnimatedHeight`、`ProgressBar`、折叠分组、右键菜单等）；任务结果面板实际调用 `ui.ProgressBar`，新增页面优先复用而非另起样式 |
| `app/src/components/OutputSettings.tsx` | 跨功能统一输出位置、子目录、命名模板预览与表单状态（被转码、混音、导出、超分与预设管理器共用） |
| `app/src/components/presetSystem.tsx` | 13 类预设下拉条、实时摘要卡片与预设管理弹窗；强制与主界面共用 `presetUiRules.ts` 字段显隐与禁用规则 |
| `app/src/components/MediaPickerDialog.tsx` | 统一文件/目录选择弹窗（三态全选表头、Shift 区间选、空白框选、物理居中对勾） |
| `app/src/components/VideoPlayer.tsx` + `lib/modalLayer.ts` | 原生 libmpv 预览；任何全屏/模态弹窗打开时必须调用 `useModalLayerRegistration()` 通知暂停展示原生 GPU 表面，避免遮挡弹窗 |
| `app/src/components/ProgressBar.tsx` | `ui.ProgressBar` 的独立同接口封装件（供需要单独引用的场景备用）；任务主面板当前直接使用 `ui.tsx` 中的 `ui.ProgressBar` |

### 设置、模型与超分交互

- **设置**沿用共享弹窗和原生预览避让。外观页为 500×448，模型页为 1040×720，上限为视口宽度的 92% 和高度的 88%。切页时宽高同步过渡，内容用 `ui.AnimatedSwitch` 进出，关闭时弹窗与背景一起退出。遵循系统减少动态效果偏好。
- **操作分层**。设置和模型分类沿用 `SegmentedSwitch`，等宽铺满。模型行预留操作空间，悬停、键盘聚焦时显示，粗指针设备常显。取消、重试和删除确认保持可见。校验、删除及目录维护使用 `ui.ContextMenu`，Esc 先退出菜单或确认，再关闭设置。
- **倍率**。超分和抠图从运行环境直达模型管理。图片和视频分别选择原生倍率，固定值和分段控件均占 28px。只在倍率栏显示当前固定倍率，不在模型名旁重复。选项、下载操作使用共享切换和折叠过渡，预计尺寸跟随实际倍率。

### 2.5 Preserved Choices（必须延续的既定设计决策）

1. **严格零圆角**：全应用与 MUI 组件均保持 `borderRadius: 0`，不得在局部页面引入圆角卡片或胶囊按钮破坏一致性。
2. **禁止全局“任务运行中”遮罩**：已于 v2.2.0 后显式移除；运行中仅按规则禁用冲突参数与切换，保留队列滚动、结果切换与停止按钮可操作。
3. **桌面工作站宽度基线**：仅针对 `>= 1200×760` 桌面窗口布局优化，不引入移动端折叠抽屉或手机端断点。
4. **原生文件对话框替代 HTML5 下载**：WebView2 环境下预设导出等文件写入必须走 Rust `rfd` 原生保存对话框。

---

<!-- starcode:section kfl-baseline -->
## 3. KFL 规则基线与当前核查状态

| Rule ID | 适用范围 | 级别与来源 | 当前状态 | 处置结论 | 证据 / 说明 |
| --- | --- | --- | --- | --- | --- |
| `GOV-1` | 全局 UI 与新增页面 | required（用户与既有系统优先） | pass | conforms | 已有 `v2.2.0`–`v2.2.9` 确立黑底低饱和紫零圆角桌面体系 |
| `RAD` | 全量控件与面板 | default（已升级为项目保留决策） | pass | intentional choice | 全局 `--radius: 0` 与 MUI `borderRadius: 0`，已写入 `theme.css` 与 `muiTheme.ts` |
| `MIN-5` | 左侧导航轨与主要操作 | default（上下文图标/文案角色） | pass | conforms | 导航项保留清晰中文标签 + 20px 线性图标；紧凑动作使用图标+tooltip |
| `COL-3` | Dark/Light 与 6 档强调色 | advisory（高对比度模式主动采纳） | pass (unit) | conforms | `app/tests/appTheme.test.mjs` 校验主题与高对比度色阶推导；新增 `UpscaleTab` 视觉对比待真机复核 |
| `ALN-22` / `MOT` / `MIN-7` | 设置、模型、倍率 | required | pass (browser) | conforms | 最小窗口下设置两项各 232px，分类五项各 200px，倍率行高 28px。往返切换、快速反向、减少动态效果、二次确认和重试已在隔离浏览器验证。 |
| `VER-1` | 设置、超分、抠图 | required | 部分实测 | action needed | 浏览器使用隔离的模型状态和任务响应。桌面端真实文件操作、原生预览遮挡与系统缩放未复测。 |
| `VER-2` | 窗口范围 | required（桌面范围） | pass (baseline) | conforms | 仅桌面 `>= 1200×760`，移动端明确 `out of scope` |

---

<!-- starcode:section verification-guide -->
## 4. 变更与验证指引

- **新增或修改任意 UI 切片时**：先复核本文档中的 Token 与共享组件所有权，优先在 `ui.tsx`、`OutputSettings.tsx` 或 `theme.css` 的既有语义变量上修改，避免硬编码颜色或重复造组件。
- **验证门禁**：遵循 [AGENTS.md](../AGENTS.md) —— 启动 `app\dev-tauri.bat` 检查实际窗口中的三栏布局、暗/亮主题切换、高对比度、弹窗防遮挡（`modalLayer`）与核心交互链路，再辅以 `npx tsc --noEmit` 与 `npm test`。
