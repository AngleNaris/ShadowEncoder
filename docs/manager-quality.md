# Manager 与 Encoder 的质量组件接口 v1

2026-12-23，Windows x64 开发契约。Encoder 已实现只读发现和验证。Manager 工作项待接入，未变更线上目录。应用目录的 [runtime-deps.json](../app/runtime-deps.json) 继续生成 runtimeDeps。另将 [quality-models.json](../app/quality-models.json) 作为 Manager **受信目录配置输入**，由 Manager 代理同步到其产品目录模型选项，按 productId 和 id/version 匹配。该文件不属于运行时注册表，也不会自动随现有打包器发布。不要直接从用户可编辑的模型清单读取下载地址或运行命令。

## 运行环境与组件边界

| 项目 | Manager 准备 | Encoder 消费 |
| --- | --- | --- |
| ffmpeg，必需 | 9.x 同版 ffmpeg/ffprobe，沿用 SHADOW_RUNTIMES_MANIFEST 和 SHADOW_RUNTIME_FFMPEG、SHADOW_RUNTIME_FFPROBE | 探测、诊断、取样。PATH 不参与正式版选择 |
| onnx-dml，选装 | 当前精确匹配 1.24.3、source=managed、同目录 onnxruntime.dll 和 DirectML.dll，清单 env 为 SHADOW_RUNTIME_ONNX_DLL 与 SHADOW_RUNTIME_DIRECTML_DLL，若同时导出变量则必须一致 | PQ 使用 ORT CPU。两 DLL 都需要。缺失时其他功能仍可用 |
| audiobox-pq / fp32-v1 | 用户选择质量组件时联选上项，另存 387602601 B 图及 NOTICE | 只读本机 ONNX，独立确认 CC BY 4.0。无需 Python 或 CUDA |
| dover-plus-plus-technical / 841d2f90-technical-v1 | 仅独立非商业工具可选项。经明确确认后从[作者源](https://huggingface.co/teowu/DOVER/tree/841d2f90f8ed5e30e7d60213fd6b4354fd56b06c)拉取或选本地 239825542 B 权重，保留版权、MIT 与 [S-Lab 1.0](https://github.com/VQAssessment/DOVER/blob/f1ddc96215bc7fbcf8f315c65d47905f339c3419/LICENSE) 条款、免责及用途限制，不镜像、不捆绑。商业场景停用并联系作者 | 仅通过[已有协议](modules/quality.md)手动导入绑定媒体摘要、流、坐标及 PTS 的 JSON。不要注入权重或执行路径，不自动扫描结果目录 |

`dover-technical-cpu` 仅是 Manager 独立工具的候选运行时 ID，不加入 Encoder 的 runtimeDeps，不复用 encoder-cuda。可先提供用户自备环境入口。便捷环境需另行审核受信配方，隔离 CPython 3.12.11、PyTorch 2.7.1 CPU、torchvision 0.22.1、timm 1.0.15、einops 0.8.2、NumPy 2.2.6、Pillow 11.3.0，锁定全部传递依赖的上游 URL、字节、摘要与通知。未完成前不提供一键安装。只在独立工具上下文选择文件、运行及导出 JSON。Encoder 无需该环境。权重卡的 MIT 标记不能替代实现的非商业约束。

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

1. 解析目录，两项均选装。按 artifact 展示实际文件及完整 SHA-256。buildInputs 仅供隔离构建。PQ 当前 `url=null`、`delivery=verified-local-import`，显示“选择已验证 ONNX”，禁用在线下载。不得用 Meta 的原始权重 URL 冒充图下载地址。
2. PQ 发布前按[转换流程](modules/quality.md)复现精度和摘要，审核 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) 及第三方通知。提供 [NOTICE](modules/quality-notices.txt) 和变更说明。经授权后再在签名目录填不可变 HTTPS URL、NOTICE 地址及校验值，切换 delivery 为 `managed-download`、managerRedistribution 为 true。当前两项均未开放 Manager 再分发。图内容变化须升版本、更新 Encoder 白名单并重验，不覆盖 fp32-v1。
3. 在同卷暂存，限制大小，按固定摘要验证后缓存。按摘要复用前复验，连同通知落入版本目录，完成自检后原子替换清单。取消、断网、损坏时保留上个已验版本。修复先复验同版缓存，再按许可重取或请求离线文件。旧构建回滚时恢复对应旧版清单和通知。运行中不替换已注入文件。
4. 移除先停止导出、清单移除该键并重启，等无消费者再清理 Manager 自有无引用版本和缓存。不碰 Encoder 手动导入、历史报告或原始素材。独立工具许可撤销时停止该工具入口。
5. 联调覆盖空清单、单变量、仅清单、冲突、篡改、撤销、断网修复、回滚和删除。用[合成矩阵](verification/quality-comparison-20261223.md)复验 PQ 和独立导入。当前只测过 Encoder 与模拟注入，尚未验证 Manager 下载或安装 UI。
