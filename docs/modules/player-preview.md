<!-- starcode:context-document
{
  "schemaVersion": 1,
  "id": "module-player-preview",
  "title": "模块规格：原生 libmpv 预览与帧级交互",
  "applicability": {
    "modules": [
      "player-preview"
    ],
    "paths": [
      "app/src/components/VideoPlayer.tsx",
      "app/src/lib/modalLayer.ts",
      "app/src-tauri/src/mpv_player.rs",
      "app/src-tauri/src/mpv_windows.rs",
      "app/src-tauri/src/mpv_gpu.rs"
    ]
  },
  "dependsOn": [
    "visual-spec"
  ],
  "sections": [
    {
      "id": "architecture",
      "title": "模块职责与架构",
      "global": true
    },
    {
      "id": "commands",
      "title": "Tauri 命令契约",
      "global": false
    },
    {
      "id": "interaction-overlay",
      "title": "关键交互与层级防遮挡契约",
      "global": true
    },
    {
      "id": "build-verification",
      "title": "构建依赖与验证边界",
      "global": false
    }
  ]
}
-->

<!-- starcode:section architecture -->
# 模块规格：原生 libmpv 预览与帧级交互（Player & Preview）

> 对应核心代码：[app/src/components/VideoPlayer.tsx](../../app/src/components/VideoPlayer.tsx)、[app/src/lib/modalLayer.ts](../../app/src/lib/modalLayer.ts)、[app/src-tauri/src/mpv_player.rs](../../app/src-tauri/src/mpv_player.rs)、[app/src-tauri/src/mpv_windows.rs](../../app/src-tauri/src/mpv_windows.rs)、[app/src-tauri/src/mpv_gpu.rs](../../app/src-tauri/src/mpv_gpu.rs)

---

## 1. 模块职责与架构

本模块提供低延迟、高格式兼容度的本地视频预览体验（支持 ProRes、MKV、HEVC、AV1、含 Alpha 通道素材等浏览器 `<video>` 无法原生解码的格式），支撑截图、序列帧、截取、GIF、WebP、透明通道及超分等工具页的视觉定位与裁剪框选。

```mermaid
flowchart LR
  VP["VideoPlayer.tsx<br/>时间轴 / 步进 / 裁剪框 / 弹窗感知"] -->|player_* Tauri IPC| STATE["MpvState<br/>PlayerWorker Map (per instance)"]
  STATE -->|channel| WORKER["Dedicated mpv Worker Thread<br/>libmpv2::Mpv"]
  WORKER -->|Windows| WIN["mpv_windows.rs<br/>Native GPU Surface (无回退)"]
  WORKER -->|Linux| LIN["mpv_gpu.rs<br/>GTK3 OpenGL Surface<br/>(失败交前端 WebView/Blob)"]
  WORKER -->|Other OS (macOS等)| FRAME["cpu-bridge<br/>Base64 Frame (320-1280px)"]
```

- **线程隔离**：每个 `VideoPlayer` 实例拥有独立的 `PlayerWorker` 线程独占 `libmpv2::Mpv` 上下文，通过 `mpsc` 通道收发同步控制指令，避免阻塞 Tauri 主线程与 UI 渲染。
- **平台呈现与回退策略（按 `mpv_player.rs` 与 `VideoPlayer.tsx` 实装）**：
  - **Windows**：主窗口启动时通过 `install_gpu_surface` 安装原生 GPU 子表面（`mpv_windows.rs`，`renderer: "gpu"`），并通过 `SELECTION_OVERLAY_ID = "9173"` 通道同步裁剪/选区覆盖层；依赖 `mpv/win/64/libmpv-2.dll` 与编译期 `mpv.lib`（由 `MPV_SOURCE` 指向）。**原生 GPU 预览不可用时，前端 `requiresNativeGpuPreview()` 明确阻止低性能 WebView/Blob 回退并报错，也不会回退到 Base64 抓帧桥接。**
  - **Linux**：优先复用 Tauri/Wry 的 GTK3 宿主创建 OpenGL 原生 GPU 表面（`mpv_gpu.rs`）；不可用时后端**明确不使用**旧截图/Base64 桥接（避免 4K 帧引发多兆 CPU/IPC 复制），返回错误并交由前端走 WebView/Blob 回退播放。
  - **其他平台（非 Windows / Linux，如 macOS）**：仅在 `#[cfg(not(any(target_os = "linux", target_os = "windows")))]` 分支启用 `renderer: "cpu-bridge"` 抓帧桥接（宽度限制在 `320`–`1280px`，默认 `960px`），**并非 Windows/Linux 的通用降级路径**。

---

<!-- starcode:section commands -->
## 2. Tauri 命令契约（12 个播放器命令）

全部注册于 `app/src-tauri/src/main.rs`：

| 命令名 | 职责 |
| --- | --- |
| `player_init` / `player_destroy` | 创建或销毁指定播放器实例及其专属 mpv worker 线程 |
| `player_load` | 装载媒体文件路径（加载就绪超时 `15s`，空闲宽限 `500ms`） |
| `player_play` / `player_pause` / `player_toggle` | 播放控制与状态切换 |
| `player_seek` | 精确跳转至目标时间戳（秒） |
| `player_step` | 逐帧步进（`forward` → `frame-step`，`backward` → `frame-back-step`） |
| `player_set_volume` | 调整播放音量 |
| `player_status` | 查询当前时间、总时长、播放态、帧率与尺寸状态 |
| `player_frame` | 在非原生表面模式下按目标宽度提取当前帧 |
| `player_set_surface` | 同步 DOM 预览容器的窗口坐标、宽高、可见性与裁剪选区几何信息至原生 GPU 表面 |

---

<!-- starcode:section interaction-overlay -->
## 3. 关键交互与层级防遮挡契约

1. **弹窗层级防穿透（`modalLayer.ts` + `VideoPlayerVisibilityProvider`）**：
   - 因 Windows 原生 GPU 播放表面位于 WebView 层级之上，任何模态弹窗（设置、更新、预设管理、素材选择器等）打开时**必须**调用 `useModalLayerRegistration()`；存在活动弹窗时前端自动隐藏原生播放表面，弹窗全部关闭后恢复展示。
2. **几何边界与裁剪对齐**：
   - v2.2.2 已修复原生表面相对播放器左边框溢出 1px 的边界对齐问题；窗口缩放、三栏拖拽（`ResizeHandle`）及右栏完全收缩（v2.2.6 修复）时必须同步更新 `player_set_surface`。
3. **裁剪框与比例联动**：
   - 截图、截取、GIF、WebP 与超分（视频固定文字区）共用裁剪/框选坐标模型，支持自由比例、固定预设比例（`1:1`、`4:3`、`16:9`、`9:16` 等）及自定义 `W:H` 比例。

---

<!-- starcode:section build-verification -->
## 4. 构建依赖与验证边界

- **本地开发依赖**：`mpv/win/64/` 目录需放置匹配的 64 位 `mpv.lib` 与 `libmpv-2.dll`（`app/dev-tauri.bat` 自动检查并设置 `MPV_SOURCE`）。
- **打包校验**：`--shadow-self-test --json` 通过 Win32 `LoadLibraryW` 实测分发目录内 `libmpv-2.dll` 可正常加载。
- **测试边界**：
  - 帧步进前端纯逻辑由 `app/tests/playerFrameStep.test.mjs` 覆盖。
  - Rust 原生 `libmpv` 真机冒烟分为两套独立环境变量触发，默认均不自动运行：
    - `SHADOWENCODER_MPV_SMOKE_FILE`：用于 `mpv_player.rs` 中带 `#[ignore]` 标记的离线帧提取单元测试（可配合 `SHADOWENCODER_MPV_SMOKE_FRAME_WIDTH`、`SHADOWENCODER_MPV_SMOKE_INTERLEAVE_COUNT`）。
    - `SHADOWENCODER_MPV_GPU_SMOKE_FILE`：用于 `debug` 构建启动应用时在 `main.rs` 触发的原生 GPU 表面冒烟（配合 `app/test-player-gpu.ps1` 与可选 `SHADOWENCODER_MPV_GPU_SMOKE_EXIT`）。
