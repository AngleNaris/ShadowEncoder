"""One offline invocation. A zero-width record reports progress before the RGBA result."""
import contextlib
import json
import os
import sys
import struct

# Kandinsky pins its own NumPy ahead of the shared CUDA environment.
sys.path[:0] = [sys.argv[5], sys.argv[1], sys.argv[9]]
weights, width, height = sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
scale = int(sys.argv[8])
options = json.loads(os.environ.pop("SHADOW_IMAGE_OPTIONS", "{}"))
out = sys.stdout.buffer


def progress(current, total=0):
    out.write(struct.pack("<III", 0, current, total))
    out.flush()


progress(1)
with contextlib.redirect_stdout(sys.stderr):
    import torch
    from PIL import Image
    from kandinsky_image_sr import KandinskyImageSRPipeline

    torch.set_num_threads(1)
    if not torch.cuda.is_available() or not torch.cuda.is_bf16_supported(including_emulation=False):
        raise SystemExit("Kandinsky 需要支持 BF16 的 NVIDIA CUDA 显卡")
    gib = 1024**3
    free, total = torch.cuda.mem_get_info()
    budget = min(11 * gib, free - gib)
    if budget < 9 * gib:
        raise SystemExit("Kandinsky 需要至少 10 GiB 空闲显存，请释放显存或选择 Real-ESRGAN")
    torch.cuda.set_per_process_memory_fraction(budget / total)
    image = Image.frombytes("RGBA", (width, height), sys.stdin.buffer.read()).convert("RGB")
    progress(2)
    try:
        with torch.inference_mode():
            pipe = KandinskyImageSRPipeline.from_pretrained(
                weights, dtype=torch.bfloat16, local_files_only=True
            ).to("cuda")
            # The pinned ImageSR pipeline yields a chunk after each tile batch.
            # Count its actual chunks so overlapping edges use the same denominator.
            predict = pipe._tile_predictions

            def report_tiles(chunks, *args, **kwargs):
                chunks = list(chunks)
                progress(0, len(chunks))
                for i, prediction in enumerate(predict(iter(chunks), *args, **kwargs), 1):
                    yield prediction
                    torch.cuda.synchronize()
                    progress(i, len(chunks))

            pipe._tile_predictions = report_tiles
            result = pipe(image, upscale_factor=scale, tile_batch_size=1,
                          creativity=options.get("kandinskyCreativity")).images[0]
    except torch.cuda.OutOfMemoryError:
        raise SystemExit("Kandinsky 显存不足，请缩小输入或选择 Real-ESRGAN") from None
    if result.size != (width * scale, height * scale):
        raise SystemExit(f"ImageSR 返回了意外尺寸 {result.size}")
    peak = torch.cuda.max_memory_allocated() // (1024**2)
    data = result.convert("RGBA").tobytes()

out.write(struct.pack("<III", *result.size, peak))
out.write(data)
