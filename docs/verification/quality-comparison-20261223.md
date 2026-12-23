# 同源编码对比 · 2026-12-23

WORK，Windows x64，i7-13700KF。基于 e0892ab / 2.3.1 开发版，修复后协议 quality-nr-v1.2。只用合成素材。未校准，无人评，不作为交付门槛。

**四个视频编码的高档都胜过低档，但仅 AV1 逐档上升。音频中 MP3 和 Opus 反向排序，最低目标码率的 MP3 获得全组最高 PQ。** 有母版时优先看对齐后的保真度和听看片段。无参考分可提示复核，不能据此选编码器、自动压低码率或删掉母版。

[逐样本 CSV](quality-comparison-20261223.csv) · [Meta 浮点复核 CSV](quality-pq-20261223.csv) · [组件与许可](../manager-quality.md) · [抽检协议](../modules/quality.md)

![七种编码的三档原分与参考指标，数值见下表](quality-comparison-20261223.svg)

## 画面 · 13 个文件

同一 FFV1 参考，640×360、YUV420p、24 fps、216 帧、9 s，分形缩放、规则细线、移动文字、暗部和固定种子时变细噪声。GOP 上限 48。下表从低到高按码率排列。实测为文件字节 × 8 / 秒 / 1000，含容器。不同编码的 CRF 和文件码率均未配平。

| 编码器 | CRF | 实测 kb/s | DOVER++ Technical 原分 ↑ | 全帧 PSNR dB ↑ |
| --- | --- | --- | --- | --- |
| libx264 fast | 45 / 29 / 16 | 79 / 653 / 8848 | −0.16556 / −0.09899 / −0.11011 | 27.28 / 33.24 / 40.79 |
| libx265 fast | 45 / 29 / 16 | 41 / 691 / 6445 | −0.14843 / −0.09040 / −0.10150 | 27.96 / 33.69 / 39.87 |
| libvpx-vp9 cpu-used 4 | 58 / 34 / 18 | 132 / 2003 / 6455 | −0.11456 / −0.09856 / −0.10904 | 30.00 / 36.69 / 39.84 |
| libaom-av1 cpu-used 7 | 58 / 34 / 18 | 90 / 1109 / 2610 | −0.10161 / −0.08451 / −0.07725 | 30.54 / 36.58 / 39.30 |
| FFV1 参考 | 无损 | 34825 | −0.11320 | 自身 |

- 独立非商业工具，作者原始骨干与技术头严格载入 193+4 项。CPU FP32，种子 42，按显示帧 0、76、153 开始，每 2 帧取一帧，每段 32 帧。三段跨度并集 7.875 s。两次独立运行的 39 段原分、坐标与 PTS 均相同。每份结果走 Encoder 的 video::import、Scan::file 和技术头协议核验。FFmpeg PSNR 在全片与参考逐帧比较，不使用自比较 VMAF。
- 三档内每两档比较，主分与码率同向 9/12。12 个有损版本混合计算 Spearman ρ，原分对 PSNR 为 **0.441**，对文件码率为 **0.399**。三种编码中档高于高档，且全部高档高于参考。模型可能偏好压缩后的平滑纹理，这里没有单独消融噪声，无法判定成因。最高原分 AV1 CRF 18，最高 PSNR H.264 CRF 16，不能推出等码率优劣。

## 声音 · 17 个文件

同一 48 kHz、16 bit、双声道 PCM，12 s，分声道和声、分段音高、鼓点、短促宽带噪声和高次谐波。主矩阵目标 32 / 96 / 256 kb/s，保持 48 kHz 双声道。以 160000 与 32000 个有效点加权。SNR 为对齐解码后的全带宽双声道 10 log10(信号平方和 / 误差平方和)，不修正增益，相同采样点数，FLAC 零误差。它对延迟和相位敏感，不能替代听评。

| 编码 | 实测 kb/s | Audiobox PQ ↑ | 波形 SNR dB ↑ |
| --- | --- | --- | --- |
| AAC / m4a | 35 / 106 / 275 | 6.99302 / 7.51849 / 7.42941 | 7.28 / 15.17 / 24.47 |
| libopus / opus | 57 / 150 / 352 | 7.48994 / 7.45544 / 7.41811 | 12.52 / 19.03 / 20.37 |
| libmp3lame / mp3 | 32 / 96 / 257 | 7.67927 / 7.50744 / 7.43212 | 10.32 / 15.19 / 20.07 |
| PCM / FLAC | 1536 / 622 | 7.41812 / 7.41812 | 参考 / ∞ |

- 有损三档内配对同向 **2/9**。9 个版本汇总 ρ(PQ, SNR) = **−0.333**，ρ(PQ, 文件码率) = **−0.467**。三种 SNR 均随码率上升。MP3 32 的左声道频谱滚降均值仅 2884 Hz，PCM 为 9941 Hz。PQ 在该样本上偏高。Opus 实际文件码率明显超过目标，不能把这些点当等码率横评。
- 用 Meta 原始 safetensors 严格加载，核对 9 个有损版本及 PCM、FLAC 共 22 窗。相同 PCM 的官方浮点与 ONNX 逐窗最大绝对差 4.30×10⁻⁶ 以内。整轨先降混再用 torchaudio 重采样的最大逐窗差约 0.01525，各编码内排序不变。反转在官方实现下仍存在。两种处理的细小差异足以影响跨样本近似平局。
- 其余 6 个边界样本见下。模型只使用 16 kHz 单声道信号，复核声像、相位和高频请看原轨诊断。所有样本候选事件均为 0，未人工排除片段。

| 条件 | 原分与观察 |
| --- | --- |
| 48 kHz 单声道 | 7.41817，接近 PCM |
| 44.1 kHz 双声道 | 7.41815，接近 PCM |
| 8 kHz 双声道 | 7.46501，窄带仍高于母版 |
| 左右反相 | 相位均值 −0.99976，降混抵消，两窗均缺测，raw=null |
| AAC 96 恰好 10 s | 7.62829，仅 1 个完整窗 |
| PCM 10.001 s | 7.57301，1 ms 尾窗经 swresample 无输出，partial，仅统计前 10 s |

## 复现与修复

旧实现按输入时间定位，12 s AAC 96 两窗及恰好 10 s 的 AAC 均因样本不足缺测。本机从头解码得到 192000 点，输入 `-ss 0` 仅 191659 点，`-ss 10` 仅 31915 点。MP3 定位后第二窗起始波形也与连续解码有差异。改以该流实际解码样本为原点，按原采样率 atrim 起止样本，重置时间戳，再重采样与降混。AAC 两例分别恢复 160000+32000、160000。旧缓存隔离。极短空窗与反相抵消分别报告原因，不补造分数。代价是靠后的窗口可能重复解码前缀，长片 45 s 单窗超时风险待量化。

**范围和成本。** 28 份完整、1 份部分、1 份缺测。每个文件单独启动测试进程，强制复测，读隔离清单与真实 Manager 运行时。工具并行度最多 3，与部分音频任务重叠。独立视频进程墙钟 22.34–30.71 s，峰值 3296.6–3310.8 MiB。视频导入后的扫描 0.68–2.36 s。常规 12 s 有声音频扫描约 3.51–6.02 s，测试进程峰值约 691 MiB。50 ms 轮询 Windows 进程峰值工作集，不含 FFmpeg 子进程。CSV 的 process_ms 含启动、运行时指纹与图校验，scan_ms 为文件扫描，track_ms 为轨道，tool_ms 与 tool_wall_ms 分别为独立工具内部计时和整进程。w1–w3 为时段、有效点数、原分和可用的耗时。完整诊断保留在 diagnostics、cambi、events。空值表示不适用或缺测。

仅两份合成母版，配对共享输入，ρ 为描述统计，无显著性推断。未覆盖人声、实拍、HDR、VFR、长片、DML 与目标域盲测。建议在共同有效区间固定采样，先对齐参考，再看独立主分与诊断。不要把不同窗口时长、覆盖率或分数接近的结果强行排名。

## 复跑（PowerShell，仓库根）

采用 [锁定依赖](../../scripts/quality/requirements.txt)及[独立工具环境](../manager-quality.md)。只在确认相关条款和独立非商业用途后运行。实验目录须可信且隔离。本机已有 .tmp/quality-1223，下列脚本不下载任何内容。新机参照[构建与许可](../modules/quality.md)准备已验图、配置、原始权重、解压的 Meta 源码。独立目录另备作者固定修订 dover/models 的 head.py 与 swin_backbone.py、DOVER_plus_plus.pth（本次命名 video.verified）和完整许可通知。将 [独立测试驱动](../../scripts/quality/independent_technical.py) 放在这三件旁边，脚本核对摘要。没有作者源码、模型或 Python 随应用打包。

```powershell
$repo = $pwd.Path
$lab = "$repo\.tmp\quality-1223"
$out = "$repo\.tmp\quality-rerun-$(Get-Date -Format yyyyMMddHHmmss)"
$bench = "$repo\scripts\quality\compare.py"
$py = "$lab\fast\Scripts\python.exe"
$env:QUALITY_LAB = $lab
$env:SHADOW_RUNTIMES_MANIFEST = "$env:LOCALAPPDATA\THE SHADOW\Library\runtimes\registry.json"
$env:QUALITY_FF = Split-Path (Get-Content $env:SHADOW_RUNTIMES_MANIFEST -Raw | ConvertFrom-Json).runtimes.ffmpeg.env.SHADOW_RUNTIME_FFMPEG
$env:MPV_SOURCE = "$repo\mpv\win"
$env:PATH = "$env:MPV_SOURCE\64;$env:PATH"
& $py $bench video $out
& $py $bench audio $out
$env:DOVER_TOOL = "$lab\independent_technical.py"
$basePy = & $py -c "import sys;print(sys._base_executable)"
$env:PYTHONPATH = "$lab\upstream;$lab\fast\Lib\site-packages"
& $basePy $bench external $out --noncommercial
$env:PYTHONPATH = ""
$build = cargo test --manifest-path app/src-tauri/Cargo.toml --locked --no-run --message-format=json
$env:QUALITY_TEST = ($build | ConvertFrom-Json | Where-Object { $_.executable -and $_.target.name -eq "shadowencoder" }).executable
$env:QUALITY_BENCH_CONSENT = "cc-by-4.0+noncommercial"
& $py $bench scan $out
& $py $bench csv $out
Push-Location $lab
& $py "$repo\scripts\quality\check_pq.py" $out
Pop-Location
```

[比较脚本](../../scripts/quality/compare.py)写 comparison.csv、逐样本 JSON 与日志。[官方复核脚本](../../scripts/quality/check_pq.py)写 official.csv，same 与 torch 分别表示两种重采样。独立工具用实际 CPython 进程，避免只测到虚拟环境启动器。环境目录布局不同可改上述路径。每次使用空输出目录，封装时间或编码器差异可能改变摘要，必须重新生成对应 JSON。保留本次实验文件于 WORK 的 .tmp/compare-1223，不入 Git。
