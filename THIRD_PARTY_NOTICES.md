# Third-party notices

ShadowEncoder depends on third-party software. Copyright in those components remains with their respective owners, and their licenses apply to those components.

## Optional quality assessment

The [attribution and change notice](docs/modules/quality-notices.txt) accompanies each imported Meta Audiobox Aesthetics PQ graph. The [original weights](https://huggingface.co/facebook/audiobox-aesthetics) carry CC BY 4.0. Preserve the attribution, license, disclaimer, modifications and embedded MIT notices with offline copies. The build tools and weights are not bundled.

ShadowEncoder reads external technical results only. [DOVER code](https://github.com/VQAssessment/DOVER/blob/f1ddc96215bc7fbcf8f315c65d47905f339c3419/LICENSE) has S-Lab 1.0 noncommercial terms. The [author's weight card](https://huggingface.co/teowu/DOVER/tree/841d2f90f8ed5e30e7d60213fd6b4354fd56b06c) lists MIT. No DOVER code or weights are distributed here. See [component boundaries](docs/modules/quality.md).

CAMBI is accessed through the installed FFmpeg build when available. Distributors should check the [libvmaf license and patent terms](https://github.com/Netflix/vmaf/blob/master/LICENSE) and the actual FFmpeg build configuration.

## Core components

| Component | License | Source |
| --- | --- | --- |
| Gifski | AGPL-3.0-or-later | https://github.com/ImageOptim/gifski |
| FFmpeg | LGPL-2.1-or-later or GPL-2.0-or-later depending on build configuration | https://ffmpeg.org/ |
| mpv / libmpv | GPL-2.0-or-later by default; LGPL-2.1-or-later builds are available | https://mpv.io/ |
| Tauri | Apache-2.0 OR MIT | https://github.com/tauri-apps/tauri |
| React | MIT | https://github.com/facebook/react |
| Material UI | MIT | https://github.com/mui/material-ui |

The exact dependency graph is recorded in `app/package-lock.json` and `app/src-tauri/Cargo.lock`. Distributors are responsible for providing the license texts and source-code offers required by the exact FFmpeg and mpv binaries they ship. This repository does not include those binaries.

Gifski is linked into the desktop application with its `gifsicle` feature. Its AGPL-3.0-or-later terms are compatible with ShadowEncoder's AGPL-3.0-or-later licensing. A distributor offering ShadowEncoder under proprietary terms must separately obtain all necessary rights for Gifski and any other copyleft dependency.

## Optional CUDA upscalers on Windows

Encoder and the separate Manager dependency runtime do not redistribute these five implementations or their model weights. Selecting Download retrieves pinned upstream archives, resources and weights. Code is verified and runs locally with the current user's permissions. Check the terms applicable to your intended use before downloading. The application's AGPL does not replace upstream licenses.

| Component | Upstream terms |
| --- | --- |
| [Kandinsky ImageSR](https://github.com/kandinskylab/kandinsky-image-sr/tree/908daa1a26cf942b1ecb06a0b02cab5776e39bb6) | MIT, with separate Apache-2.0 VAE |
| [SeedVR2 standalone](https://github.com/numz/ComfyUI-SeedVR2_VideoUpscaler/tree/f7362118d67db1045f4374428a0f5c814c7d0b7a) | Apache-2.0, see also [converted weights](https://huggingface.co/numz/SeedVR2_comfyUI) |
| [HYPIR](https://github.com/XPixelGroup/HYPIR/blob/b61d107c6cef38f01a93c7833558869731cfa8c1/LICENSE) | SupPixel Pty Ltd. Non-commercial restriction. Sections 2 and 3 reserve rights in proprietary neural network components, including architecture and weights. Obtain any required written permission. The model card label alone does not resolve those rights. [SD 2.1 base](https://huggingface.co/sd2-community/stable-diffusion-2-1-base) has its own Open RAIL++-M restrictions. |
| [FlashVSR+](https://github.com/OpenImagingLab/FlashVSR_Plus/tree/b515ffc6dba57fdc9ad84c66cadd87d05f27590a) | Apache-2.0 |
| [ReCaVSR](https://github.com/kopperx/ReCaVSR/tree/304b01ea0a02e3510e93a0f136c2be76727f437c) | Apache-2.0. [Triton Windows](https://pypi.org/project/triton-windows/3.6.0.post26/) and bundled compiler tools have separate terms. |

ShadowEncoder does not include Python, PyTorch, torchvision, NVIDIA CUDA libraries or Triton Windows. Manager must obtain these components on the user's device from upstream after any required consent, preserve notices and check the applicable vendor terms. See [CUDA](https://docs.nvidia.com/cuda/archive/12.8.0/eula/index.html) and [cuDNN](https://docs.nvidia.com/deeplearning/cudnn/backend/v9.19.0/reference/eula.html). Media processing uses Manager FFmpeg.
