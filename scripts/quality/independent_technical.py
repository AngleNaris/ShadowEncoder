"""Local noncommercial evaluation only. No redistribution or automatic download."""

import argparse
import hashlib
import json
import os
import random
import subprocess
import sys
import time
from pathlib import Path

import numpy as np
import torch


def sha(p):
    with open(p, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def checked(file, expected):
    p = Path(file)
    if sha(p) != expected:
        raise ValueError(file)
    return p


parser = argparse.ArgumentParser()
parser.add_argument("--noncommercial", action="store_true", required=True)
parser.add_argument("--device", choices=("cpu", "cuda"), default="cpu")
parser.add_argument("media")
parser.add_argument("output")
args = parser.parse_args()
torch.set_num_threads(1)
torch.set_num_interop_threads(1)
clock = time.perf_counter()
device = torch.device(args.device)
if device.type == "cuda":
    if not torch.cuda.is_available() or torch.version.cuda != "12.8":
        raise SystemExit("CUDA 12.8 unavailable; no implicit fallback")
    torch.backends.cuda.matmul.allow_tf32 = False
    torch.backends.cudnn.allow_tf32 = False
    torch.cuda.reset_peak_memory_stats()
base = Path(__file__).resolve().parent
weight = "7997cac660573daf54bd489cfc4d5d067ebd8bb32e68015e6ca155ae64972b9e"
pth = checked(os.environ.get("SHADOW_DOVER_WEIGHTS", base / "video.verified"), weight)
checked(base / "head.py", "4f66f792c018c5aa69cf4305a5b6e6e82d2f47cc9aa725c51042f1c29dcccad1")
checked(base / "swin_backbone.py", "18045b20bf6e97e5dc5cae56ec07746e57b904a04ad4aeeeab28b9ec4f57d990")
sys.path.insert(0, str(base))
from head import VQAHead
from swin_backbone import SwinTransformer3D

backbone = SwinTransformer3D()
head = VQAHead()
torch.serialization.add_safe_globals(
    [
        (np._core.multiarray.scalar, "numpy.core.multiarray.scalar"),
        np.dtype,
        np.dtypes.Float64DType,
        np.dtypes.Float32DType,
    ]
)
state = torch.load(pth, map_location="cpu", weights_only=True)["state_dict"]
for module, prefix in ((backbone, "technical_backbone."), (head, "technical_head.")):
    weights = {k[len(prefix) :]: v for k, v in state.items() if k.startswith(prefix)}
    print(prefix, len(weights), flush=True)
    module.load_state_dict(weights, strict=True)
    module.eval()
    module.to(device)
del state
ff = Path(os.environ["QUALITY_FF"])


def read(tool, *args):
    try:
        return subprocess.check_output(
            [ff / (tool + ".exe"), "-protocol_whitelist", "file,pipe", *args],
            creationflags=subprocess.CREATE_NO_WINDOW,
            timeout=60,
            stderr=subprocess.DEVNULL,
        )
    except (OSError, subprocess.SubprocessError):
        raise SystemExit(f"{tool} failed to decode local input") from None


meta = json.loads(
    read(
        "ffprobe",
        "-v",
        "error",
        "-select_streams",
        "V:0",
        "-show_entries",
        "stream=index,width,height,color_transfer:frame=best_effort_timestamp_time",
        "-of",
        "json",
        args.media,
    )
)
stream = meta["streams"][0]
w, h = stream["width"], stream["height"]
pts = [float(q["best_effort_timestamp_time"]) for q in meta["frames"]]
if len(pts) < 63 or min(w, h) < 224 or stream.get("color_transfer") in ("smpte2084", "arib-std-b67"):
    raise SystemExit("Requires at least 63 SDR frames and a 224 px short edge")
segments = []
rng = random.Random(42)
with torch.inference_mode():
    for first in sorted({round((len(pts) - 63) * i / 2) for i in range(3)}):
        b = read(
            "ffmpeg",
            "-v",
            "error",
            "-nostdin",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-i",
            args.media,
            "-map",
            "0:" + str(stream["index"]),
            "-vf",
            f"select='gte(n,{first})*not(mod(n-{first},2))'",
            "-fps_mode",
            "passthrough",
            "-frames:v",
            "32",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        )
        f = np.frombuffer(b, dtype=np.uint8).reshape(32, h, w, 3)
        xy = []
        tiles = np.zeros([32, 224, 224, 3], np.float32)
        for row in range(7):
            for col in range(7):
                x = col * (w // 7) + rng.randrange(max(1, w // 7 - 32))
                y = row * (h // 7) + rng.randrange(max(1, h // 7 - 32))
                xy.append([x, y])
                tiles[:, row * 32 : row * 32 + 32, col * 32 : col * 32 + 32, :] = f[
                    :, y : y + 32, x : x + 32, :
                ]
        x = (torch.from_numpy(tiles) - torch.tensor([123.675, 116.28, 103.53])) / torch.tensor(
            [58.395, 57.12, 57.375]
        )
        t = time.perf_counter()
        output = head(backbone(x.permute(3, 0, 1, 2).unsqueeze(0).to(device)))
        if output.device.type != device.type or output.dtype != torch.float32:
            raise RuntimeError("Unexpected inference device or precision")
        raw = output.mean().item()
        print(first, raw, time.perf_counter() - t, flush=True)
        segments.append(
            {
                "first": first,
                "pts": [p - pts[0] for p in pts[first : first + 63 : 2]],
                "xy": xy,
                "raw": raw,
            }
        )
result = {
    "asset": sha(args.media),
    "protocol": "dover++-technical-rgb7x7-32x2-fp32-v1",
    "stream": stream["index"],
    "revision": "f1ddc96215bc7fbcf8f315c65d47905f339c3419",
    "sha256": weight,
    "seed": 42,
    "backend": "PyTorch " + torch.__version__ + " " + device.type.upper(),
    "tool": "independent technical 1.0.0",
    "elapsed_ms": round((time.perf_counter() - clock) * 1000),
    "segments": segments,
}
if device.type == "cuda":
    print(
        "CUDA_STATS",
        json.dumps(
            {"gpu": torch.cuda.get_device_name(), "peakBytes": torch.cuda.max_memory_allocated()}
        ),
    )
with Path(args.output).open("x", encoding="utf-8") as dest:
    dest.write(json.dumps(result, allow_nan=False))
print(result["elapsed_ms"], sum(s["raw"] for s in segments) / len(segments))
