<!-- starcode:context-document
{
  "schemaVersion": 1,
  "id": "module-media-pipeline",
  "title": "模块规格：音视频编解码与媒体处理管线",
  "applicability": {
    "modules": [
      "media-pipeline"
    ],
    "paths": [
      "app/src/components/tabs.tsx",
      "app/src/components/OutputSettings.tsx",
      "app/src/lib/ffmpeg.ts",
      "app/src/lib/outputNaming.ts",
      "app/src/lib/outputDimensions.ts",
      "app/src-tauri/src/main.rs"
    ]
  },
  "dependsOn": [
    "ffmpeg-runtime"
  ],
  "sections": [
    {
      "id": "scope",
      "title": "模块职责与覆盖范围",
      "global": true
    },
    {
      "id": "contracts",
      "title": "后端 Tauri 命令与数据契约",
      "global": true
    },
    {
      "id": "runtime-process",
      "title": "运行时解析与子进程规范",
      "global": false
    },
    {
      "id": "known-issues",
      "title": "已知问题与技术债",
      "global": false
    }
  ]
}
-->

<!-- starcode:section scope -->
# 模块规格：音视频编解码与媒体处理管线（Media Pipeline）

> 对应核心代码：[app/src/components/tabs.tsx](../../app/src/components/tabs.tsx)、[app/src/components/OutputSettings.tsx](../../app/src/components/OutputSettings.tsx)、[app/src/lib/ffmpeg.ts](../../app/src/lib/ffmpeg.ts)、[app/src/lib/outputNaming.ts](../../app/src/lib/outputNaming.ts)、[app/src/lib/outputDimensions.ts](../../app/src/lib/outputDimensions.ts)、[app/src-tauri/src/main.rs](../../app/src-tauri/src/main.rs)

---

## 1. 模块职责与覆盖范围

本模块承载 ShadowEncoder 除 DIT 与超分以外的全部核心音视频处理能力，覆盖左侧导航「批量」3 项与「工具」6 项：

| 功能键 | 导航标签 | 接受输入类型 | 核心能力说明 |
| --- | --- | --- | --- |
| `encode` | 转码 | 视频 + 音频（`isAudioVisualPath`） | 支持 H.264 / H.265 / AV1 / VP8 / VP9 / ProRes / DNxHR / MJPEG / FFV1 / 流复制（`copy`）及纯音频格式；支持 CRF / 固定码率 / 目标文件大小 / 2-pass / 调优风格 / 缩放模式（原尺寸、固定宽高、长边、短边）；支持接收流程预处理 `ScriptPlan` 单遍合并编码 |
| `mix` | 混音 | 视频 + 音频（`isAudioVisualPath`） | EBU R128 响度标准化（开关联动参数）与动态压缩，保留视频流 |
| `check` | 检测 | 视频（`isVideoPath`） | 对照目标编码预设检查分辨率、帧率容差、码流编码格式（映射编码器实现名至标准格式名如 H.264/HEVC/AV1）、目录递归扫描、中间黑帧检测 |
| `alpha` | 透明通道 | 视频（`isVideoPath`） | 将上半 RGB + 下半 Alpha 分屏视频合成为带 Alpha 通道的 ProRes 4444（`.mov`），支持保持原帧率或自定义帧率 |
| `shot` | 截图 | 视频（`isVideoPath`） | 按时间点与播放器裁剪区导出单帧，支持多图片格式及对应质量/压缩参数 |
| `sequence` | 序列帧 | 视频（`isVideoPath`） | 按时间范围或完整时长（`fullDuration`）导出 JPEG / PNG（含压缩级别）/ WebP / TIFF / BMP 图片序列 |
| `clip` | 截取 | 视频（`isVideoPath`） | 按时间范围 + 裁剪区引用转码预设导出 MOV / MP4 片段 |
| `gif` | GIF | 视频（`isVideoPath`） | 优先走静态内置 **Gifski 1.34.0**（RGBA 帧管线 + `gifsicle` 特性，保透明不花屏），提供 `optimized`（智能）/ `compact`（体积优先）/ `aggressive`（极限压缩）三档策略；异常时自动回退 FFmpeg 调色板管线 |
| `webp` | WebP | 视频（`isVideoPath`） | 按区间、裁剪区与质量参数导出 WebP 动图 |

---

<!-- starcode:section contracts -->
## 2. 后端 Tauri 命令与数据契约

### 2.1 核心媒体执行命令（`app/src-tauri/src/main.rs`）

- 媒体处理：`transcode`、`mix`、`check`、`compose_alpha`、`screenshot`、`export_gif`、`export_webp`、`export_image_sequence`、`export_segment`
- 探测与辅助：`get_video_info`（解析 `ffprobe` JSON，含旋转元数据 `side_data_list.rotation` / `tags.rotate` 引起的 90°/270° 宽高交换校正及 Alpha 像素格式识别）、`preview_frame`、`read_media_file`、`probe_path`
- 任务控制与系统交互：`cancel_ffmpeg`（全局取消当前运行中的子进程树）、`open_path`、`open_url`、`open_output_directory`、`update_check`（查询 GitHub Release）

### 2.2 统一输出路径与命名契约（`OutputOptions`）

前后端共享 `OutputSettings` / `OutputOptions` 契约，保证界面预览、直接执行、DIT 流程与 Agent CLI 命名完全一致：

```ts
type OutputMode = 'source' | 'rename' | 'subdir' | 'fixed' | 'fixedRename' | 'subdirRename';
interface OutputOptions {
  mode: OutputMode;
  nameTemplate: string;    // 保留源文件名中的点号（如 red.v1.v2）
  subdirectory: string;    // 仅允许简单相对路径，拒绝越权穿越
  directory: string;
  presetName: string;
  resolution?: string;     // 如 1920x1080 / long1920 / orig / audio
  fpsLabel?: string;       // 如 25fps / orig / audio
  codecLabel?: string;     // 如 H264 / H265 / AV1 / ProRes / copy
  bitrateLabel?: string;   // 如 CRF23 / 5Mbps / 10MB / copy
  uniqueName?: boolean;    // 显式为 true 时在解析路径时就预留唯一名称
}
```

- **同名输出与覆盖边界（按源码实装）**：
  - **源文件与成品保护** — 普通 GUI 仍拒绝直接写回原文件。Agent 等显式启用 `uniqueName` 的调用在路径解析时避让同名文件。其余单文件编码和导出在创建输出前进行避让，追加 `_2`、`_3` 等序号。
  - **单文件写入** — `MediaOutput` 用 `create_new` 独占新文件。仅成功写出非空文件才保留，正常报错或取消时清理本次创建的文件并释放路径预留。写入期间目标文件可见，不提供断电恢复。
  - **封装与检测** — 转码由输出扩展名推断封装。检测按至少 99% 黑像素识别黑帧，只统计前后都有非黑帧的区间。检测异常写入警告。
  - **无 `_se` 默认后缀**：v2.2.1 起转码默认不再追加 `_se` 后缀。
- **文件名净化**：`sanitize_filename_component` 统一过滤非法路径字符与控制字符，`ensure_simple_relative_dir` 阻止 `..` 或绝对路径注入子目录字段。

### 2.3 进度与日志事件契约

- `Progress`：`{ percent, file_percent, file_index, file_count, fps, detail, time_seconds, source_path? }`
- 转码启动时依次显示素材整理、媒体信息读取、输出准备和编码进度。读取单个文件时长超过 30 秒会停止该次探测、记录失败并继续下一项，取消任务会停止探测和后续处理。FFmpeg 已报告帧数但尚无有效时间戳时只更新帧数提示，不推算百分比。
- `TaskLogEvent`：`{ kind: 'line' | 'file_start' | 'file_end' | 'summary', queueIndex?, queueTotal?, filename?, sourcePath?, stage?, tone?: 'normal'|'pass'|'warn'|'fail'|'muted', message }`

---

<!-- starcode:section runtime-process -->
## 3. 运行时解析与子进程规范

1. **FFmpeg / FFprobe 解析顺序（`resolve_media_program`）**：
   - Windows 下优先读取绝对路径环境变量 `SHADOW_RUNTIME_FFMPEG` / `SHADOW_RUNTIME_FFPROBE`（用于 THE SHADOW Manager 共享运行时互操作）；
   - 其次检查当前可执行文件同目录的 `ffmpeg.exe` / `ffprobe.exe`；
   - 调试构建再检查仓库 `ffmpeg/win`，最后按顺序检查 `PATH` 中的绝对目录。每个程序分别用 `-version` 校验名称和主版本（运行时至少 8），缓存首个匹配结果。缺少合格工具则启动失败，替换运行时后需重新启动应用。
   - 窗口内并行媒体命令共享停止信号，最后一个命令退出后释放。前端等待停止请求返回后才开放下一轮，转码全败会反馈失败，部分成功保留已有输出。
   - Blob 预览回退使用二进制 IPC，上限 64 MiB。原生 mpv 与 asset 流式路径不受该限制。
2. **无窗口执行**：所有媒体子进程必须经 `media_command` 启动，Windows 统一传入 `CREATE_NO_WINDOW`，防止闪现黑框（配有防回归测试 `app/tests/mediaProcess.test.mjs`）。
3. **版本门禁**：分发输入固定校验 FFmpeg 9.x（详见 [docs/ffmpeg.md](../ffmpeg.md) 与 `app/tests/verifyFfmpeg.test.mjs`）。

---

<!-- starcode:section known-issues -->
## 4. 已知问题与技术债

- `app/src-tauri/src/main.rs` 体量已达 ~6,293 行，集合了全部转码/混音/检测/GIF/DIT/路径工具与探针逻辑，后续适合按领域拆分为独立 Rust 子模块（`media_runner.rs`、`output_path.rs`、`dit_backup.rs`、`probes.rs`）。
- 前端 `app/src/components/tabs.tsx`（~156 KB）承载多个 Tab 与通用 `TaskRunnerProvider`，后续可按 Tab 拆分并配合路由/懒加载以消除 Vite 单 chunk 超过 500 kB 的构建警告。
