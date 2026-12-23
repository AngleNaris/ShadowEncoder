# 质量评测 GPU 实机复核 · 2026-12-23

[逐段与逐窗数据](quality-gpu-20261223.json) · [CPU 矩阵和适用边界](quality-comparison-20261223.md) · [安装契约](../manager-quality.md)

WORK，Windows x64，NVIDIA GeForce RTX 5060 Ti，驱动 581.80，可见显存 16311 MiB，FFmpeg/FFprobe 9.0。仅使用 `8373fdc` 对应合成样本和已验本地模型。结论限定于该机、这批输入和指定版本。

| 路径 | 实测 | 对照 CPU 最大绝对差 | 结果 |
| --- | --- | ---: | --- |
| DOVER++ Technical CUDA 12.8 FP32 | 参考片 + H.264、HEVC、VP9、AV1 各 3 档，共 13 片 39 段 | 1.192093 × 10⁻⁷ | 每片都经过 Encoder Rust 导入，分段起点、PTS、坐标一致，三段均分排序一致 |
| Audiobox PQ FP32，ORT 1.24.3 DirectML | 17 件 33 窗，30 窗计分 | 4.768372 × 10⁻⁶ | 与 CPU 同样跳过反相 2 窗和不足长尾窗 1 个。ORT 跟踪有 30 个 DML 节点事件，CPU 节点事件为 0 |

- 判据为逐段或逐窗绝对误差 < 0.001，视频还核对绑定信息和排序，音频核对样本数、状态和缺测位置。音频走应用的解码、重采样、计分和聚合函数，仅测试中指定 DirectML 会话。生产 PQ 仍用 CPU。后端一致性不能解决原矩阵中模型对某些重压缩样本给高分的问题。
- 视频工具内部计时中位 6.983 s（5.925–10.305 s），另计 Encoder 导入与诊断中位 1.049 s。PyTorch 峰值已分配显存 2817304064 B，不含驱动和其他进程。音频有分窗口耗时中位 159 ms。单次计时，不能当作端到端性能承诺。
- 两次独立 CUDA 运行均用 PyTorch 2.7.1+cu128、torchvision 0.22.1+cu128，关闭 TF32。首轮使用本机同版依赖副本，复核使用从锁定文件新展开的嵌入环境，两轮 39 个 CUDA 原分完全相同。JSON 留复核轮。CPU 矩阵沿用原实验，另在新 CPU 环境跑参考片，三段与原 CPU 值完全相同，工具用时 28554 ms。

## 配方审核边界

- [配方](../../app/dover-runtime.json) 交接版 SHA-256 `16bbe0dcabb0d7dbe8a2c9dfe119b7342f73695dd0b8d2c71e484b16d13aa0af`。全矩阵执行时为 `72030ffab0f35178242d49be02d4ccba62f314ca7b1093d888ce00b51a854b08`，定稿仅去掉声明末尾一个空行并更新对应长度和摘要，运行文件完全相同。CPU 与 CUDA 均从已校验缓存独立展开并实跑，CPython 3.12.10 x64，每套 26 个 wheel，检查 29 条生效依赖约束。驱动、声明、作者脚本和权重均核对指纹。未确认用途、权重不匹配、在 CPU 环境请求 CUDA 均被拒绝。截短及等长篡改缓存均在创建候选目录前失败。
- CUDA torch 轮包直连未完成。用本机同版文件及上游原始分段恢复，首次候选摘要不符，未用于部署。最终整包与官方索引长度 3273024349 及 SHA-256 `2bb8c05d48ba815b316879a18195d53a6472a03e297d971e916753f8e1053d30` 完全一致才使用。权重复用本机已验文件。此实验未验 Manager 从零下载、续传、签名、确认界面、修复、回滚和移除。
- 配方仅供非商业隔离验收，正式目录仍禁用。待 Manager 核对来源及许可、完成上述流程和 PQ 发布物审核。另有 [Encoder CUDA 1.0.0 门禁](../manager-encoder-cuda.md)，本机尚无该注册项。质量 GPU 实测不能代替五个超分模型的环境验收。

## 复跑

在受信仓库根目录打开 PowerShell。按[原实验](quality-comparison-20261223.md)生成同批媒体、CPU 的 `.tech.json` 和 `.report.json`。沿用该实验的 `$py`（3.12）、`$lab`、`$out`、`QUALITY_FF`、mpv 路径和 Manager 运行时清单。先单独跑无模型注入的普通单测，手动导入测试假设 Manager 未注入图。再设置下列变量，仅在已接受对应许可后运行。`$cache` 为隔离验收目录，按锁中 filename 准备 Python、工具和 wheel 原件，生产缓存仍按摘要索引。`$run` 每次使用新目录。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$cache = "$lab\verified-cache"
$run = (New-Item -ItemType Directory -Path "$lab\verify-$(New-Guid)").FullName
$env:SHADOW_DOVER_WEIGHTS = "$lab\video.verified"
$env:HF_HUB_OFFLINE = '1'
$env:OMP_NUM_THREADS = $env:MKL_NUM_THREADS = $env:OPENBLAS_NUM_THREADS = '1'
& $py -B scripts/quality/test_dover_recipe.py
foreach ($id in 'dover-technical-cpu','dover-technical-cu128') {
  & $py -B scripts/quality/verify_dover_recipe.py --noncommercial --profile $id --cache $cache --payload "$run\$id" --weights $env:SHADOW_DOVER_WEIGHTS
}
$cpu = "$run\dover-technical-cpu"
& "$cpu\env\python.exe" -I -B "$cpu\tool\independent_technical.py" --noncommercial --device cpu "$out\ref.mkv" "$run\cpu.json"
$build = cargo test --manifest-path app/src-tauri/Cargo.toml --locked --no-run --message-format=json
$env:QUALITY_TEST = ($build | ConvertFrom-Json | Where-Object { $_.executable -and $_.target.name -eq 'shadowencoder' }).executable
$env:QUALITY_BENCH_CONSENT = 'cc-by-4.0+noncommercial'
$env:SHADOW_DOVER_ROOT = "$run\dover-technical-cu128\tool"
$env:SHADOW_DOVER_PYTHON = "$run\dover-technical-cu128\env\python.exe"
& $py -B scripts/quality/verify_dover.py --noncommercial $out "$run\cuda.json"
$env:QUALITY_DML_MATRIX = $out
$env:SHADOW_MODEL_AUDIOBOX_PQ = "$lab\pq-fp32-v1.onnx"
& $env:QUALITY_TEST --ignored --exact quality::audio::tests::pq_directml_matrix --nocapture
```

复核 `cpu.json` 与 `ref.tech.json` 各段 raw、`cuda.json` 13 行及 `PQ_MATRIX` 的窗口和实际执行提供程序。任何缺件、误差超限、导入失败、设备不符或缺少探针输出均停止验收。Manager 另需在干净机器从受信目录开始，逐项演练断网、缓存损坏、恢复旧版本和撤销许可。
