<!-- starcode:context-document
{
  "schemaVersion": 1,
  "id": "module-agent-cli",
  "title": "模块规格：Agent CLI 与本机多端协作",
  "applicability": {
    "modules": [
      "agent-cli"
    ],
    "paths": [
      "app/agent-protocol/**",
      "app/agent-core/**",
      "app/agent-cli/**",
      "app/src-tauri/src/agent_ipc.rs",
      "app/src/lib/agentApi.ts",
      "app/src/lib/agentTaskBridge.ts"
    ]
  },
  "dependsOn": [
    "module-queue-presets-dit"
  ],
  "sections": [
    {
      "id": "boundaries",
      "title": "模块定位与 Crate 边界",
      "global": true
    },
    {
      "id": "ipc-security",
      "title": "本机 IPC 传输与安全边界",
      "global": true
    },
    {
      "id": "protocol-access",
      "title": "协议命令面、CLI 可见性与访问控制边界",
      "global": false
    },
    {
      "id": "safety-undo",
      "title": "安全与撤回硬约束",
      "global": true
    },
    {
      "id": "gaps-evolution",
      "title": "已知缺口与后续演进",
      "global": false
    }
  ]
}
-->

<!-- starcode:section boundaries -->
# 模块规格：Agent CLI 与本机多端协作（实装规格与契约）

> 对应核心代码：[app/agent-protocol/src/lib.rs](../../app/agent-protocol/src/lib.rs)、[app/agent-core/src/service.rs](../../app/agent-core/src/service.rs)、[app/agent-core/src/schema.rs](../../app/agent-core/src/schema.rs)、[app/agent-cli/src/main.rs](../../app/agent-cli/src/main.rs)、[app/agent-cli/resources/shadowencoder-cli-skill.md](../../app/agent-cli/resources/shadowencoder-cli-skill.md)、[app/src-tauri/src/agent_ipc.rs](../../app/src-tauri/src/agent_ipc.rs)、[app/src/lib/agentApi.ts](../../app/src/lib/agentApi.ts)、[app/src/lib/agentTaskBridge.ts](../../app/src/lib/agentTaskBridge.ts)  
> 历史设计参考：[docs/agent-cli-design.md](../agent-cli-design.md)（原设计文档已于 v2.2.0–v2.2.9 完整落地，本文档以当前代码实装为准）

---

## 1. 模块定位与 Crate 边界

Agent CLI 使外部 AI Agent 能够安全、透明、可撤回地操作正在运行的 ShadowEncoder 桌面实例，与用户共享同一份状态与任务队列，而非另建旁路。

| Crate / 文件 | 职责 | 关键依赖与约束 |
| --- | --- | --- |
| `shadowencoder-agent-protocol` | 协议常量（`PROTOCOL_VERSION = 1`、`MAX_MESSAGE_BYTES = 1 MiB`）、`AgentRequest` / `AgentResponse` / `AgentCommand` / `AgentSnapshot`、12 个错误码、跨平台端点名称生成 | 仅依赖 `serde` / `serde_json`；所有请求结构启用 `#[serde(deny_unknown_fields)]` |
| `shadowencoder-agent-core` | 唯一权威状态机 `AgentService`、SQLite 持久化（`shadowencoder-agent.sqlite3`）、13 类功能字段 Schema、乐观 revision 校验、幂等 `requestId`、20 步冲突感知撤回日志 | `rusqlite`（bundled）、`md-5`（任务输出哈希校验） |
| `shadowencoder-cli` | 独立可执行 Sidecar，构建时不链接 GUI/Tauri/libmpv；内嵌完整 Skill Markdown（`include_str!`，当前 Skill `version: 3`）；由 `npm run build:cli` 暂存并经 `bundle.externalBin` 打入分发包 | 仅依赖 `serde_json` + `agent-protocol`；离线支持 `help` / `-h` / `--help` / `--version` |
| `app/src-tauri/src/agent_ipc.rs` | GUI 进程内常驻的本机 IPC 服务端线程；提交成功后向前端广播 `shadowencoder://agent-state-changed` 事件 | Windows Named Pipe + 当前用户 SID SDDL；Unix Domain Socket `0700`/`0600` |
| `app/src/lib/agentApi.ts` & `agentTaskBridge.ts` | 前端 Tauri `agent_request` 桥接、事件订阅及 Agent 发起任务在对应功能页的自动路由与进度回写 | 与 `App.tsx`、`FileListContext`、`PresetStoreProvider`、`TaskRunnerProvider` 协作 |

---

<!-- starcode:section ipc-security -->
## 2. 本机 IPC 传输与安全边界

- 开发版在 Windows 端点哈希输入追加 |dev，Unix 目录追加 .dev。正式版保留原端点，CLI 与 GUI 需使用相同构建类型。
- **Windows 端点**：`\\.\pipe\shadowencoder-agent-{fnv1a64(USERDOMAIN\USERNAME|LOCALAPPDATA)}`；通过 `CreateNamedPipeW` 设置 `PIPE_REJECT_REMOTE_CLIENTS` 与仅允许 `SYSTEM` + 当前进程用户 SID 的 SDDL（`D:P(A;;GA;;;SY)(A;;GA;;;{sid})`）。
- **macOS / Linux 端点**：`$HOME/Library/Application Support/com.shadowencoder.app/agent.sock` 或 `$XDG_DATA_HOME/com.shadowencoder.app/agent.sock`（目录 `0700`，socket `0600`）。
- **帧与容量约束**：换行分隔 JSON，单条请求或响应严格限制 `<= 1 MiB`；不开放任何 TCP/HTTP 端口。
- **生命周期边界**：CLI 不是独立转码器也不拉起守护进程。当主程序未启动时，除 `help`/`-h`/`--help`/`--version` 外，所有命令立即返回退出码 `2` 与结构化错误 `APP_NOT_RUNNING`。

---

<!-- starcode:section protocol-access -->
## 3. 协议命令面、CLI 可见性与访问控制边界

运行 `shadowencoder-cli capabilities` 或 `help --json` 可离线读取 [命令目录](../../app/agent-cli/resources/commands.json)，含预览标志、参数顺序、示例与错误建议。`help command model remove --json` 可单独读取子命令。`schema show FUNCTION` 返回实际字段类型、取值、范围、节点和端口。以 `model list` 为准核对已安装模型与支持倍率。

在 `desktop tab upscale` 选择超分页，`source activate PATH` 激活队列中的素材。`preview compare status` 返回输入、最近成功输出与当前模式。`preview compare original` 和 `preview compare result` 切换原素材与超分结果，`preview compare split` 仅用于图片。视频加载后可用 `preview status` 核对秒数和尺寸。

`schema show upscale` 返回图片设置约束。Kandinsky 使用 `kandinskyCreativity`，SeedVR2 使用 `seedColor`、`seedInputNoise`、`seedLatentNoise`，HYPIR 使用 `hypirPrompt`。执行时只传对应模型的选项。

桌面操作包含 `desktop` 工作页与任务状态、`settings` 外观、`group` 分组、`source` 目录树与顺序、`model` 模型管理、`preview` 播放定位与裁剪、`preset` 当前面板、应用、复制、排序、导入导出，以及需确认的备份和流程执行。预设相关操作可切换目标工作页。命名管道只接受 Agent 身份。

### 3.1 CLI 命令行面 vs 内部协议命令（拆分对照）

1. **CLI 公开子命令（`shadowencoder-cli` 解析器支持）**：
   - **只读与事件流**：`help` / `-h` / `--help`、`help command <cmd>`、`--version`、`status --json`、`watch --jsonl [--after <seq>]`（**基于协议 `events.after` 循环轮询**，区别于桌面前端订阅 Tauri 事件）、`schema list/show`、`preset list/show`、`source list`、`task list/show`、`history list`
   - **单项预设修改**：`preset create`（**不要求 `--revision`**）、`preset rename` / `preset set`（仅标量：字符串/数字/JSON 布尔，拒绝数组和对象）/ `preset item-add` / `preset item-remove` / `preset delete`（均须携带 `--revision <n>`）
   - **素材队列管理**：`source add <path>`（单条既有路径、拒绝通配符、**不要求 `--revision`**）、`source remove` / `source select` / `source unselect`（均须携带 `--revision <n>`）
   - **流程编排**：`workflow node-add/node-set/node-remove`、`workflow edge-add/edge-remove`、`workflow script-set --file <path.js>`（均须携带 `--revision <n>`）、`workflow validate`（只读）
   - **任务执行与撤回**：`task start <function> --preset <preset-id> --scope selected|all --revision <n>`、`task cancel <task-id>`（**不要求 `--revision`**，且**不写入** 20 步撤回栈）、`undo`（**不要求 `--revision`**）
2. **仅内部协议命令（`AgentCommand` 定义，CLI 解析器不提供对应子命令）**：
   - 只读同步：`snapshot`、`events.after`（供 GUI 同步全量快照及 CLI `watch` 底层轮询调用）
   - 写同步：`preset.migrate`、`preset.gui_replace_type`、`source.gui_replace`、`task.gui_update`

### 3.2 三层访问控制边界

1. **CLI 命令行可见性**：`shadowencoder-cli` 参数解析器仅构造上述公开子命令对应的 `AgentCommand`，不暴露 `snapshot`、`preset.migrate`、`preset.gui_replace_type`、`source.gui_replace`、`task.gui_update` 等内部协议命令。
2. **服务端角色校验（`agent-core` `ensure_actor`）**：
   - `preset.migrate`、`preset.gui_replace_type`、`source.gui_replace` 仅允许 `Actor::Gui`；
   - `task.gui_update` 允许 `Actor::Gui` 与 `Actor::System`；
   - `task.cancel` 允许 `Actor::Agent` 与 `Actor::Gui`。
3. **本机 IPC 传输层访问控制**：Windows Named Pipe 强制 `PIPE_REJECT_REMOTE_CLIENTS` 与仅允许 `SYSTEM` + 当前用户 SID 的 SDDL；Unix Domain Socket 强制目录 `0700`、socket `0600`。传输层用于隔离其他系统用户与远程连接，同一本机用户进程接入后按协议字段中的 `actor` 进入服务端角色校验。

### 3.3 v2.2.9 完整任务支持矩阵（共 13 类）

`encode`、`mix`、`check`、`alpha`、`backup`、`workflow`、`screenshot`、`gif`、`webp`、`sequence`、`segment`、`upscale`、`matting`。

- 任务启动瞬间冻结当前预设快照（含关联预设，如 `segment` 引用的 `clipPresetId` 与 `workflow` 引用的全部动作预设）以及当前 GUI 勾选素材与分组批次（`inputUnits`），后续队列修改不静默篡改已启动任务的输入。

---

<!-- starcode:section safety-undo -->
## 4. 安全与撤回硬约束

1. **先预览再确认**。`model remove`、`backup move`、`workflow run`、`source clear`、`group remove`、`preset delete` 和涉及任务的 `undo` 返回 `requiresConfirmation`、影响范围、确认码及过期时刻。向用户列出影响并取得明确授权后，原样附加 `--confirm TOKEN`。令牌绑定会话、参数、版本与影响范围，五分钟内单次有效。普通 `task start` 仍拒绝移动。移动备份强制 MD5 校验，预设文件导出拒绝覆盖。
2. **乐观锁与幂等**：针对既有实体的改删与 `task start` 命令携带 `expectedRevision`（`preset create`、`source add`、`task cancel`、`undo` 不要求 `--revision`）；所有请求带唯一 `requestId`，状态已被用户修改时返回 `REVISION_CONFLICT`，持久化写操作以 `requestId` 幂等。
3. **20 步冲突感知撤回**：
   - 仅记录 `actor = agent` 且带有逆操作（`undo: Some(...)`）的成功写操作，持久化保留最近 20 步；`task cancel` 仅产生 `undo: None` 的变更事件，**不占用也不写入撤回栈**；每次 `undo` 仅撤回当前 `SHADOWENCODER_AGENT_SESSION` 的最新一步。
   - **用户修改优先**：配置字段若已被用户改动则返回 `UNDO_CONFLICT` 且绝不覆盖；已完成任务的撤回会逐一校验任务所建输出文件的存在性与完成时 MD5 哈希，任一输出被外部修改则返回 `OUTPUT_CHANGED` 并整次拒绝撤回；对运行中任务执行 `undo` 等价于取消该任务。

---

<!-- starcode:section gaps-evolution -->
## 5. 已知缺口与后续演进

- 桌面命令经 `desktop.action` 转给运行中的工作页，使用同一套面板、播放器与任务运行器。此类命令不写 Agent 撤回栈。桌面进程启动后会先等待界面就绪，最多 20 秒，只重发就绪探测。实际命令仅分发一次，发送后最多等待 15 秒接收回执。长任务返回 `accepted` 后用 `desktop status` 查询，`desktop cancel` 停止。超时后先读回状态，禁止盲重试。独立 `task start` 仍由 Rust 持久化快照并通过 `task show` 查询。
- 预设引用保留原有 ID，跨库合并时同步重映射冲突引用。手动导入流程需同时提供它引用的预设。`workflow run` 返回触发条件、输入批次、图、关联预设及移动节点。等待未知磁盘时禁止预先授权移动。
- **错误码清单（12 项）**：`APP_NOT_RUNNING`、`PROTOCOL_MISMATCH`、`VALIDATION_ERROR`、`REVISION_CONFLICT`、`UNDO_CONFLICT`、`HISTORY_EMPTY`、`TASK_BUSY`、`DESTRUCTIVE_COMMAND_DENIED`、`OUTPUT_CHANGED`、`PERMISSION_DENIED`、`NOT_FOUND`、`INTERNAL_ERROR`。
