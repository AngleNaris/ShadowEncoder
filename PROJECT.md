# ShadowEncoder 项目总览（唯一事实入口）

> 本文档为 **ShadowEncoder** 接入 **Starcode** 规范后的项目唯一事实入口（Single Source of Truth）。所有开发计划、模块契约、视觉基线与交付验收均以此文档及关联子文档为权威依据。

---

## 1. 项目定位与目标

**ShadowEncoder** 是 **THE SHADOW** 全家桶中的专业桌面媒体处理工作站（Windows 10/11 优先，同时保留 Linux/macOS 底层抽象），采用 **Tauri 2 + React 18 + Rust** 架构，将日常影视后期与内容生产中零散的媒体工具整合为单一窗口、共享素材队列的统一工作台：

- **批量处理**：转码（`encode`）、混音（`mix`）、媒体规格检测（`check`）、Windows 本地图片和视频多倍率超分（`upscale`）。
- **片段与图像工具**：上下分屏透明通道合成（`alpha`）、截图（`shot`）、序列帧导出（`sequence`）、片段截取（`clip`）、GIF 动图导出（内置静态 Gifski 1.34.0 RGBA 管线 + FFmpeg 回退）、WebP 动图导出（`webp`）。
- **DIT 备份与可视化流程**：多目标 MD5 校验备份（`dit-backup`）与基于节点画布的条件分支/沙箱脚本自动化流水线（`dit-workflow`）。
- **原生 GPU 预览**：内置 64 位 `libmpv` 硬件渲染播放器，支持逐帧步进、入出点区间选择与画布裁剪框选。
- **人机协作 Agent CLI**：随包内置 `shadowencoder-cli`，通过仅限当前用户的本机 IPC 与 GUI 共享 SQLite 唯一状态源，支持单步可观测修改与最近 20 步冲突感知撤回。

### 当前基线标识

| 项目维度 | 当前事实 |
| --- | --- |
| 产品名称 / ID | `ShadowEncoder` / `com.shadowencoder.app` / Manager Product ID `shadowencoder` |
| 开源协议 | `AGPL-3.0-or-later`（详见 [LICENSE](./LICENSE) 与 [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md)） |
| 最新已打标签版本 | `v2.2.9`（Commit `5196894`，2026-12-03） |
| 包内声明版本 | `2.2.9`（`app/package.json`、`app/src-tauri/tauri.conf.json`、`app/src-tauri/Cargo.toml` 及 3 个 Agent Crate 保持一致） |
| 当前工作区状态 | `338ff12` 之上保留未提交的本地 AI 重构，图片新增独立 CUDA 选项。详见 [PROGRESS.md](./PROGRESS.md) |

---

## 2. 整体架构与核心管线

```mermaid
flowchart LR
  subgraph UI["Frontend (React 18 + MUI 9 + @xyflow/react + Vite 6)"]
    NAV["Left Rail (68px)<br/>12 Tabs in 3 Groups"]
    QUEUE["Shared Media Queue<br/>Tree + Session Groups"]
    WORK["Tool / Preset / Workflow / Upscale Panel"]
    PREV["Preview & Result<br/>VideoPlayer + Logs + Progress"]
  end

  subgraph CORE["Tauri 2 Rust Host (app/src-tauri)"]
    CMD["Tauri Commands & Media Runner<br/>main.rs + workflow_script.rs"]
    MPV["Native libmpv2 Layer<br/>mpv_player / mpv_windows / mpv_gpu"]
    UP["Upscale Bridge<br/>upscale/mod.rs"]
    IPC["Local IPC Server<br/>agent_ipc.rs (Named Pipe / Unix Socket)"]
    SVC["AgentService (agent-core)<br/>SQLite State + 20-step Undo"]
  end

  subgraph EXT["Local Runtimes & Sidecars"]
    FF["FFmpeg 9.x & FFprobe 9.x<br/>(Shared Env > Bundled > PATH)"]
    GS["Gifski 1.34.0<br/>(Statically Linked)"]
    ORT["ONNX Runtime · DirectML / CPU"]
    CUDA["图片和视频独立进程 · Python / CUDA"]
    CLI["shadowencoder-cli<br/>(ExternalBin Sidecar)"]
  end

  UI <-->|invoke / Tauri events| CMD
  PREV <-->|native GPU surface| MPV
  WORK <-->|upscale_*| UP
  UI <-->|agent_request / agent-state-changed| SVC
  CLI <-->|JSON over Named Pipe / Socket| IPC
  IPC --> SVC
  CMD --> FF
  CMD --> GS
  UP --> ORT
  UP -->|RGBA| CUDA
  UP --> FF
```

### 核心数据流与所有权

1. **媒体队列与预设权威状态**：SQLite（`shadowencoder-agent.sqlite3`）由 Rust `shadowencoder-agent-core` 托管为唯一写入者；桌面前端通过 Tauri `agent_request` 读写并订阅 `shadowencoder://agent-state-changed` 事件，`shadowencoder-cli` 则通过本机 IPC 通信（其 `watch` 命令基于 `events.after` 轮询拉取事件）。
2. **音视频执行管线**：Rust 通过 `resolve_media_program` 和 `media_command` 托管 FFmpeg、FFprobe，支持进度事件与 `cancel_ffmpeg` 取消。
3. **预处理与编码分离管线**：DIT 流程中的自定义 JS 脚本运行在无网络、无 Tauri IPC 的 opaque-origin iframe Worker 沙箱内，仅输出 `{ filterComplex, duration }`（末级标签 `[out]`），由原生白名单校验后直接拼入下游转码节点的同一次 FFmpeg 执行，避免生成中间视频。
4. **AI 超分辨率管线** 由 Rust 按媒体类型分派，默认 Real-ESRGAN 2×。图片可选 Kandinsky ImageSR 2.0、SeedVR2 3B、HYPIR，视频可选 FlashVSR+ Turbo、ReCaVSR。`ai/cuda.rs` 管理版本和文件，`ai/hardware.rs` 在下载与运行时检查设备。各模型在独立进程内处理画面，Rust 负责 PP-OCRv3、固定区域与图片 Alpha 保护、NUT 时间戳和 PNG/MKV 安全发布。实测范围见[独立超分](docs/modules/upscale-standalone.md)。

---

## 3. 仓库结构与 Crate 边界

| 路径 | 职责说明 |
| --- | --- |
| `app/src/` | React + TypeScript 前端：主框架 `App.tsx`、12 个工作页组件、统一 UI 控件、预设系统、工作流画布、共享队列与样式令牌 |
| `app/src-tauri/` | Tauri 2 主程序 Crate（`shadowencoder`）：媒体编解码命令、DIT 备份核心、libmpv 播放/GPU 表面、Agent IPC 服务端、超分桥接与自检探针 |
| `app/agent-protocol/` | 共享协议 Crate（`shadowencoder-agent-protocol`）：`PROTOCOL_VERSION = 1`、请求/响应/快照结构、错误码、本机端点命名 |
| `app/agent-core/` | 权威状态服务 Crate（`shadowencoder-agent-core`）：SQLite 持久化、11 类预设/素材/任务 Schema、乐观 revision 锁、20 步冲突感知撤回 |
| `app/agent-cli/` | 独立 CLI Sidecar Crate（`shadowencoder-cli`）：无 GUI/libmpv 链接依赖，内嵌完整 Agent Skill Markdown（`resources/shadowencoder-cli-skill.md`） |
| `app/tests/` | 前端自动化测试套件（当前 25 个 `.test.mjs` 文件，Node 原生 test runner） |
| `app/scripts/` | 构建与打包脚本：`verify-ffmpeg.mjs`、`stage-agent-cli.mjs`、`package-portable.mjs`、`package-manager.mjs`、`portable.nsi` |
| `app/workflow-scripts/` | 内置高级自定义流程脚本参考（如 `4k-three-grid.js`） |
| `scripts/release.ps1` | THE SHADOW 统一双轨发布入口（`standalone` 安装包/便携版 + `manager` Zip64 适配包） |
| `ffmpeg/win/` & `mpv/win/64/` | 本地构建输入目录（不提交二进制到 Git，仅用于本地开发与打包） |
| `docs/` | 专题文档、模块规格、视觉基线、发行说明（`docs/releases/`）与品牌素材 |

---

## 4. 技术栈清单

- **前端**：TypeScript（`package.json` 声明 `^5.5.3`，`package-lock.json` 锁定 `5.9.3`）、React 18.3（声明 `^18.3.1`）、Vite 6.4（声明 `^6.4.3`）、Material UI 9.2（`@mui/material ^9.2.0` + `@emotion/*`）、`@xyflow/react ^12.11.5`、`@tauri-apps/api`（声明 `^2.0.0`，锁定 `2.11.1`）。
- **桌面壳与后端**：Tauri 2（`protocol-asset`、`custom-protocol`）、Rust Edition 2021、`serde` / `serde_json`、`rusqlite` 0.32（bundled SQLite）、`gifski` 1.34.0（含 `gifsicle`）、`libmpv2` 5 + `libmpv2-sys` 4、`md-5` 0.10、`ureq` 2.12、`rfd` 0.15、`windows-sys` 0.59。
- **图片超分可选扩展（Windows）**：通过 `scripts/install-kandinsky.ps1` 创建独立 Python 3.13、PyTorch CUDA BF16 和官方 ImageSR 环境。ONNX 轻量档无需 Python，所有推理均无需 ComfyUI。

---

## 5. 构建、测试与双轨打包命令

### 5.1 日常开发与检查

```powershell
# 启动本地 Tauri 开发环境（自动配置 MSVC、Cargo、FFmpeg、MPV_SOURCE 路径）
app\dev-tauri.bat

# TypeScript 类型检查与前端生产构建
cd app
npx tsc --noEmit
npm run build

# 校验本地 ffmpeg/win 必须为 FFmpeg 9.x
npm run verify:ffmpeg
```

### 5.2 自动化测试矩阵

```powershell
# 1. 前端纯逻辑与契约测试（25 套 .test.mjs）
cd app && npm test

# 2. Rust 全量单元测试（4 个 Crate）
cargo test --manifest-path app/agent-protocol/Cargo.toml
cargo test --manifest-path app/agent-core/Cargo.toml
cargo test --manifest-path app/agent-cli/Cargo.toml
cargo test --manifest-path app/src-tauri/Cargo.toml --bin shadowencoder

# 3. 格式检查
cargo fmt --manifest-path app/src-tauri/Cargo.toml -- --check
```

### 5.3 打包与双轨发布（Standalone + THE SHADOW Manager）

```powershell
# 编译并暂存当前平台 shadowencoder-cli sidecar
cd app && npm run build:cli

# 构建 Windows release 主程序 + NSIS/MSI 安装包（强制验证 FFmpeg 9.x 并启用 custom-protocol）
cd app && npm run package:windows

# 构建单文件便携版（并自动执行 --portable-verify 自检）
cd app && npm run package:portable

# 仅构建 THE SHADOW Manager Zip64 适配包（依赖 shadow-pack.exe，自动执行 --shadow-self-test --json）
cd app && npm run package:manager

# 推荐：统一双轨发布入口（支持 -Target standalone | manager | all，支持 -SkipBuild / -DryRun / -ManagerOutDir）
.\scripts\release.ps1 -Target all
.\scripts\release.ps1 -Target manager -DryRun
```

### 5.4 内置无头探针命令

| 探针命令 | 作用与门禁 |
| --- | --- |
| `ShadowEncoder.exe --shadow-version` | 输出标准 JSON 版本清单（`schemaVersion: 1`, `productId: "shadowencoder"`, `version`） |
| `ShadowEncoder.exe --shadow-self-test --json` | 校验 `custom-protocol`、FFmpeg 9.x、FFprobe 9.x、`shadowencoder-cli.exe` 存在性、`libmpv-2.dll` `LoadLibraryW` 可装载性，以及标准数据目录 `create_dir_all`（未实际写入探测文件），供 Manager 打包前门禁 |
| `ShadowEncoder_<ver>_x64-portable.exe --portable-verify` | 自解压至 NSIS `$PLUGINSDIR\ShadowEncoder` 并依次校验主程序 `--portable-verify-runtime`、`ffmpeg.exe -version`、`ffprobe.exe -version`、`shadowencoder-cli.exe --version` 退出码均为 `0`（脚本本身不校验退出后解压目录残留） |
| `shadowencoder-cli help` / `-h` / `--help` / `--version` | 离线可用，直接输出编译内嵌的完整 Agent Skill Markdown 或版本信息 |

---

## 6. 视觉与交互基线（KFL 规范摘要）

ShadowEncoder 的前端界面已确立成熟、统一的视觉系统，后续所有 UI 修改与新增页面遵循 **Kasidia Frontend Law (KFL)** 的 **Inherit（继承）** 路径，完整契约见 [docs/visual-spec.md](./docs/visual-spec.md)：

- **核心视觉语言**：「黑底（`#0d0b11`）· 低饱和紫（`#6d5da5`）· 零圆角（`--radius: 0` / MUI `borderRadius: 0`）」硬朗桌面工具风格。
- **主题体系**：支持 `dark` / `light` / `system` 配色、高对比度增强（`colorContrast.ts`）与 6 套可切换强调色（默认紫、冷蓝、青绿、松绿、琥珀、玫红），MUI 主题实时镜像 CSS Token。
- **布局与窗口约束**：默认窗口 `1360×820`，最小尺寸 `1200×760`；左侧固定 `68px` 导航轨 + 右侧三栏可拖拽工作区（共享素材列表 | 工具参数与预设 | 预览/结果日志），支持列收缩，列宽仅保留于当前 React 会话态。
- **动效与交互约束**：统一 `140ms cubic-bezier(0.2, 0.7, 0.3, 1)` 过渡；移除全局任务遮罩，任务运行时保持列表滚动、结果查看与停止按钮可用；弹窗激活时通过 `modalLayer` 通知原生播放器隐藏 GPU 表面以防穿透遮挡。

---

## 7. 运行时依赖与工程红线

1. **FFmpeg 版本门禁**：`package:windows`、`package:portable`、`package:manager` 与 `--shadow-self-test` 均强制要求 **FFmpeg 9.x / FFprobe 9.x**（历史发布基线 `9.0-essentials_build-www.gyan.dev`，校验值见 [docs/ffmpeg.md](./docs/ffmpeg.md)；注意当前本机 `ffmpeg/win/` 现状见 [PROGRESS.md](./PROGRESS.md)）。
2. **媒体工具解析优先级（THE SHADOW 共享运行时互操作）**：Windows 下优先读取环境变量 `SHADOW_RUNTIME_FFMPEG` / `SHADOW_RUNTIME_FFPROBE`（绝对路径且存在），其次主程序同目录随包 `ffmpeg.exe` / `ffprobe.exe`，最后回退系统 `PATH`。
3. **数据目录隔离**：当环境变量 `SHADOW_MANAGED_PRODUCT_ID=shadowencoder` 时，使用 THE SHADOW 标准数据目录 `%APPDATA%\THE SHADOW\ShadowEncoder`；独立运行使用 Tauri 默认 `app_data_dir()`。
4. **生产协议强制**：Windows 发布构建必须启用 Cargo `--features custom-protocol`，禁止把开发地址 `http://127.0.0.1:1420` 泄漏至发布包。
5. **Agent 安全红线**：Agent CLI 严禁批量修改、JSON Patch、覆盖已有文件、移动/删除源文件、注入任意 FFmpeg 参数或开放网络端口；针对既有实体的改删操作须携带 `--revision`（`preset create`、`source add`、`task cancel`、`undo` 除外），可逆 Agent 操作记录至最近 20 步撤回栈（`task cancel` 不入撤回栈）。
6. **空预设出厂原则**：Fresh install 状态下所有 11 类预设均为空，CLI 与 GUI 均不得静默注入演示预设。
7. **UI 默认验证原则**：任何影响运行态界面的前端改动，完成后的默认验证必须通过 `app\dev-tauri.bat` 启动真实桌面应用进行冒烟与视觉检查，不能仅以 `tsc` 或单元测试替代（参见 [AGENTS.md](./AGENTS.md)）。
8. **许可证边界**：主程序与静态链接的 Gifski 遵循 `AGPL-3.0-or-later`。模型单独获取并遵循上游许可，详见[独立超分调研](docs/modules/upscale-standalone.md)。

---

## 8. 权威文档导航索引

| 文档 | 用途与定位 |
| --- | --- |
| [PROGRESS.md](./PROGRESS.md) | 当前真实开发进度、版本演进账本、验证基线、工作区未提交改动与 Starcode 下一步优先级 |
| [docs/visual-spec.md](./docs/visual-spec.md) | KFL（Kasidia Frontend Law）视觉与交互基线规格、Token 契约与保留设计决策 |
| [docs/modules/media-pipeline.md](./docs/modules/media-pipeline.md) | 音视频转码、混音、检测、透明通道、截取/截图/序列帧/GIF/WebP 管线与统一输出契约 |
| [docs/modules/queue-presets-dit.md](./docs/modules/queue-presets-dit.md) | 共享素材树/分组批次、11 类预设系统、DIT 备份引擎与节点流程/JS 脚本沙箱规格 |
| [docs/modules/player-preview.md](./docs/modules/player-preview.md) | 原生 libmpv 硬件预览、帧步进、裁剪选区与弹窗层级防遮挡契约 |
| [docs/modules/agent-cli.md](./docs/modules/agent-cli.md) | 本地 Agent CLI、Named Pipe/Unix Socket IPC、SQLite 状态机与 20 步撤回实装规格 |
| [docs/modules/upscale.md](./docs/modules/upscale.md) | Windows 图片与视频本地多倍率超分、独立 CUDA 环境、文字保护与实机回归 |
| [docs/ffmpeg.md](./docs/ffmpeg.md) | FFmpeg 9.0 打包来源、SHA-256 校验值与 FFmpeg DNN 能力边界说明 |
| [docs/agent-cli-design.md](./docs/agent-cli-design.md) | Agent CLI 原始架构设计方案（历史归档与设计依据） |
| [verification.md](./verification.md) | 历次发布与重大功能（v2.2.0 / v2.2.1 / v2.2.7 / v2.2.8）实测证据与手动回归清单 |
| [docs/releases/](./docs/releases/) | `v2.2.0` 至 `v2.2.8` 逐版本发行说明 |
