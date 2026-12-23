# Manager 与 Encoder 的质量组件接口 v1

2026-12-23，Windows x64 开发契约。Encoder 已实现只读发现和验证。Manager 0.2.10 已提供 PQ 签名清单，DOVER++ 独立环境另行验收。应用目录的 [runtime-deps.json](../app/runtime-deps.json) 继续生成 runtimeDeps。另将 [quality-models.json](../app/quality-models.json) 作为 Manager **受信目录配置输入**，由 Manager 代理同步到其产品目录模型选项，按 productId 和 id/version 匹配。该文件不属于运行时注册表，也不会自动随现有打包器发布。不要直接从用户可编辑的模型清单读取下载地址或运行命令。

## 运行环境与组件边界

| 项目 | Manager 准备 | Encoder 消费 |
| --- | --- | --- |
| ffmpeg，必需 | 9.x 同版 ffmpeg/ffprobe，沿用 SHADOW_RUNTIMES_MANIFEST 和 SHADOW_RUNTIME_FFMPEG、SHADOW_RUNTIME_FFPROBE | 探测、诊断、取样。PATH 不参与正式版选择 |
| onnx-dml，选装 | 当前精确匹配 1.24.3、source=managed、同目录 onnxruntime.dll 和 DirectML.dll，清单 env 为 SHADOW_RUNTIME_ONNX_DLL 与 SHADOW_RUNTIME_DIRECTML_DLL，若同时导出变量则必须一致 | PQ 使用 ORT CPU。两 DLL 都需要。缺失时其他功能仍可用 |
| audiobox-pq / fp32-v1 | 用户选择质量组件时联选上项，另存 387602601 B 图及 NOTICE | 只读本机 ONNX，独立确认 CC BY 4.0。无需 Python 或 CUDA |
| dover-plus-plus-technical / 841d2f90-technical-v1 | 仅独立非商业工具可选项。经明确确认后从[作者源](https://huggingface.co/teowu/DOVER/tree/841d2f90f8ed5e30e7d60213fd6b4354fd56b06c)拉取或选本地 239825542 B 权重，保留版权、MIT 与 [S-Lab 1.0](https://github.com/VQAssessment/DOVER/blob/f1ddc96215bc7fbcf8f315c65d47905f339c3419/LICENSE) 条款、免责及用途限制，不镜像、不捆绑。商业场景停用并联系作者 | 仅通过[已有协议](modules/quality.md)手动导入绑定媒体摘要、流、坐标及 PTS 的 JSON。不要注入权重或执行路径，不自动扫描结果目录 |

DOVER++ 是独立可选组件，部署与验收见下文。

## 启动接口

Manager 以实际 Library 路径为准，模型路径相对 Library 根的布局见各项 installPath。推荐生成 `<Library>\models\shadowencoder.json`，UTF-8 无 BOM，最大 256 KiB。在启动进程注入 `SHADOW_MODELS_MANIFEST` 为该文件的绝对路径。可另设 `SHADOW_MODEL_AUDIOBOX_PQ` 为图文件绝对路径。旧的 `SHADOW_RUNTIMES_MANIFEST` 仍指向 `<Library>\runtimes\registry.json`。

```json
{
  "schemaVersion": 1,
  "models": {
    "audiobox-pq": {
      "source": "managed",
      "version": "fp32-v1",
      "bytes": 387602601,
      "sha256": "72f3cc04d2b371632f9aba6cd802fb59051043578bb4e99af882c214804369a2",
      "path": "D:\\ShadowLibrary\\models\\audiobox-pq\\fp32-v1\\pq.onnx"
    }
  }
}
```

- 仅清单、仅图变量、两者同路径均支持。两者皆无或有效清单 models 对象没有该项且没有图变量时，回到用户模型目录 `audiobox-pq/fp32-v1/pq.onnx`。用户本地目录与 Manager 库须分开。不得把目录、URL、safetensors 或 .pth 当作图路径。
- 显式注入损坏、冲突、文件不存在、版本或固定摘要不符，提示 Manager 修复，不静默换源。图变量单独使用时也执行内置长度及 SHA-256 校验。状态接口 `model_status.quality` 增加 `managed` 和 `managerError`。present 只代表有文件。手动校验和每次任务都会复验实际字节。托管期间拒绝覆盖与删除，仍可撤销许可。异常仅影响 PQ，FFmpeg 诊断及视频结果独立保留。
- Manager 的下载确认与 Encoder 的运行确认分别记录。Manager 在下载或导入前展示来源、大小、许可、修改、署名、限制和可选依赖，用用户、ID、版本、制品摘要、条款版本记录同意。拒绝或撤销则禁用该项并取消导出，重启生效。清单不传代确认字段，Encoder 继续使用本地绑定图摘要或源码修订的许可记录。

## Manager 实施清单

1. 解析目录，两项均选装。按 artifact 展示实际文件及完整 SHA-256。buildInputs 仅供隔离构建。[PQ fp32-v1 正式目录](https://github.com/AngleNaris/shadowsreleases/releases/tag/model-audiobox-pq-fp32-v1)已启用 `managed-download`。验签时使用原始文件，目录 SHA-256 为 `7eed64a0a52d5cf4fed55e39486bcd096bd1f715b0ab0e33b2331b75a6d55de1`。本仓库副本另含 DOVER 的 `externalRecipe` 与 `externalRuntimeOptions`，禁止复用上游签名。Manager 独立内嵌配方，按模型 ID 和版本关联。
2. PQ 发布前按[转换流程](modules/quality.md)复现精度和摘要，审核 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) 及第三方通知。提供 [NOTICE](modules/quality-notices.txt) 和变更说明。目前仅 PQ 的转换件和声明允许按已签目录分发，DOVER++ 仍限上游或用户自备。图内容变化须升版本、更新 Encoder 白名单并重验，不覆盖 fp32-v1。
3. 在同卷暂存，限制大小，按固定摘要验证后缓存。按摘要复用前复验，连同通知落入版本目录，完成自检后原子替换清单。取消、断网、损坏时保留上个已验版本。修复先复验同版缓存，再按许可重取或请求离线文件。旧构建回滚时恢复对应旧版清单和通知。运行中不替换已注入文件。
4. 移除先停止导出、清单移除该键并重启，等无消费者再清理 Manager 自有无引用版本和缓存。不碰 Encoder 手动导入、历史报告或原始素材。独立工具许可撤销时停止该工具入口。
5. 联调覆盖空清单、单变量、仅清单、冲突、篡改、撤销、断网修复、回滚和删除。用[合成矩阵](verification/quality-comparison-20261223.md)复验 PQ 和独立导入。独立工具测试与正式签发须分开记录。

## DOVER++ Technical 1.0.0 独立工具

[机器可读配方](../app/dover-runtime.json) · [声明](modules/dover-notices.txt) · [验证记录](verification/quality-gpu-20261223.md)。这是受信目录的输入。`releaseEnabled=true` 允许在 Manager 正式配置候选中启用。须从受信配置读取并核对新配方摘要，独立验收和签发后方可上架。调试锁仅供历史复核，见[联测记录](verification/quality-manager-20261223.md)。保留模型条目的 `externalRuntime` 为 CPU 缺省值，`externalRuntimeOptions` 对应配方 profiles。Manager 从已签名产品配置读取配方及两个第一方资源的摘要，安装后不可从用户清单扩展命令。

| 独立 runtimeId | 运行环境 | 上游文件字节，不含权重和第一方资源 |
| --- | --- | ---: |
| dover-technical-cpu | Windows x64 / PyTorch 2.7.1 CPU | 262777458 |
| dover-technical-cu128 | Windows x64 / PyTorch 2.7.1+cu128 / CUDA 12.8 | 3325681843 |

两套均为 [CPython 3.12.10 嵌入版](https://www.python.org/downloads/release/python-31210/)，固定 `commonWheels` 24 项加选中 `profiles[id].wheels` 两项，另有 tool 三项和 weight 239825542 字节。体积和偏移使用 64 位。GPU 前置检查为 NVIDIA 设备、可用驱动、隔离环境的真实 CUDA 探针以及可用显存。失败明确提供 CPU 选项，不自动更换后端。两套均不进入 Encoder runtimeDeps，不依赖 encoder-cuda、其他产品 Python 或全局 site-packages。

### Manager 消费顺序

1. **安装前**展示总量、剩余空间、来源、许可证、版本、用途和声明。权重卡标 MIT，作者源码受 [S-Lab 1.0](https://github.com/VQAssessment/DOVER/blob/f1ddc96215bc7fbcf8f315c65d47905f339c3419/LICENSE) 限制。保留上游原始 LICENSE 和免责，禁止暗示背书。CUDA 选项还要展示 [NVIDIA 条款](https://docs.nvidia.com/cuda/eula/index.html)、[PyTorch 发行来源](https://pytorch.org/get-started/previous-versions/)及随轮包的第三方通知。用户主动确认适用条款及独立非商业用途。以用户、profile、版本、配方摘要、权重摘要及条款版本记录确认。拒绝或撤销立即停用入口。不随应用、Manager 或公共镜像再分发上游组件。商业用途先向权利人取得许可。
2. **获取**只按受信清单中的 HTTPS 地址，从上游下载至 `<Library>/cache/sha256/<digest>.part`，支持同源续传，重定向仍须 HTTPS，签名跳转 URL 不落日志。复用缓存前重验。逐个校验字节和 SHA-256 后原子改名。可选本地同摘要文件。无效、取消、离线缺件或源失效时停止安装并保留旧版。禁止运行时求解、执行 setup 或安装到全局 Python。resources 的 sourcePath 指向交接中的 LF 原件，随受信配方签名，不能从任意网络仓库追踪 main。
3. **暂存**在 `<Library>/runtimes/<id>/versions/1.0.0/<recipeSha256>/payload` 的同卷新目录解压 python 到 env。将 26 个 wheel 按锁中顺序以 ZIP 解至 env/packages，保留 dist-info 和全部许可，拒绝逃逸路径、链接和冲突。`env/python312._pth` 尾部追加单行 `packages`，不启用 import site。将 tool 和 resources 分别按 filename 复制到 tool/ 下。权重单独按模型条目 installPath 安装。只读复验工具、权重、依赖闭包和硬件，再执行一份合成片，确认技术头 JSON 可导入。保存可信安装文件清单、摘要和上一已验版本引用。
4. **激活**仅在所有检查通过后原子切换独立工具指针。配方 env 中 `{library}`、`{payload}` 和 `{ffmpegBin}` 是绝对路径，后者来自已验同目录的 FFmpeg/FFprobe 9。`{device}` 来自选中 profile。`{media}` 和 `{outputJson}` 是本次用户选择的本地绝对路径，输出必须是新文件。以参数数组无窗口启动，不用 shell，不转发无关环境、凭据或调试日志。只有确认有效时才传 `--noncommercial`。不要向 Encoder 注入这些路径或传媒体。用户在 Encoder 单独确认使用范围并选择结果 JSON。
5. **修复和回退**按文件清单复验，损坏时按摘要复用或重取，另建暂存副本重新探针。失败保留旧指针。回滚只切换到仍有授权、复验通过且协议兼容的旧版，禁止覆盖运行中文件。移除时先禁用入口，等无使用者后按引用计数回收独立环境、权重和缓存。保留用户媒体、结果及 Encoder 自管库。仅记录组件 ID、版本、耗时和脱敏错误码。

### 入口示例

```json
{
  "runtimeId": "dover-technical-cu128",
  "source": "managed",
  "version": "1.0.0",
  "env": {
    "SHADOW_DOVER_ROOT": "D:\\Lab\\payload\\tool",
    "SHADOW_DOVER_PYTHON": "D:\\Lab\\payload\\env\\python.exe",
    "SHADOW_DOVER_WEIGHTS": "D:\\Lab\\models\\dover-plus-plus-technical\\841d2f90-technical-v1\\DOVER_plus_plus.pth",
    "QUALITY_FF": "D:\\Lab\\ffmpeg\\bin",
    "HF_HUB_OFFLINE": "1",
    "OMP_NUM_THREADS": "1",
    "MKL_NUM_THREADS": "1",
    "OPENBLAS_NUM_THREADS": "1"
  }
}
```

启动模板按配方 argv 解析。`SHADOW_DOVER_ROOT` 是工具脚本目录，`SHADOW_DOVER_PYTHON` 是解释器，Manager 解析两者生成绝对命令。驱动读取 `SHADOW_DOVER_WEIGHTS` 和 `QUALITY_FF`。清单不传给 Encoder。独立工具只处理第一个非封面视频流，限 SDR、短边至少 224、至少 63 帧，单次探测或抽帧超时 60 秒，旋转画面、超长片和多视频流需另外验收。结果严格遵守 [技术头协议](modules/quality.md)，不接收可执行路径。
