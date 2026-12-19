<!-- starcode:context-document
{
  "schemaVersion": 1,
  "id": "module-queue-presets-dit",
  "title": "模块规格：共享素材队列、预设系统与 DIT 备份/流程引擎",
  "applicability": {
    "modules": [
      "queue-presets-dit",
      "dit",
      "presets",
      "workflow"
    ],
    "paths": [
      "app/src/lib/fileListContext.tsx",
      "app/src/lib/fileTree.ts",
      "app/src/lib/taskBatches.ts",
      "app/src/components/presetSystem.tsx",
      "app/src/lib/presetStorage.ts",
      "app/src/lib/presetUiRules.ts",
      "app/src/components/DitTabs.tsx",
      "app/src/components/WorkflowEditor.tsx",
      "app/src/lib/workflowGraph.ts",
      "app/src/lib/workflowScript.ts",
      "app/src-tauri/src/workflow_script.rs"
    ]
  },
  "dependsOn": [
    "visual-spec",
    "module-media-pipeline"
  ],
  "sections": [
    {
      "id": "shared-queue",
      "title": "共享素材树与会话态分组批次",
      "global": true
    },
    {
      "id": "preset-system",
      "title": "13 类统一预设系统",
      "global": true
    },
    {
      "id": "dit-backup",
      "title": "DIT 备份引擎",
      "global": false
    },
    {
      "id": "dit-workflow-sandbox",
      "title": "DIT 节点流程画布与高级脚本沙箱",
      "global": false
    },
    {
      "id": "known-issues",
      "title": "已知问题与技术债",
      "global": false
    }
  ]
}
-->

<!-- starcode:section shared-queue -->
# 模块规格：共享素材队列、预设系统与 DIT 备份/流程引擎

> 对应核心代码：[app/src/lib/fileListContext.tsx](../../app/src/lib/fileListContext.tsx)、[app/src/lib/fileTree.ts](../../app/src/lib/fileTree.ts)、[app/src/lib/taskBatches.ts](../../app/src/lib/taskBatches.ts)、[app/src/components/presetSystem.tsx](../../app/src/components/presetSystem.tsx)、[app/src/lib/presetStorage.ts](../../app/src/lib/presetStorage.ts)、[app/src/lib/presetUiRules.ts](../../app/src/lib/presetUiRules.ts)、[app/src/components/DitTabs.tsx](../../app/src/components/DitTabs.tsx)、[app/src/components/WorkflowEditor.tsx](../../app/src/components/WorkflowEditor.tsx)、[app/src/lib/workflowGraph.ts](../../app/src/lib/workflowGraph.ts)、[app/src/lib/workflowScript.ts](../../app/src/lib/workflowScript.ts)、[app/src-tauri/src/workflow_script.rs](../../app/src-tauri/src/workflow_script.rs)

---

## 1. 共享素材树与会话态分组批次

### 1.1 数据模型与双视图语义

`FileListContext` 维护所有 12 个功能页共用的唯一素材队列，并与 Rust `AgentService` 双向同步：

- **顶层来源（`paths` / `selectedSourcePaths`）**：完整勾选的目录保留目录根，供 DIT 备份与流程递归扫描。
- **叶子媒体文件（`allPaths` / `selectedPaths`）**：自动展开目录子树，供批量转码、混音、检测、工具导出与超分使用；各 Tab 通过 `acceptsFile`（如 `isAudioVisualPath`、`isVideoPath`、`isVisualMediaPath`）自动筛选可执行项并记录跳过项。
- **会话态分组（`groups: FileGroup[]`）**：
  - 勾选素材后右键「分为一组」，列表中以组标题行 + 缩进成员行呈现，成员支持右键直接移出分组。
  - `buildTaskInputUnits` 将每个分组派生为按序执行的独立运行批次（`TaskInputUnit`），未分组已选素材汇总为最终批次；跨组/组内同名输出自动避让编号；无分组时保持单批次行为。
  - 分组为会话态，随素材列表清空而清除，不污染持久化预设。

### 1.2 拖拽交互契约

- **外部拖入**：支持 Windows 资源管理器原生拖入文件与目录（自动识别目录树节点）。
- **内部拖拽排序与拖入画布**：因 Tauri 开启原生文件拖放时会拦截 HTML5 drag/drop，内部列表排序（顶层、同层子目录、分组顺序、组内成员顺序）与向流程画布拖入独立 `material` 节点统一采用 **Pointer Events**（[app/src/lib/materialDrag.ts](../../app/src/lib/materialDrag.ts)），带移动阈值、Escape/失焦/卸载清理与行避让平滑过渡。

---

<!-- starcode:section preset-system -->
## 2. 13 类统一预设系统

### 2.1 预设分类与唯一存储源

当前共管理 13 类独立预设（`PRESET_TYPES`）：`encode`、`mix`、`check`、`alpha`、`upscale`、`matting`、`screenshot`、`segment`、`gif`、`webp`、`sequence`、`backup`、`workflow`。

- **权威存储**：已从旧 `localStorage`（`shadowencoder.presets.v2`）迁移至 Rust `shadowencoder-agent-core` 托管的 SQLite 数据库（前端首次启动执行一次内部迁移命令 `preset.migrate` 后即停止写 `localStorage`）。
- **空预设出厂原则**：Fresh install 状态下 13 类预设全部为空，并自动清理历史遗留的 `*-default-*` 内置预设 ID。
- **版本感知（`revision`）**：每个预设维护递增整型 `revision`，流程节点引用预设时记录其版本并在变化时可感知。
- **UI 规则共享**：主界面与预设管理弹窗共用 `presetUiRules.ts`（显隐与禁用状态一致）与 `BackupFields` 等组件；预设列表支持拖拽排序并持久化；**导出 JSON** 通过 Rust `export_presets` 调用原生保存对话框（避开 WebView2 拦截 `<a download>`），**导入 JSON** 通过前端隐藏 `<input type="file" accept="application/json,.json">` 文件选择器读取。
- **导入兼容性**。支持当前导出的 `{type, presets}` 和预设数组。转码页还支持手动导入 [1.0 预设文件](../../app/presets.json)，依次追加 `defaults` 和 `custom`，保留现有 ID 与 revision，仅缺 ID 或旧格式文件内重复 ID 时生成新 ID。当前格式同 ID 同内容跳过，冲突拒绝整批导入。首次启动跨库合并规则见 [2.3.0](../releases/v2.3.0.md)。此旧格式的 `audioOnly: true` 按静音视频处理，`scale` 按长边处理。类型不匹配或参数结构无效时整批拒绝导入。

---

<!-- starcode:section dit-backup -->
## 3. DIT 备份引擎（`dit_backup`）

后端无 Tauri 窗口依赖核心实现，按源文件与目标目录列表**顺序循环**执行复制与校验：

- **过滤规则**：扩展名白名单、最小文件体积（`minSizeBytes`）、仅媒体文件（`mediaOnly`）、目录递归开关（`recursive`）。
- **操作模式**：`copy`（复制）与 `move`（移动；**Agent CLI 禁止调用 `move`**）。
- **完整性与安全**：
  - 支持 MD5 逐文件校验（`verifyMd5`）；GUI 默认可选 `reuseIdentical` 复用 MD5 相同的既有目标文件，Agent 任务强制关闭以保证可撤回。
  - 写入过程使用 `.shadowencoder-part-*` 临时文件，取消或失败时原子清理残留，不留下半成品目标文件。
  - 冲突策略支持 `rename`（按模板重命名）与 `subdirectory`（放入冲突子目录），拒绝静默覆盖。
  - 多目标容量估算前对卷根路径进行大小写归一化（修复 `D:` 与 `d:` 重复计卷问题）。

---

<!-- starcode:section dit-workflow-sandbox -->
## 4. DIT 节点流程画布与高级脚本沙箱

### 4.1 节点图与类型化端口（`workflowGraph.ts` + `@xyflow/react`）

- 画布左上角加号或空白处右键可搜索节点。回车添加，展开箭头编辑参数，右键可复制或聚焦，复制保留参数并分配新 ID，连线可点击两端完成。
- **触发方式**：手动启动，或「插入可移动卷」监听（按卷标关键字匹配 + 挂载稳定防抖等待 + 停止即撤回监听）。
- **5 类强类型端口**：`media`、`bool`、`number`、`report`、`error`；连线校验拒绝未知端口、类型不匹配、重复边、自环与环路（DAG）。
- **节点类型清单**：
  1. 默认输入起点 `__workflow_start__`（支持删除与恢复）
  2. 独立素材输入 `material`（绑定单个文件路径，可从素材列表拖入画布）
  3. 动作节点 `backup` / `transcode` / `mix` / `check` / `screenshot` / `segment` / `sequence` / `gif` / `webp` / `alpha` / `upscale` / `matting`，各自绑定预设 ID 和 revision。转码对应 `encode`，流程不能嵌套。
  4. 过滤节点 `filter`（媒体类型 + 文件名包含）
  5. 探测节点 `probe`（`long_edge`、`frame_rate`、`list_index`、`reverse_index`）
  6. 逻辑节点 `logic`（`count`、`math`、`compare`、`boolean`）
  7. 闸门分流 `gate`（按布尔条件分流媒体）
  8. 输出设置覆盖 `outputOverride`（位于转码/混音之前，独立覆盖 `location`/`directory`/`subdirectory`/`naming`/`nameTemplate`，不修改原预设）
  9. 终态输出 `output`（`collect`/`copy`/`move`/`restore` + 可选写日志）
  10. 高级自定义脚本 `script`（详见 4.2）

### 4.2 高级自定义 JS 脚本沙箱与预处理/编码分离契约

- **输入模式（v2.2.8）**：
  - `merge`（默认）：合并全部连入素材为有序 `inputs` 数组执行一次计划；若某连入素材未被滤镜引用，输出黄色警告。
  - `separate`：对每个连入素材分别独立运行脚本及下游流程。
- **安全沙箱（`workflowScript.ts`）**：
  - 运行于隐藏的 `sandbox="allow-scripts"` opaque-origin `iframe` 内的 Web Worker；CSP 强制 `default-src 'none'; connect-src 'none'`，无网络、无文件系统、无 Tauri IPC。
  - 硬性上限：脚本 ≤ 64K 字符、返回 JSON ≤ 70K、输入素材 1–32 个、单次执行超时 3 秒（外层兜底 3.5 秒），支持取消轮询。
- **预处理/编码分离契约（v2.2.7 起生效）**：
  - 脚本入参：`inputs: Array<{ name, index, width, height, fps, duration }>`。
  - 脚本出参：**仅允许** `{ filterComplex: string, duration: number }`（`duration ∈ [0.1, 86400]`，最终视频输出标签必须为 `[out]`）；返回任何编码器、格式或输出路径字段将被直接拒绝。
  - 原生白名单校验（[app/src-tauri/src/workflow_script.rs](../../app/src-tauri/src/workflow_script.rs)）：仅放行纯媒体滤镜（`scale`/`pad`/`crop`/`overlay`/`xstack`/`hstack`/`vstack`/`trim`/`concat`/`fade`/`xfade`/`lut`/`colorspace`/`zscale` 等 50 个白名单滤镜），明确禁止 `movie`、`amovie`、`drawtext` 文件选项及 `=/`、`: /`、`\0` 等外部资源语法，强制 `-protocol_whitelist file,pipe`。
  - 预处理计划直接拼接下游转码节点的预设滤镜并在**同一次 FFmpeg 调用**中完成编码（零中间文件）；音频按转码预设取自首个输入素材（`0:a?`）；拒绝纯音频预设或视频流复制预设承接预处理计划。
  - 仓库内置参考脚本：[app/workflow-scripts/4k-three-grid.js](../../app/workflow-scripts/4k-three-grid.js)（3 路 1080p 素材拼 4K 四格画布）。

---

<!-- starcode:section known-issues -->
## 5. 已知问题与技术债

- 2.3.0 跨库合并时，手动线性流程仅在所有动作遇错停止且无有效条件分支时补建收集输出图。保留原 steps 和引用的修订号。带分支的旧结构保留待人工转换。
