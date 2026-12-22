"""Standalone workers. RGBA in/out for images, RGB24 in and RGBA out for video."""
import json
import os
from pathlib import Path
import struct
import sys

packages, folder, w, h, source, model, minimum, factor, shared = sys.argv[1:]
scale = int(factor)
options = json.loads(os.environ.pop("SHADOW_IMAGE_OPTIONS", "{}"))
sys.path[:0] = [shared, source, packages]
weights = Path(folder)
width, height = int(w), int(h)
out = sys.stdout.buffer
sys.stdout = sys.stderr
# SeedVR2's CLI sets an allocator on import. Choose it before torch initializes.
os.environ["PYTORCH_CUDA_ALLOC_CONF"] = "backend:native"
if model == "recavsr":
    # -S bypasses venv discovery. Point Triton to its own Windows tools.
    triton = Path(packages) / "triton"
    os.environ["CUDA_PATH"] = str(triton / "backends/nvidia")
    os.environ["CC"] = str(triton / "runtime/tcc/tcc.exe")
import torch
import cv2
import numpy as np
from PIL import Image

cv2.setNumThreads(1)
torch.set_num_threads(1)
torch.manual_seed(42)


def enhance_image():
    rgb = Image.frombytes("RGBA", (width, height), sys.stdin.buffer.read()).convert("RGB")
    frame = torch.from_numpy(np.array(rgb)).unsqueeze(0).float().div_(255)
    if model == "hypir":
        from HYPIR.enhancer.sd2 import SD2Enhancer
        modules = ("to_k to_q to_v to_out.0 conv conv1 conv2 conv_shortcut conv_out "
                   "proj_in proj_out ff.net.2 ff.net.0.proj").split()
        pipe = SD2Enhancer(folder, str(weights / "HYPIR_sd2.pth"), modules, 256, 200, 200, "cuda")
        pipe.init_models()
        result = pipe.enhance(frame.permute(0, 3, 1, 2), options.get("hypirPrompt", ""), upscale=scale, return_type="pil")[0]
    else:
        # Use the CLI's single-device tensor entry, bypassing its downloader and I/O.
        import inference_cli as seed
        sys.argv = ["inference_cli.py", "image.png", "--model_dir", folder,
                    "--dit_model", "seedvr2_ema_3b_fp16.safetensors",
                    "--resolution", str(min(width, height) * scale), "--batch_size", "1",
                    "--dit_offload_device", "cpu", "--vae_offload_device", "cpu",
                    "--vae_encode_tiled", "--vae_decode_tiled", "--seed", "42",
                    "--color_correction", options.get("seedColor", "lab"),
                    "--input_noise_scale", str(options.get("seedInputNoise", 0)),
                    "--latent_noise_scale", str(options.get("seedLatentNoise", 0))]
        pixels = seed._process_frames_core(frame, seed.parse_arguments(), "0", seed.debug)
        result = Image.fromarray(pixels[0].clamp(0, 1).mul(255).round().byte().cpu().numpy())
    if result.size != (width * scale, height * scale):
        raise ValueError(f"输出尺寸异常 {result.size}")
    out.write(struct.pack("<III", *result.size, peak()))
    out.write(result.convert("RGBA").tobytes())


def read_frames(count):
    size = width * height * 3
    data = sys.stdin.buffer.read(count * size)
    if len(data) % size:
        raise ValueError("视频帧不完整")
    return np.frombuffer(data, dtype=np.uint8).reshape(-1, height, width, 3)


def write_frame(rgb):
    if rgb.shape != (height * scale, width * scale, 3):
        raise ValueError("视频尺寸异常")
    out.write(cv2.cvtColor(rgb, cv2.COLOR_RGB2RGBA).tobytes())


def flash():
    from inference import build_inference_pipeline, model_paths_for_mode, stream_config_for_mode
    from inference.preprocessing import TemporalVideoStream
    from inference.output import tensor_to_uint8_frame
    from inference.randomness import set_inference_seed

    config = stream_config_for_mode("turbo", hardware_profile="generic", decode_every=4,
                                    offload_original_cache=True)
    paths = model_paths_for_mode(Path(source), "turbo", weights / "turbo")
    paths.tiny_decoder = str(weights / "TCDecoder.ckpt")
    pipe = build_inference_pipeline(config, paths)
    set_inference_seed(config.seed)
    oh, ow = height * scale, width * scale

    def chunks():
        while True:
            frames = read_frames(4)
            if not len(frames):
                return
            values = np.stack([cv2.resize(f, (ow, oh), interpolation=cv2.INTER_CUBIC) for f in frames])
            padded = np.pad(values, ((0, 0), (0, -oh % 128), (0, -ow % 128), (0, 0)), mode="edge")
            yield torch.from_numpy(padded).permute(3, 0, 1, 2).unsqueeze(0).float().div_(127.5).sub_(1)

    stream = TemporalVideoStream(chunks(), 4)
    class Writer:
        count = 0

        def append(self, video):
            for frame in video[0].unbind(1):
                if self.count == stream.source_frames:
                    break
                write_frame(tensor_to_uint8_frame(frame[:, :oh, :ow]))
                self.count += 1

    writer = Writer()
    pipe.runner.run(stream, None, segment_writer=writer)
    stream.close()
    if writer.count != stream.source_frames:
        raise ValueError("视频输出帧数不符")


def reca():
    from safetensors.torch import load_file
    from recavsr_infer.color_fix import wavelet_color_fix
    from recavsr_infer.runtime.constants import PREFIX_RGB_FRAMES, BODY_RGB_FRAMES
    from recavsr_infer.runtime.decoder import create_decoder_session, load_decoder
    from recavsr_infer.runtime.flashdecoder import decode_block
    from recavsr_infer.runtime.transformer import TransformerSession
    from recavsr_infer.video import prepare_block
    from recavsr_infer.weights import load_model

    net = load_model(weights)
    vae = load_decoder(weights, decoder="flashdecoder", checkpoint_path=weights / "flashdecoder.safetensors")
    prompt = load_file(weights / "prompt.safetensors")["positive"]
    oh, ow = height * scale, width * scale
    transformer = TransformerSession(net, prompt, oh + (-oh) % 32, ow + (-ow) % 32, compile_blocks=False)
    decoder = create_decoder_session(vae, compile_decoder=False)
    count = PREFIX_RGB_FRAMES
    while True:
        frames = read_frames(count)
        if not len(frames):
            return
        lq = prepare_block(frames, 0, len(frames), count, device="cuda:0", scale=scale)
        offset = 0
        for decoded in decode_block(decoder, transformer.step(lq), lq):
            take = min(len(frames) - offset, decoded.shape[2])
            if take:
                corrected = wavelet_color_fix(decoded[:, :, :take, :oh, :ow], frames[offset:offset + take])
                for rgb in corrected:
                    write_frame(rgb)
                offset += take
        if offset != len(frames):
            raise ValueError("视频输出帧数不符")
        count = BODY_RGB_FRAMES


def peak():
    return torch.cuda.max_memory_allocated() // 2**20


if not torch.cuda.is_available() or not torch.cuda.is_bf16_supported(including_emulation=False):
    raise SystemExit("请检查 NVIDIA 显卡和驱动")
free, total = torch.cuda.mem_get_info()
if free < int(minimum) * 2**30:
    raise SystemExit(f"请先腾出 {minimum} GB 显存")
budget = min(free - 2**30, (int(minimum) + 1) * 2**30)
torch.cuda.set_per_process_memory_fraction(budget / total)
try:
    with torch.inference_mode():
        if model in ("seedvr2", "hypir"):
            enhance_image()
        else:
            {"flashvsr_plus": flash, "recavsr": reca}[model]()
            out.write(struct.pack("<I", peak()))
    out.flush()
except torch.cuda.OutOfMemoryError:
    raise SystemExit("显存不足，请减小画面尺寸或选择 Real-ESRGAN") from None
