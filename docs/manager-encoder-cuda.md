# Manager 交接 · ShadowEncoder 2.3.1 的 Encoder CUDA 1.0.0

本文件定义待联合签发的 Windows x64 契约。Encoder 已按 Manager 侧反馈的 dab9199 布局调整。未在 WORK 直接检出该提交。联调用本地未签发制品，正式发布仍需 Manager 真机安装验证。

## 注册与启动

Manager 的运行时定义和 ShadowEncoder 产品依赖白名单使用 `encoder-cuda`（显示名 Encoder CUDA），首版 `1.0.0`，仅接受托管来源。保留 `gpu-pytorch` 2.7.1 的现有绑定及优先级。独立 ID 允许两者共存，Encoder 不读取通用 GPU Python 或系统 PATH。不要覆盖 ShadowBuster 的环境。

[应用打包脚本](../app/scripts/package-manager.mjs) 声明以下 runtimeDeps。缺少可选项时仍要允许安装、启动应用及使用基础媒体功能。

| runtimeId | required | minVersion | 作用 |
|---|---|---|---|
| ffmpeg | true | 9.0.0 | FFmpeg、FFprobe 同版 9.x |
| onnx-dml | false | 1.24.3 | Real-ESRGAN、PP-OCRv3、抠图 |
| encoder-cuda | false | 1.0.0 | 五款 CUDA 超分 |

启动时沿用 `SHADOW_MANAGED_PRODUCT_ID=shadowencoder`、`SHADOW_MANAGER_EXE`、`SHADOW_RUNTIMES_MANIFEST` 及现有媒体、ONNX 导出。以下为清单片段示例，路径随用户和库位置变化。清单使用 UTF-8 无 BOM，两个 env 值均为绝对路径。进程若也收到对应变量，其值必须与清单一致。仅注入变量无法代替清单。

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

当前 Encoder 严格匹配 1.0.0。Manager 应保留此版本，更新前需双方验证兼容并同步调整版本门禁。设置页调用 `shadow-manager runtime install encoder-cuda` 或 `shadow-manager runtime repair encoder-cuda`，需要返回成功退出码和 JSON。安装后从 Manager 重启应用，重读导出并重做探测。

## 仅托管通用依赖

**原 d35cbcb0… 联调包废止，不得上传。** 原包带五款实现，标注仅供内部验证。1.0.0 首次上线前改为仅交付通用依赖。请移除 Manager 对 source-*、ready、kandinsky_image_sr 或 Triton 编译器的检查，保留 ROOT、PYTHON、清单和五层目录。不要向只读 payload 写入用户代码或下载内容。

```text
payload/
  LICENSE.txt
  encoder-cuda-1.0.0-packages.txt
  env/python.exe  python313.dll  python3.dll  LICENSE.txt  DLLs/  Lib/  include/  libs/  tcl/
  env/Lib/site-packages/torch/lib/torch_cuda.dll
  layers/{kandinsky,seedvr2,hypir,flashvsrplus,recavsr}/Lib/site-packages/
```

[分层清单](encoder-cuda-1.0.0-packages.txt)的每节列出相对路径和所有发行包精确版本。共享 Python 3.13.15 x64、PyTorch 2.11.0+cu128 与 NumPy 2.2.6。Kandinsky 层优先加载自身 NumPy 2.5.5。SeedVR2、HYPIR 使用 torchvision 0.26.0+cu128。Encoder 对比清单的每一行，检查关键依赖及 Torch、CUDA 12.8、设备可用性。Manager 应以包清单逐文件核对路径、大小和 SHA-256。Python 探针用 -I -B -X utf8，禁止写字节码。

## 应用按需获取

用户点击「下载」或「补全」后，Encoder 从 GitHub codeload 获取指定提交，写入各自模型目录下的 source-<commit>.zip。权重来自 Hugging Face 和上游配置仓库。ReCaVSR 额外从 PyPI 下载 triton-windows 3.6.0.post26 的 cp313 win_amd64 wheel。下载和校验路径均使用 [Rust 固定清单](../app/src-tauri/src/ai/cuda.rs)，包含 URL、大小和完整 SHA-256。已有权重逐个校验后复用。模型实现缺失计入模型下载状态，不影响运行时就绪。

| 目录 | 上游 | 固定提交 |
|---|---|---|
| kandinsky | kandinskylab/kandinsky-image-sr | 908daa1a26cf942b1ecb06a0b02cab5776e39bb6 |
| seedvr2 | numz/ComfyUI-SeedVR2_VideoUpscaler | f7362118d67db1045f4374428a0f5c814c7d0b7a |
| hypir | XPixelGroup/HYPIR | b61d107c6cef38f01a93c7833558869731cfa8c1 |
| flashvsrplus | OpenImagingLab/FlashVSR_Plus | b515ffc6dba57fdc9ad84c66cadd87d05f27590a |
| recavsr | kopperx/ReCaVSR | 304b01ea0a02e3510e93a0f136c2be76727f437c |

每个任务在独立进程中先校验文件，再对要解压的字节做 SHA-256 校验。仅在本次临时目录展开，不执行上游安装脚本，不往全局 Python 写文件。使用 -I -B -S -X utf8 运行，结束或取消由 Rust 清理临时目录。模型目录保留归档，下次可以离线复用。HYPIR 仅限非商业，使用者应先核对第 2、3 条对专有架构、权重等保留的权利，按需取得书面许可。详见[第三方声明](../THIRD_PARTY_NOTICES.md)。

## 构建和交接

以下操作均在新目录运行，使用干净提交、Windows x64、Python 3.11 以上和 Manager 认可的 shadow-pack。准备脚本从本机五套开发环境和 HYPIR pyvenv.cfg 指向的基础解释器复制依赖，逐个核对 wheel RECORD 并移除缓存、脚本、外部路径和 imageio-ffmpeg 中的 FFmpeg 7.1。清单不含模型代码、Triton 或提示张量。运行时声明见 [LICENSE 输入](encoder-cuda-NOTICES.txt)。开发机 RECORD 不等同于官方 wheel 来源签名，签发时保留上游归档摘要和许可核验记录。

```powershell
python -B scripts/stage-encoder-cuda.py "$dest\payload"
if ($LASTEXITCODE) { throw '准备失败' }
python -B scripts/verify-encoder-cuda.py "$dest\payload"
if ($LASTEXITCODE) { throw '探测失败' }
& $pack pack --product runtime-encoder-cuda --version 1.0.0 --package runtime --label 'Encoder CUDA' --input "$dest\payload" --license LICENSE.txt --commit (git rev-parse HEAD) --out "$dest\package" --split-mb 1400
```

1. 确认 Manager 0.2.7 已上线。以 ShadowManager/main 实际 registry 为准，核对 runtime-encoder-cuda-v1.0.0、consumers、envExports 和解压上限。应用 runtimeDeps 必须逐字段匹配，包括 purpose。不要覆盖管理员同步中的改动。
2. 用 Manager release-automation 的 emit-shadow-release、validate-release 和 stage-ingest 审计。按分片顺序重组，校验整包并执行 shadow-pack audit-archive。解压到新目录，再运行 python -B scripts/verify-encoder-cuda.py <payload> --manifest <package-manifest.json>。
3. 在隔离库做首次安装、校验、修复和回滚，兼测旧版应用升级、无 CUDA 和仅本机通用 Torch。先备份生产目录、签名和基线提交。禁止覆盖同名发布资产。
4. 先发布运行时三分片、shadow-release.json 和 SHA256SUMS.txt 至 shadowsreleases 的独立 tag。在 Manager main 精确指定仓库与 tag，stable、两个 exact 关闭，先 dry_run，后正式签发。回读验签并确认仅新增该运行时，sequence 加一。再发布应用 v2.3.1，使用 exact_app 和最新 expected_base，重复演练和正式核对。不手工编辑线上签名目录。
