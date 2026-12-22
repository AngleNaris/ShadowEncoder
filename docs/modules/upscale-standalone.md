# ShadowEncoder 独立超分选型与验收 · 2026-12-17

默认保留图片及视频 Real-ESRGAN 2×。可选图片模型有 Kandinsky ImageSR 2.0、SeedVR2 3B 和 HYPIR，可选视频模型有 FlashVSR+ Turbo 和 ReCaVSR FlashDecoder，默认输出 2×。各模型的可选倍率见[超分模块](upscale.md)。应用不连接 ComfyUI，不导入其节点，运行时不访问工作流、外部模型目录或在线描述服务。

五款的显存、内存、驱动、算力和磁盘门槛及安装步骤见[超分模块](upscale.md)。产品门槛只筛选有条件运行的机器，不能保证任意分辨率都能处理。下方保留上游配置与选型依据，实际固定版本以[安装脚本](../../scripts/install-upscale.ps1)和[权重清单](../../app/src-tauri/src/ai/cuda.rs)为准。

## 取舍依据

优先使用有原生倍率、可读本地权重、能在 Windows + CUDA 上独立运行且许可明确的实现。本次核查的五套官方发布均有 PyTorch 入口，未找到官方可直接交给现有 ORT 管线的完整 ONNX 或 TensorRT 引擎。扩散模型还需要条件编码、VAE、时序缓存或分块逻辑，仅替换权重无法复用 Real-ESRGAN 的 NCHW 输入输出约定。首期保留两套后端，避免把数 GB 的 CUDA 依赖带入默认安装。

### 图片

| 模型与来源 | 独立入口与依赖 | 许可、资源及决定 |
| --- | --- | --- |
| [Kandinsky ImageSR 2.0 官方代码](https://github.com/kandinskylab/kandinsky-image-sr/tree/908daa1a26cf942b1ecb06a0b02cab5776e39bb6) · [固定 BF16 快照](https://huggingface.co/kandinskylab/Kandinsky-ImageSR-2.0/tree/44f95143faaac940723baba66e82ad01e8f0cba7) | 官方 scripts/run_inference.py 或 KandinskyImageSRPipeline，原生 1×/2×/4×。PyTorch SDPA，Diffusers、Transformers、Accelerate、Safetensors、Pillow。使用本地目录和默认 2× 时间步、单块批次。上游支持 CPU，产品仅开放 CUDA BF16。 | 代码和模型 MIT，配套 FLUX.1-schnell VAE 为 Apache-2.0。五个文件合计 8,097,600,164 字节。官方公布的 H100 编译版 4× 峰值 9.35 GiB 不可直接套用到消费显卡。WORK 384²→768² 实测峰值 10,314 MiB。首选。 |
| [SeedVR2 原版](https://github.com/ByteDance-Seed/SeedVR) · [3B](https://huggingface.co/ByteDance-Seed/SeedVR2-3B) / [7B](https://huggingface.co/ByteDance-Seed/SeedVR2-7B) | 原版 torchrun projects/inference_seedvr2_3b.py 面向视频，含并行通信、FlashAttention 和 Linux Apex 安装步骤。图片优先试 [numz 独立 CLI](https://github.com/numz/ComfyUI-SeedVR2_VideoUpscaler#option-2-standalone-installation-without-comfyui) 的 inference_cli.py，支持无 ComfyUI 安装的图片模式。通过独立 CLI 的张量入口加载本地权重。 | 原版及 numz 代码为 Apache-2.0。原版 H100 视频数据不能当成图片门槛。numz 建议 12–16 GB 显卡按需使用 FP8、块交换或 VAE 分块。旧 [7B FP8 + FP16 VAE](https://huggingface.co/numz/SeedVR2_comfyUI) 约 8.74 GB，需另核对转换版权重及提示嵌入。选用 3B FP16，按短边计算目标，开启 VAE 分块及 CPU 卸载。 |
| [HYPIR](https://github.com/XPixelGroup/HYPIR) · [HYPIR_sd2.pth](https://huggingface.co/lxq007/HYPIR) · [SD 2.1 base 镜像](https://huggingface.co/sd2-community/stable-diffusion-2-1-base) | 官方 test.py 支持本地基座、提示目录、指定倍率和分块。Python 3.10、Torch 2.6、Diffusers 0.32.2、Accelerate 1.4 等旧依赖应单独隔离，先核对 RTX 50 系兼容性。已有清单约 6.2 GB。官方列举 T4 可运行，未给统一最低显存。 | 权重页标 Apache-2.0，但[仓库协议第 2、3 条](https://github.com/XPixelGroup/HYPIR/blob/main/LICENSE)保留神经网络权利、商用需另行授权，基座另受 Open RAIL++-M 约束。用户自行确认授权后从上游获取，应用和运行时不分发其实现或权重。仅本地加载，使用空提示，禁用外部自动描述。 |

### 视频

| 模型与来源 | 独立入口与依赖 | 许可、资源及决定 |
| --- | --- | --- |
| [FlashVSR+ 官方实现](https://github.com/OpenImagingLab/FlashVSR_Plus) · [Turbo / Base 权重](https://huggingface.co/ruchangyao/FlashVSR_plus) | python -m inference.run_stream 或 Python API。Linux、CUDA、Python 3.10、Torch ≥2.5 且 <2.8。优先 generic SDPA，后测 BSA / Triton。需 dit、lq_proj_in、TCDecoder 及源码附带的 posi_prompt。 | 代码和模型卡均标 Apache-2.0。官方未切块 4K 示例用 24 GB RTX 4090。先测 Turbo、解码间隔 4、缓存卸载，避免 auto 全片载入。输出高宽需为 128 的倍数，等比填充后裁回。普通 FlashVSR v1.1 非 Plus。 |
| [ReCaVSR 官方实现](https://github.com/kopperx/ReCaVSR) · [合并权重](https://huggingface.co/kopper/ReCaVSR) | Linux x86-64、Python 3.11–3.13、CUDA 13、Torch 2.10、Triton 3.6、Diffusers 0.37.1。inference.py 支持 2×、wavelet 和关闭编译。需 transformer、prompt、flashdecoder 与三个 JSON，Wan VAE 可选。 | 代码及该权重仓库为 Apache-2.0。[论文](https://arxiv.org/abs/2609.37831)在 A100 上测得 1080p 输出峰值 15.16 GB。WORK 留给应用的空间偏小，先以 31 帧低分辨率做兼容性验证。不可承诺 16 GB 下 4K。 |

这些上游没有为本项目的组合给出统一系统内存下限。权重文件大小、显存分配和进程工作集应分开记录。首期按 64 GB 主存、16 GB 显卡开发机验证，建议先留 16 GiB 可用主存做单图测试，视频卸载场景先留 32 GiB。这是测试预算，非最低要求。RGB 视频若全量转 FP32，1080p 每帧约 23.7 MiB，1,000 帧仅像素就约 23 GiB，必须分段。

## 参考参数与迁移边界

- 基线 338ff12 的 models.json 可追溯旧权重。ShadowStage 的 hypir-default-2x 包使用 2×、model_t 200、512 分块。seedvr2-upscale 包使用 7B FP8、FP16 VAE、seed 42、短边 1092，不能把固定短边当作通用倍率。
- recavsr-4k-wavelet 包使用 2×、wavelet、FlashDecoder 与 KV 卸载。老 MV 项目的 run_aggressive_bench.py 指定 FlashVSR+ Base、INT8 ConvRot、tiny、temporal_compression 4、decode_every 4。旧 ReCaVSR 的 INT8 ConvRot 也不是官方合并权重。未经加载器与量化核匹配验证，不把这两套 INT8 文件登记为官方权重。Topaz 不在本期依赖内。
- 旧资源仅作参数参考。WORK 的 ImageSR 文件经复制后与官方提交比对，三个配置的 Git blob ID、两个 Safetensors 的 LFS SHA-256 均匹配。运行时不再访问旧目录。新机器直接从 Hugging Face 固定提交下载。

## 独立进程契约

1. Rust 按媒体类型校验 ID，模型管理按固定相对路径逐个下载，旧文件先验哈希，缺失可补全。单文件临时写入再发布，整个包的文件齐全且长度匹配才显示已安装。执行时重新校验 SHA-256。只删除已登记文件。
2. 使用专用 Python 3.13 环境。直接启动基础解释器并指定 -I -S，显式注入专用 site-packages，避免取消时只结束 Windows 虚拟环境启动器。脚本随 Rust 编译嵌入，无监听端口。一次一个文件，退出即释放显存。
3. Rust 通过受控 FFmpeg 解码，stdin 传原始 RGBA，stdout 返回三个小端 u32（宽、高、峰值 MiB）和所选倍率的 RGBA 数据。日志走 stderr。两端校验尺寸，Rust 再校验字节数。OCR 在 CUDA 退出后执行，保护区与 Alpha 从原图插值，最后写入 PNG。任务锁、进度、取消、临时目录和防覆盖沿用现有实现。失败不替换成其他模型。
4. 数学库设为单线程。四款新增模型使用 Windows x64、Python 3.13、PyTorch 2.11.0 + cu128，各自隔离依赖。源码包、Torch 与使用的 Torchvision 轮子固定 SHA-256，主要依赖指定版本，未对全部间接依赖锁哈希。FlashVSR+ 超出上游 Linux 环境的 Torch 版本范围。ReCaVSR 使用 triton-windows 自带的编译工具，关闭整图编译，保留必要的 Triton 核。没有安装 WSL。
5. 按单卡 UUID 选择可用显存最多的达标设备。进程启动时再检查空闲显存，分配器预算为门槛加 1 GiB 和空闲量减 1 GiB 中的较小值。分配器不覆盖驱动、其他应用或所有 CUDA 开销。
6. 视频另开受控 FFmpeg 送 RGB24。FlashVSR+ 按 4 帧读取，使用通用注意力，补齐至 128 的倍数。ReCaVSR 按前缀与后续块分段，使用 FlashDecoder 与小波校色。按实际长度裁回尾段，两者均输出 RGBA，末尾附加小端 u32 峰值。Rust 以原 NUT 流逐帧匹配时间戳和保护区域，完成音轨、字幕、元数据复制和安全发布。单片保留时序状态，目前不做切镜重置。

## Windows 验收

设备为 RTX 5060 Ti 16 GB、驱动 581.80、64 GB 内存。使用小样本串行运行，峰值按 PyTorch 分配量记录，不代表整卡占用。[验收截图](../review-shots/standalone-five-20261217/)中 01–04 是实机桌面，05–06 使用 8 GB 模拟数据，仅验证下载禁用提示。尚需覆盖真实低显存设备、长视频、4K、切镜和变帧率。

| 模型 | 实测输入与输出 | PyTorch 峰值 | 单文件耗时 | 结果 |
|---|---|---:|---:|---|
| Kandinsky ImageSR 2.0 | 384² → 768² PNG | 10,314 MiB | 17.37 秒 | 通过 |
| SeedVR2 3B FP16 | 384² → 768² PNG | 6,929 MiB | 24.19 秒 | 通过 |
| HYPIR + SD 2.1 base | 384² → 768² PNG | 3,625 MiB | 19.49 秒 | 通过 |
| FlashVSR+ Turbo | 128² → 256² MKV，31 帧 | 3,819 MiB | 32.90 秒 | 通过 |
| ReCaVSR FlashDecoder | 128² → 256² MKV，31 帧 | 11,062 MiB | 30.20 秒 | 通过 |

以上是调试版在本机的单次测量，包含本地文件 SHA-256 校验、启动、推理、保护与写出。调试配置单独开启 sha2 优化。显存峰值取独立进程的 max_memory_allocated，不含 Rust 侧 OCR。未测发布版速度或画质评分。

- [样本脚本](../../app/tests/gpu_media_smoke.py)创建合成透明图和带音轨的移动画面，走 [Rust 实际渲染与发布流程](../../app/src-tauri/src/upscale/mod.rs)。图像检查尺寸、透明及半透明像素、保护区颜色。视频解码检查尺寸、帧数，核对排序后的 PTS 与逐包 AAC SHA-256。默认 Real-ESRGAN 图片及 256² → 512² 八帧视频回归也通过。
- 四款新增模型权重由本机 CLI 从固定地址分批取得、校验，五款均由 Rust 在运行前再次验证。最终状态均为硬件通过、文件已齐、环境就绪。桌面端实测了 ReCaVSR 下载取消，未在 GUI 重下五份完整模型。Rust 联网测试覆盖 ImageSR 配置，以及 HYPIR、ReCaVSR 配置的下载、补全、校验与删除。
- 另测了 SeedVR2、FlashVSR+ 在模型启动阶段取消，成品与临时输出均未残留。桌面实拍早于权重全部下载完成，安装状态以本次校验为准。
