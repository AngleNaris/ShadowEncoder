# ShadowEncoder 2.3.1 与 Manager 的本机环境准备约定

[2.3.1 已于 2026-12-22 发布](https://github.com/AngleNaris/ShadowEncoder/releases/tag/v2.3.1)。以下限制继续适用于历史测试包。禁止上传 d35cbcb0…、24eb6a57…、其分片及旧交接包。应用 19619ab8… 已过期。不要在 shadowsreleases 新建携带 PyTorch/CUDA 二进制的运行时 Release。不能通过删除两项 DLL 推定其余组件可再分发。2.3.1 的安装说明要求使用 Manager 0.2.8 或更新版本。此运行时仅用于超分，质量评测的独立环境见[单独契约](manager-quality.md)。

## 安装、升级与修复

1. Manager 解析 [runtimeDeps](../app/runtime-deps.json)，下载应用时同步核对本机依赖，升级或修复时复查。required 控制启动门槛。FFmpeg 和 FFprobe 必须同版 9.x，缺少则先修复。可用时同时准备 ONNX DirectML 1.24.3，未成功时明确说明受影响功能，仍允许基础转码。
2. 检测 NVIDIA、驱动、显存和可用磁盘，列出适配的模型、预计下载量、落盘量、官方来源及许可链接。用户勾选 CUDA 并确认适用条款后由 Manager 下载。ReCaVSR 的 Triton Windows 工具另列选项。记录确认的组件版本及条款版本，变更时重新提示。拒绝、取消、无适配硬件或网络失败均可跳过，以后从 Manager 的「运行环境」继续。不得代用户接受条款。使用受限时停止该项。
3. Manager 使用受信配方，按平台固定 Python 和各层 wheel 来源、版本、大小与 SHA-256，禁止运行时求解最新版。仅从上游发行渠道在用户机本地获取，禁止回传、镜像或重新分发。先校验再解包到隔离暂存区，不写系统 Python、PATH 或其他应用环境。保留许可、NOTICE 及组件记录。复用已验证缓存，失败保留原版，按组件重试。复核本机文件清单与哈希、导入和 GPU 探针后原子切换并写入 Manager 清单。已安装的应用从 Manager 重启生效，启动不应静默触发大下载。
4. Manager 需让安装器及目录校验识别本机准备的运行时，可用内置受信配置或签名配方。禁止把下方提案作为现有 shadow-release.json 或 ZIP 报告导入。不能把缺少托管 ZIP 视为已经安装。Encoder 不调用安装或修复命令，不执行 pip/uv，不修改依赖目录，不读取通用 gpu-pytorch 2.7.1。

## 依赖声明与注入

| runtimeId | required | minVersion | 作用 |
|---|---|---|---|
| ffmpeg | true | 9.0.0 | FFmpeg、FFprobe 同版 9.x |
| onnx-dml | false | 1.24.3 | Real-ESRGAN、PP-OCRv3、抠图 |
| encoder-cuda | false | 1.0.0 | 五款 CUDA 超分 |

启动时沿用 `SHADOW_MANAGED_PRODUCT_ID=shadowencoder`、`SHADOW_MANAGER_EXE`、`SHADOW_RUNTIMES_MANIFEST` 及现有媒体、ONNX 导出。以下为清单片段示例，路径随用户和库位置变化。清单使用 UTF-8 无 BOM，两个 env 值均为绝对路径。进程必须同时收到两个变量且与清单一致。仅注入变量无法代替清单。

```json
{
  "runtimes": {
    "encoder-cuda": {
      "source": "managed",
      "version": "1.0.0",
      "env": {
        "SHADOW_RUNTIME_ENCODER_CUDA_ROOT": "D:\\模型 库\\runtimes\\encoder-cuda\\versions\\1.0.0\\payload",
        "SHADOW_RUNTIME_ENCODER_CUDA_PYTHON": "D:\\模型 库\\runtimes\\encoder-cuda\\versions\\1.0.0\\payload\\env\\python.exe"
      }
    }
  }
}
```

运行时 ID 与版本不变，按 1.0.0 精确识别。source=managed 表示 Manager 控制来源、校验、安装和修复。ROOT 指向 payload，PYTHON 指向 ROOT/env/python.exe。保留 Manager 的已有 FFmpeg 和 ONNX 导出。禁止复用其他产品的 Python。

```text
payload/
  LICENSE.txt
  encoder-cuda-1.0.0-packages.txt
  env/python.exe  python313.dll  python3.dll  LICENSE.txt  DLLs/  Lib/  include/  libs/  tcl/
  env/Lib/site-packages/torch/lib/torch_cuda.dll
  layers/{kandinsky,seedvr2,hypir,flashvsrplus,recavsr}/Lib/site-packages/
```

[分层清单](encoder-cuda-1.0.0-packages.txt)列出基础包全部六节（UTF-8，按 LF 计算摘要）。[对接提案](encoder-cuda-manager-contract.json)给出应用声明、导出和三项关键 wheel 固定值，供 Manager 生成受信配方。它不是可执行安装锁，Manager 仍需固定 Python 3.13.15 x64 和其余依赖的来源、大小与哈希。PyTorch 2.11.0+cu128、NumPy 2.2.6 共享，Kandinsky 优先本层 NumPy 2.5.5。HYPIR 与 SeedVR2 各自使用 torchvision 0.26.0+cu128。FlashVSR+ 使用 Manager FFmpeg，排除 imageio-ffmpeg 的附带可执行文件。保留 Python 的 include、libs，支持 Triton 编译。

仅 ReCaVSR 额外需要 triton-windows==3.6.0.post26，安装在 layers/recavsr/Lib/site-packages。基础清单不含该可选扩展，Manager 单独跟踪它。须有 triton_windows-3.6.0.post26.dist-info/METADATA、triton/__init__.py、triton/backends/nvidia/bin/ptxas.exe、triton/runtime/tcc/tcc.exe。缺少时只阻塞 ReCaVSR。不要检查 ready、source-*、kandinsky_image_sr 或模型目录内的 wheel。

Encoder 检查注入一致性、清单存在、关键文件、Python 和 Torch ABI、CUDA 12.8 与 GPU 可用性。完整文件校验由 Manager 执行。对可信本机目录可运行 python -B scripts/verify-encoder-cuda.py PAYLOAD，附加 --require-triton 验收完整五款，--manifest PATH 逐文件核对 files 数组内的 path、size、sha256。不能用本机自报清单代替可信上游摘要。

## 模型下载

Encoder 只在用户请求时从上游下载模型实现、资源和权重，按[模型清单](../app/src-tauri/src/ai/cuda.rs)校验，在独立工作目录加载。用户旧版 wheel 不再使用或自动删除。HYPIR 非商业限制及保留权利见[第三方声明](../THIRD_PARTY_NOTICES.md)。下载不代表取得授权。

| 目录 | 上游 | 固定提交 |
|---|---|---|
| kandinsky | kandinskylab/kandinsky-image-sr | 908daa1a26cf942b1ecb06a0b02cab5776e39bb6 |
| seedvr2 | numz/ComfyUI-SeedVR2_VideoUpscaler | f7362118d67db1045f4374428a0f5c814c7d0b7a |
| hypir | XPixelGroup/HYPIR | b61d107c6cef38f01a93c7833558869731cfa8c1 |
| flashvsrplus | OpenImagingLab/FlashVSR_Plus | b515ffc6dba57fdc9ad84c66cadd87d05f27590a |
| recavsr | kopperx/ReCaVSR | 304b01ea0a02e3510e93a0f136c2be76727f437c |
