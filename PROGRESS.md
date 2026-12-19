# ShadowEncoder 当前进度与验证基线账本

> 更新时间 2026-12-17
> 当前代码基线 `338ff12`，保留工作区本地 AI 改造。下文 12 月 8 日的测试和变更清单为历史记录。
> 用途：为 **Starcode** 正式接入提供严格基于代码与真实测试记录的项目状态交接账本。

---

## 1. 当前版本与工作区状态总览

| 状态分类 | 版本 / 标识 | 事实摘要 |
| --- | --- | --- |
| **已发布 / 已打标签主线** | `v2.2.9` (`5196894`) | 完成 THE SHADOW Manager 双轨打包（`scripts/release.ps1` + `package-manager.mjs`）、无头自检探针（`--shadow-self-test`）、共享 FFmpeg/FFprobe 运行时优先解析、离线 CLI help 参数支持，以及 Agent CLI 全 11 类功能与运行态集成。 |
| **工作区未提交改动** | 基于 `338ff12` | 本地 Real-ESRGAN 2× 支持图片和视频，三款图片和两款视频模型提供独立 CUDA 选项，PP-OCRv3 和固定区域保护共用。并完成一轮基于 KFL 2.0.0 的全界面端到端精磨（零 `outline`/`box-shadow` 焦点外框、`MIN-7` 预设溢出菜单与重复行 hover/focus-within 浮现、弹窗 `role="dialog"` + `Escape` + 焦点恢复 + Portal 隔离、12 项导航轨防遮挡、直角图标收口与浏览器预览错误文案规范化）。 |
| **待补齐发布文档** | `v2.2.9` 发行说明 | `docs/releases/` 目前更新至 `v2.2.8.md`，`v2.2.9.md` 尚未落盘；`README.md` 顶部下载链接仍为 `2.2.8`（`app/src/App.tsx` 浏览器模式回退版本号已同步修正为 `2.2.9`）。 |

---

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

## 3. 核心模块完成度矩阵

| 模块 | 导航入口 / 归属 | 当前状态 | 关键证据与现状 |
| --- | --- | --- | --- |
| **批量转码** | `批量 → 转码` (`encode`) | **已完成并发布** | 支持 H.264/H.265/AV1/VP8/VP9/ProRes/DNxHR/纯音频、CRF/码率/目标体积/2-pass、统一输出命名（保护源文件不覆盖；`uniqueName: true` 时编号避让，普通 GUI 转码向 FFmpeg 传 `-y` 可能覆盖既有同名成品）；已接入预设、流程与 Agent CLI。 |
| **音频混音** | `批量 → 混音` (`mix`) | **已完成并发布** | EBU R128 响度标准化 + 动态压缩；已接入预设、流程与 Agent CLI。 |
| **媒体检测** | `批量 → 检测` (`check`) | **已完成并发布** | 分辨率/帧率容差/编码格式对照/中间黑帧检测/递归扫描；已接入预设、流程与 Agent CLI。 |
| **透明通道** | `工具 → 透明通道` (`alpha`) | **已完成并发布** | 上半 RGB + 下半 Alpha → ProRes 4444，支持原帧率/自定义帧率；已接入预设与 Agent CLI。 |
| **截图 / 序列帧 / 截取 / GIF / WebP** | `工具 → 截图..WebP` | **已完成并发布** | 共用裁剪框与区间选择；Gifski 1.34.0 RGBA 三档压缩 + FFmpeg 回退；v2.2.9 已全部接入 Agent CLI 任务执行。 |
| **共享素材树与分组批次** | 左侧主栏 (`FileListContext`) | **已完成并发布** | 目录树懒加载、原生拖入、Pointer Events 拖拽排序/拖入画布、会话态分组按序独立批次执行。 |
| **11 类统一预设系统** | 全页嵌入 (`presetSystem.tsx`) | **已完成并发布** | SQLite 唯一状态源、revision 乐观锁、拖拽排序、原生 JSON 导入导出、fresh install 空预设。 |
| **DIT 备份与流程画布** | `DIT → 备份 / 流程` | **已完成并发布** | 多目标 MD5 备份、卷监听自动触发、9 类节点连线画布、JS 预处理脚本沙箱（`merge`/`separate`）、输出设置覆盖节点。 |
| **原生 libmpv 预览** | 右栏 (`VideoPlayer.tsx` + `mpv_*`) | **已完成并发布** | Windows/Linux 原生 GPU 渲染表面、逐帧步进、选区叠加层、弹窗层级隐藏防穿透。 |
| **Agent CLI 协作层** | `app/agent-*` + `agent_ipc.rs` | **已完成并发布** | `PROTOCOL_VERSION = 1`、Named Pipe/Unix Socket 当前用户 ACL、11 类任务支持、20 步冲突感知撤回、内嵌 Skill v2。 |
| **独立版 `v2.2.9` 发布** | `v2.2.9` (`5196894`) | **已公开 Release 发布** | 独立安装包/便携版轨迹已完成打标签与发布；集成共享 FFmpeg/FFprobe 运行时优先解析、离线 CLI help 参数与全 11 类 Agent CLI 任务。 |
| **THE SHADOW Manager 双轨打包** | `scripts/release.ps1` + `app/scripts/package-manager.mjs` | **脚本已入库，分发/验收凭据待补** | Zip64 打包脚本、双轨发布入口与 `--shadow-self-test` 探针已入库，但公开 Release 暂无 Manager ZIP 产物，Manager 侧分发与验收凭据仍待补齐。 |
| **Windows 本地 2× 超分** | `超分` 与 `模型管理` | **桌面开发版已验证** | 默认 Real-ESRGAN。图片可选 Kandinsky、SeedVR2、HYPIR，视频可选 FlashVSR+、ReCaVSR。尚未发布，未接入预设、工作流或 CLI。 |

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

## 6. 下一步优先级

### P0 — 收口当前工作区与版本基线一致性
1. **超分辨率模块验收与收口**：
   - 补测干净环境完整下载、运行中取消、较大图和低显存失败路径。
   - 补测长视频、4K、切镜和变帧率，在其他显卡上复核门槛。
2. **修复小范围版本漂移**：
   - 补齐 `docs/releases/v2.2.9.md`；同步 `README.md` 顶部发布版本链接与 `app/src/App.tsx` 中 `FALLBACK_APP_VERSION`（当前仍显示 `2.2.8`）。
   - 更新 `verification.md`，补录 `v2.2.9` 与超分模块验证证据。

### P1 — 超分模块体验增强与生态打通
1. **流式进度**：现有模型下载、校验及推理阶段通过 model-progress 回传。后续细化 CUDA 分块与时序视频进度。
2. **超分纳入预设系统、流程画布与 Agent CLI**：评估新增第 12 类预设 `upscale`、在 `WorkflowEditor` 增加超分节点（支持“超分 → 统一转码压缩”流水线）、以及在 `agent-core`/`shadowencoder-cli` 开放非破坏性超分任务。
3. **4K 资源验证**：验证缓存与解码分段策略、音画保真和取消，持续保留轻量本地 ONNX。

### P2 — 架构健康度与工程技术债清理
1. **拆分 `app/src-tauri/src/main.rs`（当前 6,293 行）**：按模块逐步拆出 `media_runner.rs`、`dit_backup.rs`、`output_path.rs`、`probes.rs` 等子模块，降低编译与审查成本。
2. **优化前端 Bundle 体积**：消除 Vite 构建长期存在的单 JS chunk > 500 kB 警告（按 Tab 或 `@xyflow/react` 合理拆包）。
3. **补建 CI 自动化验证**：当前仓库无 GitHub Actions 工作流，后续可接入 Windows Runner 自动跑前端单测、Rust 单测与协议/Skill 契约测试。
