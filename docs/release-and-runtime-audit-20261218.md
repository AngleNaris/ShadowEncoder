# ShadowEncoder 发布就绪度与 Manager 共享运行时核查记录（2026-12-18）

> 核查方式：WORK 主机（`D:\_3.AI\ShadowEncoder`）只读调研，对照 THE SHADOW Manager `v0.2.6` 实机目录、签名目录 `catalog-v1.json`（`sequence: 34`）、GitHub Releases 与同生态产品（ShadowTick `v1.1.3` / ShadowBuster `v1.6.25` / ShadowStage `v2.2.2` / ShadowVox）。未修改源码或执行发布。

---

## 一、ShadowEncoder 目前是否可以发布更新？

**结论：暂不可直接发布更新。** 核心功能在开发态已大幅演进（独立 ONNX AI 重构、5 款独立 CUDA 超分模型、13 类预设、12 类流程动作、86 条 Agent CLI 命令、超分对照与浅色主题精磨），但当前存在 **6 项硬阻塞/必解项**，需先收口基线与明确 CUDA 模型的交付策略，才可产出双轨更新包。

### 1. 当前版本与四套基线状态对照

| 基线来源 | 当前版本 / Commit | 时间 | 关键事实 |
| --- | --- | --- | --- |
| GitHub Release（独立版） | `v2.2.9` (`5196894`) | 2026-12-03 | 已发 `portable.exe`（92.6 MB）、`setup.exe`（92.7 MB）、`msi`（126.7 MB）、`SHA256SUMS.txt`；**无 Manager ZIP 与 `shadow-release.json`** |
| Manager 稳定目录 & WORK 本机已装 | `2.2.9` (`54f4b3c` 脏构建) | 2026-11-29 | `shadowsreleases/packages-v1/shadowencoder-2.2.9-windows-x64-app.zip`（163.5 MB / 解压 340.3 MB）；早于 12-03 的 `8e5128f`（共享 FFmpeg 解析）与 `5196894`（完整 CLI）；未声明 `runtimeDeps`；已装包 `--shadow-self-test` 6/6 通过 |
| 远端 `origin/main` | `4ca9a0a` | 2026-12-09 | 新增 macOS arm64 移植（14 文件），未合入 WORK 本地 `main` |
| WORK 本地仓库 + 工作区 | `338ff12`（`ahead 9, behind 1`）+ 大量未提交改动 | 2026-12-18 | 12-09~13 已提交 9 笔未推；12-16~18 未提交 55 个跟踪文件改动/删除 + 60+ 未跟踪文件（`ai/` 重构、5 款 CUDA 模型全部接通小样本、13 类预设 / 12 类流程 / 86 命令 CLI、超分对照 UI） |

### 2. 阻塞项与距离可发布的缺口

#### 硬阻塞（必须先解决）

1. **Git 分叉与脏工作区**：本地 `main` 领先 9 笔且落后 `origin/main` 1 笔（`4ca9a0a` 与本地已提交/未提交改动在 `README.md`、`app/agent-core/src/service.rs`、`app/agent-protocol/Cargo.lock`、`app/src-tauri/Cargo.{toml,lock}`、`app/src-tauri/src/main.rs`、`app/src/components/VideoPlayer.tsx`、`app/tests/imageSequence.test.mjs` 存在重叠）；且工作区混有未忽略杂项（`.mancode-history/`、`app/tests/__pycache__/`、`app/src-tauri/src/upscale/__pycache__/`）。Manager 新版发布契约要求干净检出（`buildDirty: false`）。
2. **本机打包输入 FFmpeg 不满足 9.x 门禁**：`ffmpeg/win/ffmpeg.exe` 当前为 `8.1-essentials_build-www.gyan.dev`，无法通过 `app/scripts/verify-ffmpeg.mjs`、`package:windows`、`package:portable`、`package:manager` 与 `--shadow-self-test` 的 FFmpeg 9.x 硬门禁（需替换为与 `docs/ffmpeg.md` 一致的 9.0 二进制，WORK 上 Manager 已装 `2.2.9` 包内即有一份校验匹配的 9.0）。
3. **版本号未递增与文档漂移**：`app/package.json`、`tauri.conf.json`、`src-tauri/Cargo.toml` 及 3 个 `agent-*` crate 仍全部为 `2.2.9`（尚未定版如 `2.3.0`）；`README.md` 下载链接仍写 `2.2.8`；`docs/releases/v2.2.9.md` 缺失；`PROGRESS.md` 与 `docs/modules/upscale.md` 仍有旧表述（称超分未接入预设/流程/CLI，与 12-18 实际代码矛盾）。
4. **Release 产物未构建且 Manager 打包脚本未对齐最新契约**：
   - `app/src-tauri/target/release/shadowencoder.exe` 当前不存在。
   - `scripts/release.ps1` 与 `app/scripts/package-manager.mjs` 默认仅从 `../shadowstarter/...` 和 `C:\_MY_WORK\shadowstarter\...` 找 `shadow-pack.exe`，未覆盖 WORK 实际位置 `%LOCALAPPDATA%\THE SHADOW Manager\shadow-pack.exe`（发布需显式传 `-ShadowPackExe` 或补全查找路径）。
   - `app/scripts/package-manager.mjs` 尚未生成 `shadow-release.json`（ShadowTick `v1.1.3`、ShadowBuster `v1.6.25` 均已通过该清单对接 `shadowsreleases` 中央目录与自动更新）。
5. **5 款可选 CUDA 超分模型的用户侧安装断点（需拍板取舍）**：
   - 当前 UI（`ModelManager.tsx`、`UpscaleTab.tsx`）已直接展示 Kandinsky / SeedVR2 / HYPIR / FlashVSR+ / ReCaVSR 的下载与选择入口，但应用内**只能下权重（总计 ~37.6 GB），不能装 Python 3.13 + PyTorch 2.11+cu128 运行环境**；`scripts/install-kandinsky.ps1` 与 `scripts/install-upscale.ps1` 面向源码版且依赖 `uv`，未打入安装包。若直接放量，终端用户下完数 GB 权重后会卡在“请按超分说明安装运行环境”。
   - **可选方案**：
     - **A（快发版）**：本次发布（如 `v2.3.0`）对默认用户仅开放免 Python 的 ONNX 能力（Real-ESRGAN 2× / PP-OCRv3 / 抠图）+ 13 类预设 / 12 类流程 / 86 命令 CLI / 超分对照 UI，将 5 款 CUDA 模型置为显式实验开关或延后至环境分发就绪再公开。
     - **B（完整版）**：补齐应用内环境安装或配合 Manager 共享运行时分发后再发版。
6. **Release 实机与边界回归缺口**：
   - 12-16~18 验收多为 debug / 无头模拟与小样本（384² 图 / 31 帧 128² 视频），尚未对干净 release 包执行 `--portable-verify`、`--shadow-self-test --json`、干净目录全量模型下载、低显存（8 GB）实机禁用检查、4K / 长片 / 变帧率回归及合入 `4ca9a0a` 后的跨平台编译核对。
   - 安装包仍无 Windows Authenticode 签名（沿用历史 `SHA256SUMS.txt`；Manager 侧具备 Ed25519 目录签名与归档 SHA-256 校验）。

---

## 二、是否可以使用 THE SHADOW Manager 提供的共享运行时环境？

**结论：可以分阶段接入，但并非全部运行时都“即插即用”。**
- **FFmpeg 9.x**：运行期已接入，Manager 侧拆包减重具备高可行性与直接收益（但有前置依赖，不能先删兜底包）。
- **ONNX Runtime + DirectML**：当前存在 **ABI 版本硬冲突**（ShadowEncoder 要求 ORT 1.24 / `api-24`，Manager 定义为 `1.20.1`），需双方对齐版本后再接。
- **5 款 CUDA 超分 Python/PyTorch 环境**：当前与 Manager 的 `gpu-pytorch`（Python 3.12 + Torch 2.7.1）**不兼容**，但磁盘冗余极高（WORK 上 5 个 venv 共占 **22.8 GB**），**最值得通过“共享 PyTorch 底座 + 每模型轻量叠层”改造**，既能省 ~17 GB 磁盘，也是打通 Manager 托管分发的关键前提。
- **其余组件**（`libmpv-2.dll`、Gifski、SQLite、`shadowencoder-cli`）应继续自包含；ShadowEncoder 运行期**不依赖 Node 或 WASM**（流程 JS 沙箱跑在 WebView2 iframe Worker 内）。

### 1. THE SHADOW Manager v0.2.6 共享运行时现状（实测）

- **机制**：中央注册表位于 `%LOCALAPPDATA%\THE SHADOW\Library\runtimes\registry.json`，Manager 启动托管应用时注入 `SHADOW_RUNTIMES_MANIFEST`、`SHADOW_RUNTIMES_ROOT` 与各就绪运行时的 `envExports`；产品在 `catalog-v1.json` 声明 `runtimeDeps` 并采用模块化 `packages`（`integrationMode: "modular"`）时，Manager 可按本机共享运行时就绪状态跳过冗余子包（WORK 上 `ShadowTick v1.1.3` 已实证：因共享 `ffmpeg` 就绪，更新时自动跳过了 48.9 MB 的 `ffmpeg` 子包）。
- **内置三类运行时及现实约束**：

| Manager Runtime ID | 定义版本 | 导出环境变量 | WORK 当前实机状态 | 目录托管包 (`catalogAvailable`) |
| --- | --- | --- | --- | --- |
| `ffmpeg` | `9.0.0` | `SHADOW_RUNTIME_FFMPEG`、`SHADOW_RUNTIME_FFPROBE`、`SHADOW_RUNTIME_FFMPEG_DIR` | `ready`（**本地绑定到 ShadowEncoder 2.2.9 自身包内**） | `false`（`catalog-v1.json` 尚无 `runtimes` 字段） |
| `gpu-pytorch` | `2.7.1` | `SHADOW_RUNTIME_GPU_PYTHON`、`SHADOW_RUNTIME_GPU_ROOT` | `ready`（本地绑定到 ShadowBuster 的 `Py 3.12.11 + Torch 2.7.1+cu128`） | `false` |
| `onnx-dml` | `1.20.1` | `SHADOW_RUNTIME_ONNX_DLL`、`SHADOW_RUNTIME_ONNX_PYTHON`、`SHADOW_RUNTIME_ONNX_ROOT` | `not ready`（`activeSource: "none"`；`consumers` 已含 `shadowencoder`） | `false` |

> **关键现实约束**：截至 `catalog-v1.json` `sequence: 34`，Manager 尚无在线托管的独立共享运行时下载包，当前靠“复用本地已有运行时绑定”工作；且 WORK 的共享 `ffmpeg` 正是指向 ShadowEncoder 2.2.9 的包内目录。

### 2. ShadowEncoder 逐项依赖适配评估

| 依赖 / 运行时 | 现状与体量 | 能否用 Manager 共享运行时 | 收益 | 改造点与风险 |
| --- | --- | --- | --- | --- |
| **FFmpeg 9.x / FFprobe 9.x** | 随包 205 MB 未压（占 Manager 解压体积 60%）。运行期 `main.rs` 已优先解析 `SHADOW_RUNTIME_FFMPEG/FFPROBE`（要求 major ≥ 8），`ai/media.rs` 复用该解析。 | **可用（短期补对齐，中期拆子包）** | 与 ShadowStage / Tick / Buster / Vox 共享；拆成独立 `ffmpeg` 子包后，`app` 常规更新包解压体积可从 ~340 MB 降至 ~135 MB | 1) `catalog` 补写 `runtimeDeps: [{ runtimeId: "ffmpeg", required: false }]`；2) `main.rs` 的 `--shadow-self-test` 须改用优先检测 `SHADOW_RUNTIME_FFMPEG/FFPROBE`（再回退同目录），否则无随包 exe 时自检必挂；3) **红线**：在 Manager 上架独立托管 `ffmpeg` 包前，绝不能直接移除 `ffmpeg` 兜底子包（可仿 ShadowTick 拆独立 `ffmpeg` 子包，避免 WORK 的本地绑定因升级 2.2.9 而悬空）。 |
| **ONNX Runtime + DirectML**（Real-ESRGAN / PP-OCRv3 / RVM / BEN2 / BiRefNet） | `Cargo.toml` 锁 `ort = "=2.0.0-rc.12"` + `api-24`；按需从 NuGet 拉取 ORT DirectML `1.24.3` + DirectML `1.15.4`（落盘仅 34.2 MB）。`ai/runtime.rs` 未读 `SHADOW_RUNTIME_ONNX_DLL`。 | **当前不兼容，升级对齐后可用** | 避免与 ShadowVox / ShadowTick 重复部署 ORT DLL；减少用户首次在模型管理页下载 205 MB NuGet 包 | **硬阻断**：`ort` `api-24` 强要求 ORT ≥ 1.24，直接加载 Manager 定义的 `1.20.1` 会报 C API 初始化失败。<br>**建议**：短期保持自管双槽安装；待 Manager 将 `onnx-dml` 升级至 ORT `1.24.3` + DirectML `1.15.4` 并上架托管包后，在 `ai/runtime.rs` 接入 `SHADOW_RUNTIME_ONNX_DLL`（置于 `SHADOW_MATTING_ORT_DLL` 之后、自管目录之前，并在 `init()` 失败时安全回退自管槽，同时配套加载同目录 `DirectML.dll`）。 |
| **5 款 CUDA 超分 Python/PyTorch 环境** | WORK 上 5 个独立 `Python 3.13 + Torch 2.11.0+cu128` venv 合计 **22.8 GB**（每份 ~4.5 GB），但上层 `diffusers`（0.43 / 0.37 / 0.32）与 `transformers`（5.24 / 4.56 / 4.49）互斥，ReCaVSR 另需 `triton-windows 3.6`。`ai/cuda.rs` 硬编码 `%LOCALAPPDATA%\com.shadowencoder.app\<id>-runtime-313`。 | **不能直连现有 `gpu-pytorch 2.7.1`；强烈建议做“底座共享 + 轻量叠层”** | 5 份重复的 `torch 2.11+cu128`（各 ~4 GB）合并为 1 份底座 + 5 个轻量叠层，**磁盘可从 22.8 GB 压至 ~5.5 GB（省 ~17 GB）**；并为 Manager 托管安装打通路径 | **现状冲突**：Py 3.12 + Torch 2.7.1 无法跑 ReCaVSR（要求 Torch ≥ 2.10 / Triton 3.6）与 Kandinsky（新 Diffusers/Transformers）。<br>**改造点**：利用现有 `python -I -S` 机制，将加载路径改为 `sys.path[:0] = [source, model_overlay, shared_torch_base]`；若 Manager 后续引入版本化/新一代共享底座（如 `gpu-pytorch-313-cu128` 或升代 `gpu-pytorch`），ShadowEncoder 读取 `SHADOW_RUNTIME_GPU_PYTHON` / `SHADOW_RUNTIME_GPU_ROOT` 并在探测到 Python 3.13 + Torch ≥ 2.11 + CUDA 12.8 时直接复用为底座层，仅需极小 overlay。 |
| **libmpv / Gifski / SQLite / CLI / JS 沙箱** | `libmpv-2.dll` 117.5 MB；Gifski 与 SQLite 静态编译；CLI 0.5 MB；JS 跑 WebView2 iframe Worker（无 Node/WASM 运行时）。 | **无需/不可共享，保持自包含** | 保持低耦合与协议一致性 | `libmpv` 与 `libmpv2-sys` ABI 强绑定，CLI 与主程序 IPC 协议版本强绑定，继续留置 `app` 主包。 |
| **AI 模型权重（~37.7 GB）** | ONNX 3 个 80.6 MB + CUDA 5 套 37.6 GB，存 `matting-models`（支持切目录，固定 commit + SHA-256 校验）。 | **保持应用按需下载** | 防止安装包与 Manager 包膨胀 | 后续若与 ShadowStage 共用同类超分权重，可在 Manager 约定可选环境变量（如 `SHADOW_SHARED_MODELS_DIR`）作为次级检索目录。 |

---

## 三、下一步优先级建议

1. **P0（先定版并疏通发布硬阻塞）**：
   - 拍板本次更新定位（建议先走 **方案 A**：发 `v2.3.0`，默认开放 ONNX 超分/抠图 + 13 类预设 / 12 类流程 / 86 命令 CLI / 超分对照 UI，将 5 款需手工脚本配环境的 CUDA 模型收进实验开关或显式标注需外部环境）。
   - 合并 `origin/main` 的 `4ca9a0a`（解决 7–8 个重叠文件冲突）、清理 `.mancode-history/` 与 `__pycache__`、规范提交 12-16~18 工作区改动。
   - 替换本地 `ffmpeg/win/` 为 FFmpeg 9.0 二进制并跑通 `npm run verify:ffmpeg`。
   - 同步 6 处版本号、补齐 `docs/releases/v2.2.9.md` 与新版本说明、更新 `README.md` / `PROGRESS.md` / `docs/modules/upscale.md`。
2. **P0.5（补齐 Manager 发布与 FFmpeg 共享互操作）**：
   - 修正 `scripts/release.ps1` 与 `package-manager.mjs`（增加 `%LOCALAPPDATA%\THE SHADOW Manager\shadow-pack.exe` 自动探测 + 产出 `shadow-release.json`）。
   - 调整 `--shadow-self-test` 支持优先检查 `SHADOW_RUNTIME_FFMPEG/FFPROBE`；在 `shadowsreleases` 目录中为 `shadowencoder` 补充 `runtimeDeps: [ffmpeg]`，评估仿 ShadowTick 拆出独立 `ffmpeg` 子包以降低后续更新下载体积。
   - 在干净 release 产物上执行 `--portable-verify`、`--shadow-self-test --json` 与核心媒体/AI 冒烟后，同步推送独立 Release 与 `shadowsreleases` 目录更新。
3. **P1（共享 AI 运行时与 CUDA 模型公开发放准备）**：
   - 推动 ShadowEncoder 5 款 CUDA 环境改为 **1 份共享 Py3.13 + Torch 2.11+cu128 底座 + 5 个轻量叠层**（先落省 17 GB 磁盘），并与 Manager 侧对齐是否引入托管 `ffmpeg`、`onnx-dml`（升至 ORT 1.24.3 + DirectML 1.15.4）及新版 `gpu-pytorch` 共享运行时包，之后在 `ai/runtime.rs` 与 `ai/cuda.rs` 接入环境变量与安全回退。
