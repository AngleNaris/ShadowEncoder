# 音画质量抽检（开发版）

详见[多编码实测与复跑](../verification/quality-comparison-20261223.md)和[Manager 质量组件契约](../manager-quality.md)。托管图优先且只读，未提供时仍可手动导入。托管下载和 Encoder 运行许可分开确认。DOVER++ 只接收独立结果。

## 使用

1. 在 Manager 准备 FFmpeg 9 和 FFprobe。音质模型还需要现有 `onnx-dml` 1.24.3 运行时。环境变更后从 Manager 重启应用。应用内 PQ 默认使用 CPU。独立视频工具可选 CPU 或 CUDA 12.8，见 [GPU 实测](../verification/quality-gpu-20261223.md)。
2. 在「检测 → 音画质量抽检 → 模型管理与许可 → 质量评测」分别查看来源、许可和指纹。音质可确认 CC BY 4.0 后导入已校验的 `pq-fp32-v1.onnx`。视频可确认独立非商业用途后导入对应媒体的技术头 JSON。两项均可撤销确认。扫描期间不联网、不安装环境、不上传媒体。
3. 添加文件或目录，处理选中或批量全部。可停止、重新评测、打开报告目录。在每条流展开诊断，复核黑场、冻结或静音。确认事故后仅排除该轨重叠区间的并集，撤销可恢复。音频按连续区间重切，视频丢弃跨事故段，需在独立工具重新取样才能补足。候选事件不扣分，持续失真保留。
4. 旧预设缺省 `qualityMode=off`，继续检查编码规范。抽检另存 `check` 预设，流程中只传递原素材，不按质量分流。转码、超分和转换不会自动触发评测。

CLI 和 API 复用桌面任务队列。先在桌面完成许可、模型导入及素材选择。下例各 ID 和修订号取自前一步返回值，轮询 `task show` 获取进度、摘要及 `outputPaths` 指向的 JSON。取消后可再次提交同一预设。

```text
shadowencoder-cli schema show check --json
shadowencoder-cli preset create --type check --name 本地抽检
shadowencoder-cli preset set ID qualityMode scan --revision N
shadowencoder-cli task start check --preset ID --scope selected --revision N
shadowencoder-cli task show TASK_ID --json
shadowencoder-cli task cancel TASK_ID
```

## 如何读报告

`quality-nr-v1.2`，JSON `schemaVersion=3`。逐流读取 `raw`，同一模型下越高越好，画质允许负数。只比较采样、预处理和有效区间一致的结果。模型输出不区分独立的空间分和时间分。未校准，百分制、等级、P5、扣分、交付分、合规和参考保真度留空。`verdict=review` 始终待复核，不做自动处置。任务完成仅表示处理结束。

| 状态 | 含义和处理 |
| --- | --- |
| measured | 计划窗口均有原分。核对覆盖、最低片段和事件 |
| partial | 部分窗口、轨道缺测或事件截断。查看逐轨原因与逐窗时间码 |
| unavailable | 未确认、缺模型、哈希异常、后端缺失或有效内容不足。确认许可、复验或重新导入，环境问题交 Manager 修复 |
| failed | 解码或文件处理失败。核对文件及 FFmpeg，其他可处理的轨道继续 |
| not_applicable | 没有对应轨，不计零分 |

应用数据根目录为 `%LOCALAPPDATA%\THE SHADOW\ShadowEncoder`，调试版为 `%LOCALAPPDATA%\com.shadowencoder.app.dev`。`quality/reports/<cacheKey>.json` 保留指纹、时间基、模型和协议、后端、用时、事件、采样和覆盖。旁边的 Markdown 为摘要。`quality` 还保存许可确认、外部结果和按媒体 SHA-256 标识的复核记录。缓存键包含内容摘要、协议、FFmpeg 与 FFprobe 摘要、复核记录、可用模型及外部结果状态。仅完整报告可命中。重新评测绕过缓存。撤销确认不删除已有历史报告。

FFmpeg 全轨诊断使用原始采样率和声道做响度、真峰、动态、频谱滚降及适用时的相位检测。黑场门限 0.2 s，冻结和静音门限 0.5 s。画面每 12 帧抽查模糊、块效应和信号统计。可用时在开头 12 s 每隔 96 帧抽查 CAMBI，最多 3 帧，同流送入 libvmaf 两端，仅保留色带风险，值越高风险越大。上述数值不能推导绝对色准、主观噪声或音画总分。

扫描在后台按文件、流和窗口串行处理。探测限 20 s，诊断每轨限 900 s，CAMBI 限 25 s，PCM 每窗限 45 s，ORT 单次推理限 90 s。每轨最多记录 2048 个候选，视频最多核对前 100 万帧的时间戳。长片仍要读文件算摘要并做全轨诊断，超时或范围外会缺测。

## Audiobox PQ 构建与修复

[Meta 官方权重](https://huggingface.co/facebook/audiobox-aesthetics/tree/9b1dd8e5df9af7216e836a98974fe3b82c56ded6)及[署名、修改和许可声明](quality-notices.txt)。[Manager 已提供签名的转换件目录](https://github.com/AngleNaris/shadowsreleases/releases/tag/model-audiobox-pq-fp32-v1)，也支持原同摘要离线件。只在隔离构建环境执行以下步骤，客户端不需要 Python。Windows x64、CPython 3.12、依赖见 [requirements.txt](../../scripts/quality/requirements.txt)。

1. 在独立空目录准备虚拟环境，安装上表锁定版本。人工审阅 [Meta 固定提交](https://github.com/facebookresearch/audiobox-aesthetics/tree/2618e9d451b456e9328b39495b5e6234678aa550)，将[对应归档](https://codeload.github.com/facebookresearch/audiobox-aesthetics/zip/2618e9d451b456e9328b39495b5e6234678aa550)保存为 `meta.zip`。以下 `$repo` 表示仓库绝对路径。
2. 确认许可后用 `python "$repo/scripts/quality/export_pq.py" --fetch-weights --accept-cc-by-4.0` 获取官方配置和权重。也可将已校验的原件放在当前目录。下载只用 HTTPS，临时文件通过长度与哈希校验后替换。
3. 运行 `python "$repo/scripts/quality/export_pq.py"`。离线复核输入摘要，严格加载 safetensors，固定掩码广播，比较四个测试窗与官方浮点输出。最大误差须小于 0.001 且排序一致。仅登记下表唯一图，连同 `pq-fp32-v1.NOTICE.txt` 保管。结果不符时先排查依赖与源文件，勿绕过摘要。

| 制品 | 字节 | SHA-256 |
| --- | ---: | --- |
| meta.zip | 738063 | `9ba7f5e0bcef92974e98e89942a33da38ffe31a5bd0a04e103fe670ccab47d67` |
| config.json | 492 | `0b8eabc5ced92cefed116a3aca8f1e59d2a33dc4d376b9e86dfb9c072e1d280d` |
| model.safetensors | 415472992 | `a5a3c2412649cc2384ec525ffd5180ce6c4778f43bed6108e0a1303de04d014e` |
| pq-fp32-v1.onnx | 387602601 | `72f3cc04d2b371632f9aba6cd802fb59051043578bb4e99af882c214804369a2` |

图使用 opset 17，FP32 `wav` 和有效位 `mask` 均为 `[1,1,160000]`，输出 `pq` 已在图内反归一化一次。每个连续区间从头切 10 s 窗，超出 12 窗则均匀取最多 12 窗含首尾。从首个解码样本按原采样率计算窗口的起止样本序号，避免 AAC 输入定位丢样。每窗先裁切，再由 FFmpeg swresample 转 16 kHz，各声道等权平均。尾窗补零加有效掩码，按有效采样点数加权。全零、降混抵消或解码不足的窗口不计分。不能用 PQ 评声像或 8 kHz 以上细节。

应用在可配置模型目录的 `audiobox-pq/fp32-v1/pq.onnx` 存放图。导入先校验临时文件，失败保留原件。每次开始任务复验，支持手动校验、重新导入和移除。以上导入和移除仅适用于自管目录。托管模型由 Manager 修复或移除。当前只有一个登记版本，修复用同版本已验离线件。以后升级另建版本目录并保留旧目录供旧构建回退。禁用第三方 INT8 替代。

## DOVER++ Technical 独立结果协议

Haoning Wu 等的[实现与 S-Lab 1.0](https://github.com/VQAssessment/DOVER/blob/f1ddc96215bc7fbcf8f315c65d47905f339c3419/LICENSE)限非商业用途，[作者权重卡](https://huggingface.co/teowu/DOVER/tree/841d2f90f8ed5e30e7d60213fd6b4354fd56b06c)标 MIT。独立使用者应保存原始版权、MIT 与 S-Lab 条款及免责，商业使用先联系权利人。主包不分发、不下载或执行独立工具和权重。只导入可信来源结果，格式和指纹校验无法证明第三方确实运行过模型。

每个视频流一个 UTF-8 JSON 对象，最大 256 KiB，不含额外字段。独立实现需复核以下内容。

- `protocol` 为 `dover++-technical-rgb7x7-32x2-fp32-v1`，`revision` 为 `f1ddc96215bc7fbcf8f315c65d47905f339c3419`，`sha256` 为 `DOVER_plus_plus.pth` 的 `7997cac660573daf54bd489cfc4d5d067ebd8bb32e68015e6ca155ae64972b9e`（239825542 字节）。
- `asset` 为媒体整文件小写 SHA-256，`stream` 为 FFprobe 的绝对流号。`tool` 与 `backend` 为非空版本说明字符串，`seed` 与 `elapsed_ms` 为非负整数。
- `segments` 含 1 至 3 段，按零起始帧号 `first` 严格升序。每段 `pts` 是从该流首个显示帧起算的 32 个秒数，取 `first + 0,2,…,62`，校验误差最多 0.1 ms。`xy` 是原显示尺寸 7×7 网格行优先排列的 49 个整数坐标对，每格宽高取整，每个 32×32 块完整落在格内，同段各帧共用坐标。
- RGB 按均值 [123.675,116.28,103.53] 和标准差 [58.395,57.12,57.375] 归一化，FP32 输入 [1,3,32,224,224]。只加载 technical_backbone 与 technical_head，`raw` 为技术头时空均值，三段等权。少段标部分，短边不足 224、少于 63 帧、PQ/HLG HDR 或时间戳不匹配时不报主分。

## 合成验证记录

WORK 单线程 CPU，FFmpeg 9。以下命令在独立测试目录生成两个样本。

```powershell
ffmpeg -nostdin -f lavfi -i 'testsrc2=size=320x240:rate=24:duration=12' -f lavfi -i 'sine=frequency=440:sample_rate=48000:duration=12' -vf "drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:enable='between(n,96,119)'" -af "asetnsamples=n=480:p=0,volume=enable='gte(t,2)*lt(t,3)':volume=0" -c:v ffv1 -threads 1 -c:a pcm_s16le test.mkv
ffmpeg -f lavfi -i 'sine=frequency=880:duration=2:sample_rate=44100' -f lavfi -i 'anullsrc=r=48000:cl=stereo:d=2' -map 0:a -map 1:a -c:a pcm_s16le two.mka
```

在仓库设置 `QUALITY_LAB` 指向该目录，沿用项目的 MPV 与 Manager 环境。运行 `cargo test --manifest-path app/src-tauri/Cargo.toml --locked quality:: -- --include-ignored --skip pq_directml_matrix` 验证缺测、复核与缓存。确认许可并备好 `pq-fp32-v1.onnx` 和该样本对应的 `tech.json` 后，设 `QUALITY_REAL=1` 运行真实路径。测试只写隔离目录。重新封装导致文件摘要改变时需重新生成外部结果。

- 12 s 样本出现黑场及冻结 4–5 s、静音约 2–3 s，响度 −21.9 LUFS，真峰 −18.1 dBTP。候选均未确认。
- 视频种子 42，起帧 0、112、225，原分 −0.126539、−0.155152、−0.137945，平均 −0.139879，覆盖 7.875 s。独立工具运行 20.96 s，峰值工作集 3282 MiB。另用未改动的作者骨干和技术头复跑，PyTorch 2.7.1、torchvision 0.22.1、timm 1.0.15、einops 0.8.2，严格加载 193+4 个状态项，逐段时间、坐标和分数相同。
- 音频 160000 与 32000 个有效采样点分别得到 7.091374 和 7.058657，合计 7.08592，用时 3.251 s。官方浮点实现同 PCM 得 7.085921，改用官方重采样得 7.091584。导出四窗 MAE 0.00000453、P95 0.00000801、最大 0.00000858，无排序翻转。双音轨样本有声轨 7.56770，静音轨缺测。
- 首文件扫描含视频结果核验共 3.728 s。整个 Rust 测试含模型导入复验、缓存和第二个样本共 9.24 s，峰值工作集 693 MiB。Windows 每 50 ms 采集主进程工作集，不含 FFmpeg 子进程。以上均为单次小样，不能推断长片性能、跨域有效性或发布等级。

将评分用于自动放行前，还需按母版做目标域盲测及校准，并补测长片、P50/P95 和跨设备一致性。当前不提供 FR VMAF、ViSQOL、自动跨版本配对或质量门禁。无需新增 Manager runtimeDep。
