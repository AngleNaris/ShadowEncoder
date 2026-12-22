<!-- starcode:context-document
{
  "schemaVersion": 1,
  "id": "module-upscale",
  "title": "模块规格：Windows 图片与视频超分辨率",
  "applicability": {
    "modules": [
      "upscale"
    ],
    "paths": [
      "app/src/components/UpscaleTab.tsx",
      "app/src/lib/upscale.ts",
      "app/src-tauri/src/upscale/**",
      "app/src-tauri/src/ai/**",
      "app/src/components/ModelManager.tsx"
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
      "title": "共享运行时与模型目录",
      "global": false
    },
    {
      "id": "postprocessing-safety",
      "title": "文字保护与音画保真后处理契约",
      "global": true
    },
    {
      "id": "roadmap-references",
      "title": "模型与运行时来源",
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
# Windows 本地图片和视频超分

> **2.3.1 候选版**恢复 5 款 CUDA 模型。通过 Manager 安装可选的 [Encoder CUDA 1.0.0](../manager-encoder-cuda.md)，再按需下载上游实现与权重。已有权重可点「补全」。HYPIR 仅供非商业使用，使用前请核对[授权范围](../../THIRD_PARTY_NOTICES.md)。下文的 uv 和 PowerShell 安装脚本仅供源码调试。Real-ESRGAN 和自动文字保护使用独立的 ONNX Runtime DirectML 1.24.3。两种环境分别检测。


点击左上角应用图标进入「应用设置 → 模型管理」，也可以从超分、抠图的「运行环境」标题栏直接进入。左侧导航项固定为 52 像素，窗口较矮时可以滚动。

首次使用时，先确认「运行环境」下的默认设备。2.3.0 若显示 DirectML 和「待安装」，表示推理环境已连接，当前目录还缺超分权重。Real-ESRGAN 点击图片或视频下的「下载模型」一次即可供两者使用。只有启用自动文字保护才需要另下 PP-OCRv3。2.3.1 将环境状态与权重下载状态分开显示。

「模型管理 → 全部」在 2.3.0 有 7 个内置下载项，包括 Real-ESRGAN 2×、PP-OCRv3、4 个抠图模型和 BEN2 的 CPU 备用权重。2.3.1 增加 5 项，空目录显示 0/12。图片超分 4 项、视频超分 3 项，共用的 Real-ESRGAN 只计一次。列表不依赖网络索引。默认目录为 `%LOCALAPPDATA%\THE SHADOW\ShadowEncoder\matting-models`，升级时优先沿用旧目录偏好。若确实提示缺少 ONNX，请从 Manager 安装或修复 DirectML 1.24.3，再从 Manager 重启应用。启动自检不覆盖 ONNX 或模型。

在「超分模型」中分别选择图片与视频的倍率。混合批次按素材类型使用对应设置。默认 2×，切换到不支持所选倍率的模型时使用 2×。1× 在原尺寸增强细节。尺寸和文件名预览随选择更新。

| 模型 | 页面提供的原生倍率 | 推理方式 |
| --- | --- | --- |
| Real-ESRGAN | 2× | 图片和视频使用固定 2× 权重 |
| Kandinsky ImageSR 2.0 | 1×、2×、4× | 指定图片推理倍率 |
| HYPIR | 1×、2×、3×、4× | 指定图片推理倍率 |
| SeedVR2 3B | 2×、3×、4× | 将短边乘以倍率作为推理目标 |
| FlashVSR+ Turbo | 2×、3×、4× | 使用目标尺寸准备时序模型输入 |
| ReCaVSR | 2×、3×、4× | 以所选倍率准备视频块和解码尺寸 |

以上倍率在推理前确定，不对 2× 成品二次放大。视频采用 YUV 4:2:0，输出宽高都必须为偶数。较大倍率需要更多显存。

默认 Real-ESRGAN、文字检测和抠图使用同一个进程内 ONNX Runtime，无需 Python。五款可选模型使用各自的 Python/CUDA 进程。准备好模型与运行环境后可离线运行，无需 ComfyUI。旧工作流及权重不会被自动转换、移动或删除。

### 图片模型参数

图片选项随当前模型变化。预设、流程和 CLI 使用同一组字段，未设置时沿用原先的推理效果。

| 模型 | 可调选项 | 默认值 |
|---|---|---|
| Kandinsky ImageSR 2.0 | 创意强度 0–8，低档更贴近原图，高档允许更多细节变化 | 4 |
| SeedVR2 | 色彩校正支持 Lab、小波、自适应小波、HSV、AdaIN 和关闭。输入加噪、潜空间加噪分别为 0–1，调高会增加随机变化 | Lab，两项加噪均为 0 |
| HYPIR | 可选提示词 | 留空 |

加噪不具备降噪功能。固定 2× 的 Real-ESRGAN 沿用原权重。

### 对比本次超分结果

选择已成功处理的素材，在超分页的播放器中切换视图。图片默认左侧原图、右侧结果。拖动分割线或使用左右方向键调整分界，滚轮以指针为中心缩放，拖动画面平移，双击复位。编辑文字保护区时切回原图。视频可在原片和结果间切换，播放器加载后定位到切换前的时间点。

每个输入路径仅关联当前会话最近一次成功输出。切换素材后只显示对应结果。重启后清空关联，已导出的文件保留。若输出已移走，可切回原图或原片。

## CUDA 超分模型与硬件条件

在 Windows x64 上打开「应用设置 → 模型管理 → 图片超分」或「视频超分」。下载条件按同一张 NVIDIA 显卡检查，算力至少 8.0。下表是应用当前采用的保守限制，不能用于推算任意尺寸的显存峰值。实机结果见[独立超分记录](upscale-standalone.md)。

| 模型 | 用途 | 显存 | 内存 | 驱动支持的 CUDA | 驱动下限 | 启动前空闲显存 |
|---|---|---:|---:|---|---|---:|
| Kandinsky ImageSR 2.0 | 图片 | 12 GB | 16 GB | 12.8 | 572.61 | 10 GiB |
| SeedVR2 3B FP16 | 图片 | 12 GB | 24 GB | 12.8 | 572.61 | 9 GiB |
| HYPIR + SD 2.1 base | 图片 | 8 GB | 16 GB | 12.8 | 572.61 | 6 GiB |
| FlashVSR+ Turbo | 视频 | 12 GB | 32 GB | 12.8 | 572.61 | 10 GiB |
| ReCaVSR FlashDecoder | 视频 | 16 GB | 32 GB | 13.0 | 580.00 | 12 GiB |

1. 确认模型所在磁盘至少还有缺失文件大小加 1 GiB。Manager 库另留运行环境和更新暂存空间。系统保留的少量显存按 256 MiB 容差处理。未检测到显卡、驱动不符合或空间不足时，下载和补全不可用。仍可校验或删除已有模型。
2. 正式版在「模型管理 → CUDA 超分」选择「安装或修复」，完成后从 Manager 重启。只有未注入 Manager 清单的源码调试才使用以下 uv 安装脚本，第二条可仅保留需要的模型名称。

```powershell
./scripts/install-kandinsky.ps1
./scripts/install-upscale.ps1 -Models seedvr2,hypir,flashvsr_plus,recavsr
```

3. 在模型管理下载，或从「超分」选择对应的模型并下载。若已有部分文件，点击「补全」。校验异常的文件应先移出模型目录再补全，应用不自动覆盖。运行环境安装后点击「重新检测」。已下载与能运行分开显示。HYPIR 仅按[上游非商业条款](https://github.com/XPixelGroup/HYPIR/blob/main/LICENSE)使用，基座遵守 Open RAIL++-M。
4. 加入图片或视频，分别选择模型和倍率。显存临时不足时关闭其他占用显存的应用或选择 Real-ESRGAN。推理失败会停止该项，不会自动换模型。视频建议先试短片。

## 开发版使用 Kandinsky ImageSR 2.0

1. Windows x64 需支持 BF16 的 NVIDIA 显卡及兼容 CUDA 12.8 的驱动，建议预留 12 GiB 显存。WORK 已配置。其他开发机安装 uv 后，在仓库根目录的 PowerShell 运行 `./scripts/install-kandinsky.ps1`，检查末尾的 GPU 名称。脚本需要访问 GitHub、PyTorch 和 PyPI，如有需要请在本地设置 HTTPS_PROXY。
2. 打开「应用设置 → 模型管理 → 图片超分」，下载 Kandinsky ImageSR 2.0（7.54 GiB）。已有[固定快照](https://huggingface.co/kandinskylab/Kandinsky-ImageSR-2.0/tree/44f95143faaac940723baba66e82ad01e8f0cba7)可把 model_index.json、transformer/ 和 vae/ 中的两个配置及两个权重按原结构放入模型目录下的 Kandinsky-ImageSR-2.0/，再点「重新检测」「校验」。缺件可补全，损坏文件需移出后再补全。
3. 打开「超分 → 超分模型 → 图片」，选 Kandinsky，添加图片后点「批量全部」。可启用 PP-OCRv3 或框选固定保护区。默认输出 *_Kandinsky_2x.png。视频档单独选择。

<!-- starcode:section architecture -->
## 系统架构与数据流

- [模型管理](../../app/src/components/ModelManager.tsx) 和工具页共用 [ONNX 清单](../../app/src-tauri/src/ai/models.rs)、[独立模型清单](../../app/src-tauri/src/ai/cuda.rs) 和[硬件检测](../../app/src-tauri/src/ai/hardware.rs)。Real-ESRGAN 2× 只在磁盘保存一份。五款模型每次下载与运行时均重新读取硬件，运行时将选中卡的 UUID 传给独立进程。
- [新模型入口](../../app/src-tauri/src/upscale/standalone.py) 从隔离目录加载固定版本，原始像素经管道传输。视频专用模型按时序分块读取 RGB，单片保持模型状态，尾帧填充后裁回实际帧数。另一路 FFmpeg 负责 NUT 时间戳与原始像素，Rust 逐帧恢复文字并校验输出长度。两路解码会增加 CPU 和读盘开销。当前不自动检测切镜。
- [ImageSR 清单](../../app/src-tauri/src/ai/kandinsky.rs)管理五个固定文件，复用下载及校验。正式版依赖位于 Manager 的 encoder-cuda 包，源码调试可使用 %LOCALAPPDATA%\com.shadowencoder.app\kandinsky-runtime-313。列表检查解释器与包文件，实际设备和显存由[内嵌脚本](../../app/src-tauri/src/upscale/kandinsky.py)执行时确认。CUDA 进程只处理 RGB，退出后 Rust 恢复 Alpha 与保护区。
- [推理模块](../../app/src-tauri/src/upscale/inference.rs) 把 RGBA 的 RGB 通道转为归一化 NCHW 张量。按 256 像素分块，单侧增加 24 像素上下文，裁掉重叠后拼回图像。每个文件加载一次会话，视频各帧复用。首选 DirectML，加载或推理失败时改用 CPU。
- [媒体模块](../../app/src-tauri/src/ai/media.rs) 复用 FFmpeg、FFprobe 和 NUT 时间戳传递。视频解码端在右边和底部留出空白，Rust 读取原像素并写回两倍尺寸的计算结果，保留帧头和时基。
- [超分命令](../../app/src-tauri/src/upscale/mod.rs) 将输出先写入目标目录的临时子目录，成功后发布，避免覆盖原件或留下取消任务的半成品。

<!-- starcode:section commands-cancellation -->
## 命令与取消

「模型管理」使用 model_status、model_change_dir、model_action 和 runtime_install。模型操作只接收清单 ID 和操作名。超分页使用 upscale_status 和 upscale_run。模型下载和超分通过 model-progress 发送进度。抠图保留原命令和进度接口。

所有本地推理和下载共用任务锁。cancel_ffmpeg 取消当前窗口的任务，终止 ONNX RunOptions 并停止已登记的子进程。切换目录、删除权重和安装期间禁止其他 AI 工作。

Kandinsky 图片任务分别显示运行环境启动、权重加载、分块增强和结果写出。分块进度取自当前固定版本推理管线的实际块数。连续 180 秒没有收到工作进程进度或最终结果时，停止进程并释放任务锁。每次收到进度都会重新计时，整张图片可以超过 180 秒。

任务中可点击「停止」或按 Esc，仍可查看日志与只读预览。设置和任务编辑入口锁定。失败仅由当前页面提示一次，任务结束后恢复操作。

<!-- starcode:section models-graphs -->
## 共享运行时与模型目录

- 正式版设置在 %LOCALAPPDATA%\THE SHADOW\ShadowEncoder，开发版在 %LOCALAPPDATA%\com.shadowencoder.app.dev。优先读取 model-dir.txt，随后是 SHADOW_MATTING_MODEL_DIR 和 matting-models。首次升级沿用旧模型路径，不移动或删除文件。
- 正式版从 SHADOW_RUNTIMES_MANIFEST 校验托管 onnx-dml 1.24.3 与同目录 DirectML.dll，检查导出的 DLL 路径。模型管理通过 shadow-manager runtime install 或 repair 安装修复，重启生效。ONNX 路径不加载旧版 1.20.1 或 Python 环境。
- 正式版 CUDA 使用独立的 encoder-cuda 托管条目，校验路径、版本、模型源码标记和依赖，再探测 Python、Torch 与 CUDA。权重可在硬件满足要求时先行下载。运行前重新校验权重与可用显存。通用 gpu-pytorch 不参与解析。
- 下载使用 Windows 自带 curl.exe，支持 HTTPS_PROXY 或系统手动代理。校验长度和 SHA-256 后发布。RVM ResNet50 沿用上游文件长度与首次本地摘要。列表用文件大小快速检测，手动校验和推理前执行完整校验。

<!-- starcode:section postprocessing-safety -->
## 文字保护与输出

可手动选择固定矩形。启用自动保护后，PP-OCRv3 将文字概率图扩展成保护区域。保护像素和 Alpha 用双线性插值，其他 RGB 像素来自超分模型。静态图输出 PNG。视频输出 MKV，使用 H.264 CRF 17 和 yuv420p，复制原音轨、字幕、章节和元数据。容器不兼容时任务报错。视频不保留透明通道。

<!-- starcode:section roadmap-references -->
## 模型与运行时来源

- [Real-ESRGAN ONNX](https://huggingface.co/SceneWorks/real-esrgan-onnx) 与 [OpenCV PP-OCRv3](https://huggingface.co/opencv/text_detection_ppocr) 的版本、大小和摘要见模型清单。
- 运行时从微软 NuGet 包 [ONNX Runtime DirectML 1.24.3](https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime.DirectML/1.24.3) 和 [DirectML 1.15.4](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4) 提取 x64 DLL。下载与解压逻辑见 [manager.rs](../../app/src-tauri/src/ai/manager.rs)。

<!-- starcode:section known-issues -->
## 已知限制

Real-ESRGAN 对视频逐帧独立增强。五款 CUDA 模型的安装脚本面向源码版，尚未集成进安装包。自动检测使用文字概率图。可从桌面预设、流程和 Agent CLI 发起超分。

### GPU 回归

设置 `$env:SHADOW_UPSCALE_ONLY='1'` 和 `$env:SHADOW_TEST_CUDA='seedvr2'` 后执行 `python app/tests/gpu_media_smoke.py`。逐次替换为 `hypir`、`flashvsr_plus`、`recavsr` 或 `kandinsky_imagesr_2`。每次只测一个模型，先确认空闲显存。同时设置 `$env:SHADOW_TEST_CANCEL='1'` 可单测启动阶段取消，检查成品与临时文件均未留下。清除 SHADOW_TEST_CANCEL、SHADOW_TEST_CUDA 后运行默认回归。

在 PowerShell 设置 `$env:SHADOW_TEST_KANDINSKY='1'` 和 `$env:SHADOW_UPSCALE_ONLY='1'`，运行 `python app/tests/gpu_media_smoke.py` 可追加 ImageSR 实测。2026-12-17 在 RTX 5060 Ti 16 GB 上通过，透明图 384×384 → 768×768，开启 OCR 和固定保护区，峰值 10,314 MiB（PyTorch allocated）。五款完整结果、计时范围和实拍见[Windows 验收](upscale-standalone.md#windows-验收)。

在 Windows 开发环境准备 FFmpeg、MPV、DirectML、RVM MobileNetV3、Real-ESRGAN 2× 和 PP-OCRv3。在仓库根目录运行 python app/tests/gpu_media_smoke.py。测试脚本需要 Pillow，仅用于构造合成样本。使用自定义模型目录时设置 SHADOW_MATTING_TEST_MODELS 和 SHADOW_UPSCALE_TEST_MODELS。

检查 384×384 PNG 放大到 768×768 后的透明和半透明像素、256×256 八帧短片放大到 512×512 后的帧数、视频 PTS 与逐包 AAC 哈希，并检查 RVM 预览、导出和取消。短片结果不代表长片、4K 性能或所有显卡的兼容性。
