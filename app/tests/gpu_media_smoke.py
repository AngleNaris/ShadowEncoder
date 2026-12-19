"""Build test fixtures with Pillow for the native Windows inference tests."""

import os
import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw


def portrait(folder):
    image = Image.new("RGB", (384, 384), "#96b5c8")
    d = ImageDraw.Draw(image)
    d.ellipse((18, 270, 368, 556), "#284365")
    d.polygon([(148, 193), (236, 193), (242, 279), (193, 322), (144, 279)], "#ca875c")
    d.ellipse((97, 18, 287, 222), "#362321")
    for x in (108, 276):
        d.ellipse((x - 11, 136, x + 11, 184), "#dd986c")
    d.ellipse((109, 56, 275, 251), "#efb683")
    d.polygon([(103, 139), (104, 72), (158, 30), (239, 39), (277, 91),
               (274, 151), (253, 108), (243, 73), (182, 92), (128, 102)], "#362321")
    for x in (156, 228):
        d.ellipse((x - 16, 134, x + 16, 148), "white")
        d.ellipse((x - 8, 133, x + 8, 149), "#35261c")
        d.ellipse((x - 4, 136, x - 1, 139), "white")
        d.arc((x - 20, 118, x + 20, 140), 195, 340, "#583822", 5)
    d.polygon([(192, 138), (180, 180), (202, 180)], "#dc935e")
    d.arc((164, 176, 220, 213), 15, 165, "#9c3633", 6)
    d.line([(145, 271), (190, 321), (238, 271)], "white", 9)
    original, transparent = folder / "合成 人像.png", folder / "中文 透明.png"
    image.save(original)
    image = image.convert("RGBA")
    d = ImageDraw.Draw(image)
    d.rectangle((0, 0, 25, 35), (255, 0, 0, 0))
    d.rectangle((26, 0, 45, 35), (255, 0, 0, 120))
    image.save(transparent)
    return original, transparent


def run(folder):
    repo = Path(__file__).resolve().parents[2]
    tools = Path(os.environ["SHADOW_RUNTIME_FFMPEG"]).parent if os.environ.get("SHADOW_RUNTIME_FFMPEG") else repo / "ffmpeg/win"
    original, transparent = portrait(folder)
    video = folder / "合成 短片.mp4"
    # Exercise a full temporal prefix, body and partial tail at a small raster.
    temporal = os.environ.get("SHADOW_TEST_CUDA") in ("recavsr", "flashvsr_plus")
    seconds, side = ("3.875", 128) if temporal else ("1", 256)
    subprocess.run([
        tools / "ffmpeg.exe", "-nostdin", "-v", "error", "-filter_threads", "1", "-loop", "1", "-framerate", "8",
        "-i", original, "-f", "lavfi", "-i", f"sine=f=440:d={seconds}", "-t", seconds,
        "-vf", f"scale={side+16}:{side+16},crop={side}:{side}:mod(2*n\\,16):4",
        "-c:v", "libx264", "-threads:v", "1", "-pix_fmt", "yuv420p",
        "-c:a", "aac", video,
    ], check=True)
    env = os.environ.copy()
    env.setdefault("SHADOW_MATTING_TEST_MODELS", env.get("SHADOW_MATTING_MODEL_DIR")
                   or str(Path(env["LOCALAPPDATA"]) / "com.shadowencoder.app/matting-models"))
    env.setdefault("SHADOW_UPSCALE_TEST_MODELS", env["SHADOW_MATTING_TEST_MODELS"])
    env.update(
        SHADOW_RUNTIME_FFMPEG=str(tools / "ffmpeg.exe"),
        SHADOW_RUNTIME_FFPROBE=str(tools / "ffprobe.exe"),
        SHADOW_MATTING_TEST_PORTRAIT=str(original),
        SHADOW_UPSCALE_TEST_IMAGE=str(transparent),
        SHADOW_MATTING_TEST_VIDEO=str(video),
        SHADOW_UPSCALE_TEST_VIDEO=str(video),
        MPV_SOURCE=str(repo / "mpv/win"),
        PATH=os.pathsep.join((str(tools), str(repo / "mpv/win/64"), env["PATH"])),
    )
    subprocess.run([
        "cargo", "test", "--locked", "--bin", "shadowencoder", "--", "--ignored",
        "--nocapture", "--test-threads=1", *(["native_image_and_video"] if env.get("SHADOW_UPSCALE_ONLY") else ["directml_", "native_image_and_video"]),
    ], cwd=repo / "app/src-tauri", env=env, check=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="shadow-gpu-") as scratch:
        run(Path(scratch))
