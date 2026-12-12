<!-- starcode:context-document
{
  "schemaVersion": 1,
  "id": "module-upscale",
  "title": "模块规格：Windows 2x / 4K 超分辨率模块",
  "applicability": {
    "modules": [
      "upscale"
    ],
    "paths": [
      "app/src/components/UpscaleTab.tsx",
      "app/src/lib/upscale.ts",
      "app/src-tauri/src/upscale/**"
    ]
  },
  "dependsOn": [
    "ffmpeg-runtime",
    "visual-spec",
    "module-player-preview"
  ],
  "sections": [
    {
      "id": "goals",
      "title": "模块目标与定位",
      "global": true
    },
    {
      "id": "architecture",
      "title": "系统架构与数据流",
      "global": true
    },
    {
      "id": "commands-cancellation",
      "title": "Tauri 命令与并发/取消契约",
      "global": false
    },
    {
      "id": "models-graphs",
      "title": "模型目录、硬件门槛与节点图规格",
      "global": false
    },
    {
      "id": "postprocessing-safety",
      "title": "文字保护与音画保真后处理契约",
      "global": true
    },
    {
      "id": "roadmap-references",
      "title": "4K 超分集成方向与关键参考索引",
      "global": false
    },
    {
      "id": "known-issues",
      "title": "当前已知问题与技术债",
      "global": false
    }
  ]
}
-->

<!-- starcode:section goals -->
# 模块规格：Windows 2× / 4K 超分辨率模块（Upscale）

> **当前状态**　Windows 已接通 HYPIR 图片与 ReCaVSR 视频的本地推理、文字保护和成品导出。GPU 回归入口见第 7 节。
> **对应核心代码**：[app/src/components/UpscaleTab.tsx](../../app/src/components/UpscaleTab.tsx)、[app/src/lib/upscale.ts](../../app/src/lib/upscale.ts)、[app/src-tauri/src/upscale/mod.rs](../../app/src-tauri/src/upscale/mod.rs)、[app/src-tauri/src/upscale/worker.py](../../app/src-tauri/src/upscale/worker.py)、[app/src-tauri/src/upscale/models.json](../../app/src-tauri/src/upscale/models.json)、[app/src-tauri/src/upscale/graphs.json](../../app/src-tauri/src/upscale/graphs.json)

---

## 1. 模块目标与定位

在「超分」（`upscale`）工作页中，为 Windows + NVIDIA CUDA 工作站提供开箱即用、可验证权重完整性、支持文字保真与原始音轨/时间戳无损保留的图片及视频 **2× 超分辨率**能力（典型场景：1080p 视频 → 4K `3840×2160` 放大与图片细节修复/去噪）。

### 与 FFmpeg 9 DNN 的路线关系

- [FFmpeg 打包说明](../ffmpeg.md) 中的 9.0 是历史打包基线。本机实测使用仓库 `ffmpeg/win` 中的 8.1。
- ComfyUI 负责模型推理。Rust 通过 `resolve_media_program` 选择版本不低于 8 的 FFmpeg 和 FFprobe，向隔离 Worker 传递绝对路径。视频任务拒绝无效的相对工具路径。

---

<!-- starcode:section architecture -->
## 2. 系统架构与数据流

```mermaid
flowchart LR
  TAB["UpscaleTab.tsx<br/>双模型选单 + 文字保护 + 图像/视频预览"] -->|upscale_status / download / run / cancel| MOD["upscale/mod.rs<br/>单任务互斥锁 + 取消哨兵文件"]
  MOD -->|stdin JSON / stdout JSON<br/>python -I -X utf8| PY["upscale/worker.py<br/>设备探测 + SHA-256 下载 + 后处理"]
  PY <-->|127.0.0.1:8000 / 8188<br/>HTTP.trust_env = False| COMFY["Local ComfyUI Server<br/>HYPIR / SeedVR2 / ReCaVSR Nodes"]
  PY -->|PNG / PyAV libx264 CRF17 + FFmpeg copyts| OUT["Unique Output (.png / .mkv)"]
```

### 2.1 Python 运行时定位顺序（`upscale/mod.rs`）

1. 优先环境变量 `SHADOW_UPSCALE_PYTHON`（适用于 ComfyUI 便携版或自定义虚拟环境，需预装 `aiohttp`、`requests`、`Pillow`、`opencv-python`、`numpy`、`av`）。
2. 自动读取 `%APPDATA%\ComfyUI\config.json` 中的 `basePath`，定位 `{basePath}\.venv\Scripts\python.exe`（ComfyUI Desktop 默认环境）。
3. 回退至系统 `PATH` 中的 `python`。

进程启动采用 `-I -X utf8` 隔离模式并附加 Windows `CREATE_NO_WINDOW`，内嵌 `models.json`、`graphs.json`、`worker.py` 以及经 `resolve_media_program("ffmpeg")` 解析的 FFmpeg 路径。

---

<!-- starcode:section commands-cancellation -->
## 3. Tauri 命令与并发/取消契约

| 命令 | 参数 | 互斥锁 | 说明 |
| --- | --- | --- | --- |
| `upscale_status` | `modelDir: string` | 否 | 探测本机 ComfyUI（依次尝试 `127.0.0.1:8000`、`8188`）、读取服务上报的 CUDA 设备信息和 nvidia-smi 计算能力、校验 ComfyUI `/object_info` 所需节点与显存/计算能力/内存门槛，返回 `{ gpu, modelDir?, models[] }`；若 ComfyUI 未启动则回退调用 `nvidia-smi` 展示显卡并给出明确原因 |
| `upscale_download` | `modelDir: string, model: string` | 是 | 检查模型目录磁盘剩余空间，按 `models.json` 固定 HuggingFace commit URL 流式下载至 `.part` 临时文件，校验字节数与 SHA-256 后原子重命名落盘；已有文件若字节数与 SHA-256 均匹配则跳过，不匹配则拒绝覆盖并提示移走 |
| `upscale_run` | `modelDir, model, input, output, autoText, rect` | 是 | 强制 `output.unique_name = true` 并通过 `OutputPathReservation` 预留 `_{model}_2x.{png|mkv}` 路径；执行推理、文字保护与原子重命名输出 |
| `upscale_cancel` | 无 | — | 向 `ACTIVE` 对应的临时取消哨兵路径写入文件；具体生效边界按三阶段见下文 3.1 |

### 3.1 三阶段校验与取消边界

1. **下载阶段（`upscale_download`）**：校验文件精确字节数与 **SHA-256**；流式下载块写入与既有文件哈希计算循环中持续检查取消哨兵文件，触发后立即中止并清理 `.part` 临时文件。
2. **状态扫描与推理阶段（`upscale_status` / `upscale_run`）**：
   - `is_installed` 在状态扫描与运行前校验时**仅检查文件存在性与字节大小**（不重算全量 SHA-256，以避免多 GB 权重的重复读取延迟）。
   - Worker 每 0.5 秒轮询历史记录。取消时从队列移除本次 prompt，只有该 ID 仍在执行时才定向中断，并每 0.2 秒等待执行槽清空。节点可能要完成当前计算块。等待超过 120 秒或无法确认停止时返回错误。
   - HYPIR 节点开启运行后卸载。任务结束或中断后，仅在队列快照中运行和等待列表均为空时请求 `/free`。若设备空闲显存仍比任务前低 512 MiB 以上，每次重新确认队列为空后最多再请求两次。该 API 会释放整个 ComfyUI 服务的模型缓存，其他工作流下次使用时可能要重新加载。服务本身和 CUDA 上下文仍会驻留。
3. **封装阶段（`save_video`）**：
   - PyAV 逐帧解码、文字保护与 `libx264` 编码循环中逐帧检查取消哨兵。
   - FFmpeg 封装使用 `Popen`，每 0.2 秒检查取消标记，取消时终止并等待子进程退出。写入成品前再次检查取消，用 Windows 上拒绝覆盖目标的 Python `Path.rename` 发布。

> 平台限制：首版仅支持 Windows（非 Windows 直接返回明确提示错误）；超分模块内同时仅允许一个下载或推理任务运行（并发调用返回「已有超分或下载任务正在进行」）。

---

<!-- starcode:section models-graphs -->
## 4. 模型目录、硬件门槛与节点图规格

所有模型权重均在 [app/src-tauri/src/upscale/models.json](../../app/src-tauri/src/upscale/models.json) 中固定 HuggingFace 精确 commit、字节大小与 SHA-256 哈希；节点图模板固化于 [app/src-tauri/src/upscale/graphs.json](../../app/src-tauri/src/upscale/graphs.json)。

| 模型 ID | 适用类型 | 展示名与能力 | 依赖 ComfyUI 节点 | 首次下载总量 | 硬件门槛（预设检查） | 输出封装 |
| --- | --- | --- | --- | --- | --- | --- |
| `hypir` | `image` | `HYPIR 2×`（细节修复，gentle `model_t=100, coeff_t=50, patch=512`） | `LoadImage`, `HYPIRAdvancedRestoration`, `SaveImage`（[Comfyui-HYPIR](https://github.com/11dogzi/Comfyui-HYPIR)） | 约 6.20 GB（共 13 文件：12 个 SD 2.1 base 文件 + 1 个 `HYPIR_sd2.pth` 权重） | NVIDIA CUDA，总显存 ≥ 8 GiB | `.png` |
| `seedvr2` | `image` | `SeedVR2 7B FP8`（2× 去噪，动态设定短边×2 与分块 VAE + LAB 校色） | `LoadImage`, `SeedVR2LoadDiTModel`, `SeedVR2LoadVAEModel`, `SeedVR2VideoUpscaler`, `SaveImage`（[ComfyUI-SeedVR2_VideoUpscaler](https://github.com/numz/ComfyUI-SeedVR2_VideoUpscaler)） | 约 8.74 GB（2 文件） | NVIDIA CUDA，总显存 ≥ 15 GiB，计算能力 ≥ 8.0 | `.png` |
| `recavsr` | `video` | `ReCaVSR INT8`（2× 视频超分，wavelet 保色、`flashdecoder`、`kv_offload=true`、`h264 nvenc`） | `LoadVideo`, `ReCaVSRLoader`, `ReCaVSRUpscale`, `SaveVideo`（[ComfyUI-ReCaVSR](https://github.com/PedroMarinhoDev/ComfyUI-ReCaVSR)） | 约 6.50 GB（3 文件） | NVIDIA CUDA，总显存 ≥ 15 GiB，计算能力 ≥ 8.0，系统内存 ≥ 30 GiB | `.mkv` |
| `text`（辅助） | `image`/`video` | PP-OCRv3 中英文 DB 文字检测 ONNX | 内置 OpenCV `dnn_TextDetectionModel_DB`（无需 ComfyUI 节点） | 约 2.42 MB（1 文件） | 开启「自动文字保护」时按需下载 | — |

---

<!-- starcode:section postprocessing-safety -->
## 5. 文字保护与音画保真后处理契约

1. **双重文字保护机制（`protect()`）**：
   - **自动检测**：使用 PP-OCRv3 DB 模型（输入最长边限 1280 且对齐 32 倍数）生成文字多边形掩膜。
   - **固定手绘区**：前端支持在图片预览或视频预览中手绘/缩放/锁定归一化矩形 `rect = [x, y, w, h]`（经 `normalizeTextRect` 校验至 `[0, 1]` 区间并同步至掩膜）。
   - **混合合成**：掩膜区域取原画面 `INTER_LANCZOS4` 放大后的清晰像素，经线性缩放掩膜与超分结果 `cv2.blendLinear` 平滑融合，避免扩散模型涂抹字幕/UI 文字。
2. **图片后处理（`save_image`）**：
   - 拒绝多帧动图（提示转为视频后使用视频超分）；执行 `ImageOps.exif_transpose` 方向校正；若原图含 Alpha 通道或透明信息，使用 Lanczos 将原始 Alpha 通道放大并回填，最终原子保存为 PNG。
3. **视频后处理（`save_video`）**：
   - 无文字保护时保留模型视频码流，必要时按原片显示顺序重写时间戳。开启文字保护时限制帧数与原片一致，以原始 PTS 编码为 `libx264`、`yuv420p`、CRF 17。
   - FFmpeg 使用 `-copyts` 保留时间轴，映射音轨、字幕、元数据和章节，MOV 文本字幕转为 SRT。封装后检查显示旋转。
4. **安全隔离与清理**：
   - 输入文件优先硬链接（失败则复制）到 ComfyUI `input/` 下的随机 UUID 路径；校验 ComfyUI 返回输出必须位于本次任务专属 `output/{uid}/` 子目录内（防路径穿越）；通过 `ExitStack` 确保任何退出路径都清理 ComfyUI 临时输入/输出与本地临时目录。

---

<!-- starcode:section roadmap-references -->
## 6. 4K 超分集成方向与关键参考索引

### 6.1 后续演进方向

1. **进度展示**　Worker 已通过 JSONL 返回下载、排队、推理、后处理与封装阶段。Rust 只广播 `upscale-progress`，由页面汇总批次。后续可为缺少细粒度进度的节点增加已等待时长。
2. **接入预设系统、DIT 流程与 Agent CLI**：
   - 评估新增第 12 类预设 `upscale`（持久化图片/视频模型选择、文字保护开关、输出设置）；
   - 在 `WorkflowEditor` 增加超分节点，支持「1080p 素材 → ReCaVSR 2× 超分至 4K → 统一编码预设压缩交付」一体化流水线；
   - 在 `agent-core` 与 `shadowencoder-cli` 开放非破坏性超分命令与输出撤回。
3. **多后端与硬件兼容拓展**：
   - 在保持 ComfyUI 高质量扩散超分为高端首选的同时，按 [docs/ffmpeg.md](../ffmpeg.md) 评估轻量本地 ONNX Runtime + DirectML 超分路径，覆盖 AMD/Intel GPU 与未部署 ComfyUI 的普通用户；
   - 探索可调倍率（2× / 4×）、分片超分防显存溢出（OOM）与视频输出编码器/封装可选（MKV / MP4 / ProRes）。

### 6.2 关键上游参考索引

- HYPIR 模型与许可：[XPixelGroup/HYPIR LICENSE](https://github.com/XPixelGroup/HYPIR/blob/main/LICENSE) · ComfyUI 节点 [Comfyui-HYPIR](https://github.com/11dogzi/Comfyui-HYPIR)
- SeedVR2 7B FP8：[ComfyUI-SeedVR2_VideoUpscaler](https://github.com/numz/ComfyUI-SeedVR2_VideoUpscaler) · 权重仓库 `numz/SeedVR2_comfyUI`
- ReCaVSR INT8 4K 视频超分：[ComfyUI-ReCaVSR](https://github.com/PedroMarinhoDev/ComfyUI-ReCaVSR) · 权重仓库 `kopper/ReCaVSR` & `PedroMarinhoDev/ReCaVSR-ComfyUI`
- PP-OCRv3 文字检测 ONNX：`opencv/text_detection_ppocr`
- FFmpeg 9 DNN 能力边界参考：[docs/ffmpeg.md](../ffmpeg.md)

---

<!-- starcode:section known-issues -->
## 7. 当前已知问题与技术债

### GPU 回归

在本机启动 ComfyUI，准备 HYPIR、ReCaVSR、PP-OCRv3、DirectML 运行时和 RVM MobileNetV3。用 ComfyUI 的 Python 在仓库根目录执行 `python app/tests/gpu_media_smoke.py`。脚本使用项目自带 FFmpeg，创建带中文和空格的临时素材，串行执行三个 Rust 集成测试，结束后删除素材。服务由启动者管理。

- 图片超分核对 384×384 到 768×768、前景及透明和半透明像素。视频超分核对 256×256 到 512×512、8 帧解码和非黑像素。
- 抠图核对 ORT 节点实际分配、PNG 蒙版、FFV1 Alpha 逐帧透明度、音轨与时间戳、同名成品保护和首帧后取消。另测旋转、变帧率、透明与分离输出。
- 常规回归使用 `app/src-tauri` 下的 `cargo test --locked --bin shadowencoder`、`app` 下的 `npm test`，以及在 `app/src-tauri/src/upscale` 下执行 `python -m unittest test_worker`。Python 视频测试需要 `SHADOW_RUNTIME_FFMPEG` 和 `SHADOW_RUNTIME_FFPROBE` 指向受控程序。

### 2026-12-12 实机记录

基于 `35a6a9ac`，在待提交的后端副本中运行。Windows、RTX 5060 Ti 16 GB、FFmpeg 8.1、ComfyUI 本地服务、ONNX Runtime 1.24 和 DirectML 1.15.4。以下为最后一轮单次耗时，包括模型加载和导出。素材、工作量与缓存状态不同，不能据此比较模型性能。

| 链路 | 成品检查 | 耗时 | 取消至返回 |
| --- | --- | ---: | ---: |
| HYPIR + OCR | 384×384 → 768×768 RGBA PNG，保留透明和半透明像素 | 14.93 s | 8.38 s |
| ReCaVSR INT8 + OCR | 256×256 → 512×512 MKV，8 帧完整解码 | 30.51 s | 0.88 s |
| RVM MobileNetV3 图片 | 384×384 PNG，Alpha 0–255，独立蒙版逐像素一致 | 5.85 s | 62 ms |
| RVM MobileNetV3 视频 | 256×256 FFV1 MKV，8 帧均有 Alpha 0–255，保留时间戳和音轨 | 2.19 s | 66 ms |

补充回读确认超分前后 8 个视频时间戳一致，AAC 包数据的 SHA-256 一致。RVM 记录 251 个 DirectML 节点和 9 个 CPU 节点。超分在排队事件后约 1 秒写取消标记，服务记录定向中断。抠图在首帧推理后取消。测试均未发布取消任务的成品。退出隔离服务后整卡显存从测试前的 2610 MiB 回到 2613 MiB，包含桌面和其他进程。

### 验证边界

本轮短片测试不代表长视频或 4K 性能。ReCaVSR 输出为普通 H.264 视频，需要透明视频时用抠图模块的透明输出。SeedVR2、其他抠图权重和交互体验需单独验收。超分参数尚未接入预设、DIT 流程和 Agent CLI。
