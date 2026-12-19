# ShadowEncoder 进度

## v2.3.0 · 2026-12-19

- Windows x64 仅为 THE SHADOW Manager 发布。共享 FFmpeg 9.0.0 与可选 ONNX DirectML 1.24.3 已分别进入正式签名目录 35、36。
- 已合入 macOS ARM64 源码。13 类预设与 12 类流程动作共用 Agent 服务，自动合并旧预设。超分与抠图已接入预设、流程和 CLI。
- CUDA 五模型仅保留源码实验。后续需分别验证共享 Torch 底座、模型依赖与低显存设备。未验证 macOS 实机和长片。
- 安装、升级与备份见 [2.3.0 发行说明](docs/releases/v2.3.0.md)。以下为旧版历史记录，旧分发方式已停止。

## 2. 版本演进里程碑（严格基于 Git 历史与发行记录）

| 版本 | 对应提交 | 核心交付内容 |
| --- | --- | --- |
| **v2.2.0** | `8c6d9a0` / `dd608e3` | 合并 `video_check` 与 `AlphaVideoTool` 为统一 Tauri+React 应用并移除旧 Python 应用；内置静态 Gifski 1.34.0 RGBA 管线；引入 DIT 多目标 MD5 备份与流程；落地单文件便携版与 Agent CLI（20 步撤回）；修复 FFmpeg 控制台弹窗与生产 `custom-protocol` 特性。 |
| **v2.2.1** | `1e2e831` | 新增序列帧导出（JPEG/PNG/WebP/TIFF/BMP）；截图支持多格式与质量控制；新增系统/深色/浅色主题、高对比度与 6 档强调色；新增 GitHub Release 更新检查；转码默认移除 `_se` 后缀（发行说明记录为避让逻辑，当前源码仅在显式 `uniqueName: true` 时启用编号避让，详见 `media-pipeline.md`）。 |
| **v2.2.2** | `44da84f` | 修复预设列表拖拽排序持久化、媒体检测编码格式误判（H.264/HEVC/AV1）及原生播放器左边框 1px 溢出。 |
| **v2.2.3** | `c144bd0` | 修复 Windows 资源管理器拖入文件/目录与左侧导航轨滚动条错位。 |
| **v2.2.4** | `406ed5c` | 修复 WebView2 拦截 HTML5 下载问题，导出预设改用原生保存对话框。 |
| **v2.2.5** | `687c444` | 界面版本号改为运行时读取真实版本；修复导航项高亮未紧贴左右边缘的问题。 |
| **v2.2.6** | `4c8f067` | 转码新增纯音频输出格式；流程系统升级为 `@xyflow/react` 节点连线画布（类型化端口/分支/节点内编辑）；CLI 新增流程节点与连线命令；强制打包前校验 FFmpeg 9.x。 |
| **v2.2.7** | `5a5a12d` | 统一界面/流程/CLI 输出命名（保留文件名点号）；新增高级自定义 JS 脚本节点（预处理与编码分离）与输出设置覆盖节点；支持素材拖入独立输入节点（Pointer Events）；新增 `4k-three-grid.js` 示例与 `workflow validate`。 |
| **v2.2.8** | `54f4b3c` | 脚本节点新增「合并输入 / 分别处理」双模式与未引用输入黄色预警；新增会话态素材分组与批次执行；重构列表整行拖拽排序；优化素材选择弹窗（三态全选、Shift 区间选、框选）。 |
| **v2.2.9** | `5196894` | 接入 THE SHADOW Manager 双轨发布体系（`package-manager.mjs` Zip64、`scripts/release.ps1`、`--shadow-self-test`、`SHADOW_MANAGED_PRODUCT_ID` 数据目录、`SHADOW_RUNTIME_FFMPEG/FFPROBE` 共享运行时）；Agent CLI 补齐全部 11 类任务（含截图/GIF/WebP/序列帧/截取）并支持离线 `-h`/`--help`。 |

---

## 4. 历史工作区变更盘点（2026-12-08，已被本地推理改造取代）

以下记录保留当时的实现背景。当前使用方式见[模块文档](docs/modules/upscale.md)。

| 文件 / 目录 | 变更类型 | 实际内容 |
| --- | --- | --- |
| `app/src-tauri/src/upscale/` | 新增目录 | `mod.rs`（4 个 Tauri 命令 + 互斥取消锁）、`worker.py`（ComfyUI/CUDA/PyAV/OpenCV worker）、`models.json`（固定 commit + SHA-256 清单）、`graphs.json`（HYPIR/SeedVR2/ReCaVSR 节点图） |
| `app/src/components/UpscaleTab.tsx` | 新增文件 | 「批量 → 超分」工作页（GPU/ComfyUI 扫描、图片/视频双模型选择、一键下载、自动+手绘文字保护区、图片/视频预览、共享队列与输出设置） |
| `app/src/lib/upscale.ts` | 新增文件 | 超分 Tauri 命令封装、模型筛选/默认选择与文字保护归一化矩形纯函数 |
| `app/src-tauri/src/main.rs` | 修改 | 引入 `mod upscale;` 并注册 `upscale_status`、`upscale_download`、`upscale_run`、`upscale_cancel` |
| `app/src/App.tsx` | 修改 | 导航组「批量」新增 `upscale` 项（`acceptsFile: isVisualMediaPath`） |
| `app/src/lib/mediaExtensions.ts` | 修改 | 新增 `IMAGE_EXTENSIONS`、`isImagePath`、`isVisualMediaPath`，使图片与视频统一进入视觉媒体筛选 |
| `app/src/components/icons.tsx` / `tabs.tsx` / `ui.tsx` | 修改 | 新增 `IconUpscale` 图标与超分页所需的公共工作区/控件适配 |
| `app/src/styles/theme.css` | 修改 | 新增超分工作页、模型状态条与预览文字框样式（+168 行） |
| `README.md` | 修改 | 新增「Windows 图片与视频超分」说明章节与三款模型表格 |
| `app/src-tauri/Cargo.toml` | 仅换行符差异 | LF/CRLF 提示，无实质依赖变更 |

---

## 5. 验证基线记录（实测 vs 未测边界）

> 严格区分**已记录的实测证据**与**尚未执行的验证项**，绝不将历史通过结果冒充当前工作区已验证。

### 5.1 历史已通过的验证基线（来自 [verification.md](./verification.md)）

- **前端单测体系**：当前 `app/tests/` 共包含 **25 个测试文件**（覆盖转码参数、输出尺寸、帧步进、素材树/排序/拖拽、分组批次、媒体选择弹窗、预设存储与 UI 规则、任务状态、流程编排与脚本沙箱、Agent CLI 集成、主题对比度、FFmpeg 校验）。
  - 最近完整记录（v2.2.7 阶段）：前端 107 项、CLI 8 项、Agent 核心 18 项、协议 3 项、Tauri 原生 42 项通过（1 项 `libmpv` 独立冒烟按环境忽略）。
  - v2.2.8 阶段增量验证：前端相关 15 项、Agent 核心 24 项及 `tsc --noEmit` 通过。
- **真实 GUI 与媒体证据**：
  - 预处理与编码分离、4K 三格拼接（`3840×2160` H.264 2-pass）、中心像素色值检验、Pointer Events 素材拖入画布均已在真实 Tauri 窗口验证通过。
  - Windows 便携版 `--portable-verify`（v2.2.0 / v2.2.1 / v2.2.7）与 Manager 打包前 `--shadow-self-test --json`（v2.2.9 实装）机制已就绪。

### 5.2 本轮实测验证记录（2026-12-08 夜间 KFL 2.0.0 前端精磨）

- **前端自动化单测（`cd app && npm test`）**：**26 个测试文件 / 125 项全部通过（0 失败 / 0 跳过）**；新增 `app/tests/upscale.test.mjs` 覆盖 `filterUpscaleModelsByKind`、`resolveUpscaleModelSelection`、`normalizeTextRect`、浏览器回退提示及 KFL 2.0.0 回归契约；修复 `workflowScriptPlan.test.mjs` CRLF 换行解析与 `imageSequence.test.mjs` 过时正则，同步更新 `taskUiState.test.mjs` 零焦点外框契约。
- **前端类型检查与生产构建（`cd app && npm run build`，即 `tsc && vite build`）**：通过（690 modules，`1.56s`，零 TypeScript 错误；单 chunk > 500 kB 提示仍属既有 P2 优化项）。
- **宿主 KFL 2.0.0 Manifest 审计（Report v2，`--geometry square`）**：实跑宿主 KFL `audit.mjs` 覆盖 **11 个核心交互状态**（编码页 1360×820 & 1200×760、预设管理弹窗 + `⋯` 溢出菜单上翻、超分页暗/亮主题、DIT 备份多目标行 hover/focus-within 显隐、DIT 流程节点画布、GIF 播放器播控层级、应用设置深浅主题切换、素材选择弹窗 Portal 渲染、应用更新弹窗 `v2.2.9`），**11/11 状态全部 `exitCode = 0`**，`overflow-occlusion`、`action-hierarchy`（`MIN-7`）、`surface`（`RAD-4`）、`focus`（`INT-2` 零 `outline`/零 `box-shadow`）四项探针均 0 违规；高清实拍验收图已落盘至 `docs/review-shots/r-overnight-ui/`（`01`–`11` 共 11 张）并完成逐像素核验。
- **KFL `grid/audit.mjs` 适用性**：按 `docs/visual-spec.md` 继承基线，ShadowEncoder 采用自有 Flex/Grid 三栏工作区而非 KFL `grid/generate.mjs` 网格清单，故 `grid/audit.mjs` 标记为不适用（N/A）。
- **实测边界说明**：本次浏览器运行态在 Vite 开发服务下验证 WebView/DOM 全工作流；真实 Windows Tauri 桌面宿主下的 `libmpv` 原生 GPU 表面、ComfyUI 模型下载/推理与 `cargo test`（4 个 Crate）尚未在本轮前端夜间切片中重跑，仍保留于下方缺口清单。

### 5.3 后端接棒实测（2026-12-08）

Starcode 0.6.11 状态为 ready，分页面核对到 7 份文档、32 个章节。以下为 Windows 本机四个独立 Rust 清单的结果。测试与调试构建均使用锁定依赖。

| crate | fmt --check | clippy --all-targets | cargo test | cargo build |
| --- | --- | --- | --- | --- |
| agent-protocol | 通过 | 通过，1 条提示 | 3 通过 | 通过 |
| agent-core | 通过 | 通过，5 条提示 | 24 通过 | 通过 |
| agent-cli | 通过 | 通过，1 条提示 | 8 通过 | 通过 |
| src-tauri | 通过 | 通过，26 条提示 | 44 通过，1 项默认忽略 | 通过 |

- 常规 Rust 测试共 79 项通过。另以合成 H.264 样片单独运行默认忽略的 libmpv 解码、取帧、控制与停止测试，1 项通过。实际覆盖 80 项，0 失败。CLI 离线帮助可启动。FFmpeg 缩放样片后，ffprobe 实读 H.264、48×32、25 帧。
- 协议 crate 的独立锁文件包版本已对齐清单的 2.2.9。三处 crate 的既有格式差异经 rustfmt 整理。Clippy 的持续读取错误循环提示已处理；表内保留的是样式、类型复杂度、枚举尺寸及参数数量等提示，未设为编译错误。
- 媒体进度解析修复了负时间戳符号及传统统计行的帧率读取，并允许带时间的 frame 行进入解析；新增 2 项 Rust 回归。读取 stderr 时容忍非 UTF-8 字节，遇到底层读取错误结束读取。
- 超分 Worker 在模型校验结束、临时文件改名前再检查一次取消标记。新增 Python 回归模拟最后一块写完时取消，确认成品与部分下载均未留下，1 项通过。该测试独立于上表的 Rust 计数。

### 5.4 2026-12-08 当时的验证缺口（历史）

1. **真机端到端回归待补齐**：真实 Windows Tauri 窗口下的 libmpv 原生 GPU 表面与 ComfyUI 三款模型的真实推理仍待验证。
2. **本机 `ffmpeg/win/` 当前为 8.1 构建（不满足 9.x 打包门禁）**：实测本机当前 `ffmpeg/win/ffmpeg.exe` 与 `ffprobe.exe` 为 `8.1-essentials_build-www.gyan.dev`（`ffmpeg.exe` SHA-256 `1A65D5B0B10D8D9A81D2824A3538046A40ED3607C906B335A166ADD87613F705`、`ffprobe.exe` SHA-256 `54B944D6095C4588D7548424D7ACD5118390A9D4F01B1C92F841547FC9A7429C`），无法通过 `app/scripts/verify-ffmpeg.mjs` 的 FFmpeg 9.x 门禁；执行任何 Windows 打包或发布前需先替换为 [docs/ffmpeg.md](./docs/ffmpeg.md) 记录的 FFmpeg 9.x 二进制。
3. **超分 Worker 后处理覆盖待补**：已覆盖下载末尾取消，图片透明通道、文字保护与视频音轨封装仍待专项验证。
4. **Manager 双轨分发与 v2.2.9 验收凭据缺失**：`verification.md` 尚未补充 v2.2.9（Manager Zip64 包、共享 FFmpeg 环境变量解析与 11 类 Agent CLI 任务）的完整验收记录，且公开 Release 当前仅含独立版、无 Manager ZIP。
5. **libmpv 真机冒烟仍为条件忽略**：离线单测依赖 `SHADOWENCODER_MPV_SMOKE_FILE`，debug 启动 GPU 表面冒烟依赖 `SHADOWENCODER_MPV_GPU_SMOKE_FILE`。
6. **代码安装包签名未接入**：Windows NSIS/MSI/便携版目前均未签名（已于 README 与发行说明标注 SmartScreen 提示与 `SHA256SUMS.txt` 校验要求）。

---

### 5.5 2026-12-17 独立超分首期验收

- 原生 Real-ESRGAN / PP-OCRv3 保留。Kandinsky ImageSR 2.0 新增独立 Python 3.13、CUDA BF16 后端，五文件按固定提交与 SHA-256 校验，无 ComfyUI 服务或节点依赖。
- TypeScript、Vite 构建、Rust 桌面主程序 63 项常规测试通过。另跑三份 ImageSR 配置下载测试。大权重复用本机副本并验证，未重下整包。
- GPU 实测 384² 透明图输出 768²，ImageSR 峰值 10,314 MiB。Real-ESRGAN 八帧视频尺寸、帧数、PTS、AAC 包哈希通过。见[实拍](docs/review-shots/standalone-20261217/)和[方案](docs/modules/upscale-standalone.md)。

### 5.6 2026-12-17 五款独立模型与硬件检查

- 模型管理与超分页共享硬件检查结果。下载与补全前由 Rust 复查显卡、驱动、内存与磁盘，启动前按同一张卡检查可用显存。校验和删除始终可用。
- [实拍与模拟示例](docs/review-shots/standalone-five-20261217/)覆盖全部模型、分类选择及下载取消。8 GB 阻止下载的两张图使用测试数据。桌面全部交互状态尚未完成 KFL 实机验收。
- RTX 5060 Ti 16 GB 原生 Windows 五款小样本均通过。三款图片检查透明度与保护区。两款视频检查 31 帧、PTS 及逐包 AAC 哈希。SeedVR2 和 FlashVSR+ 另验启动后取消。Real-ESRGAN 图片和八帧视频回归通过。
- TypeScript、Vite、Rust 桌面调试构建通过。前端 138 项，Rust 桌面 65 项通过，9 项默认忽略。另跑模型配置联网测试和本机状态检测。Vite 仍提示部分资源超过 500 kB。
- 运行环境与逐款实测见[独立超分验收记录](docs/modules/upscale-standalone.md)。
