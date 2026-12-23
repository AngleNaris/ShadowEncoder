import csv
import json
import os
import subprocess
import sys
from pathlib import Path

import numpy as np
import torch
import torchaudio
from safetensors.torch import load_file

sys.path.insert(
    0, str((Path.cwd() / "audiobox-aesthetics-2618e9d451b456e9328b39495b5e6234678aa550") / "src")
)
from audiobox_aesthetics.infer import Normalize, make_inference_batch
from audiobox_aesthetics.model.aes import AesMultiOutput

torch.set_num_threads(1)
torch.set_num_interop_threads(1)
config = json.loads(Path("config.json").read_text())
model = AesMultiOutput(**config)
model.load_state_dict(load_file("model.safetensors"), strict=True)
model.eval()


def ff(args):
    data = subprocess.check_output(
        [
            str(Path(os.environ["QUALITY_FF"]) / "ffmpeg.exe"),
            "-v",
            "error",
            "-nostdin",
            "-threads",
            "1",
            "-filter_threads",
            "1",
        ]
        + args
        + ["-f", "f32le", "-"],
        creationflags=subprocess.CREATE_NO_WINDOW,
    )
    return torch.from_numpy(np.frombuffer(data, dtype=np.float32).copy()).reshape(1, -1)


out = Path(sys.argv[1])
with torch.no_grad(), (out / "official.csv").open("w", newline="") as stream:
    writer = csv.writer(stream, lineterminator="\n")
    writer.writerow(["file", "resampling", "w1", "w2", "weighted", "max_window_delta_vs_onnx"])
    for p in sorted(out.iterdir()):
        if p.suffix not in (".m4a", ".opus", ".mp3", ".wav", ".flac") or p.stem in (
            "anti",
            "tail",
            "limit",
            "mono",
            "rate8",
            "rate44",
        ):
            continue
        target = json.loads(p.with_suffix(".report.json").read_bytes())["tracks"][0]
        same = torch.cat(
            [
                ff(
                    [
                        "-i",
                        str(p),
                        "-map",
                        "0:0",
                        "-af",
                        f"atrim=start_sample={i}:end_sample={n},asetpts=N/SR/TB,aresample=16000,pan=mono|c0<c0+c1,atrim=end_sample=160000",
                    ]
                )
                for i, n in [(0, 480000), (480000, 576000)]
            ],
            dim=-1,
        )
        original = torchaudio.functional.resample(
            ff(["-i", str(p), "-af", "pan=mono|c0<c0+c1"]), 48000, 16000
        )
        for label, x in [("same", same), ("torch", original)]:
            wavs, masks, weights, _ = make_inference_batch([x])
            preds = []
            for w, m in zip(wavs, masks):
                pq = model({"wav": w.unsqueeze(0), "mask": m.unsqueeze(0)})["PQ"]
                preds.append(Normalize(**config["target_transform"]["PQ"]).inverse(pq).item())
            writer.writerow(
                [
                    p.name,
                    label,
                    *preds,
                    np.average(preds, weights=weights),
                    max(abs(x - y["raw"]) for x, y in zip(preds, target["windows"])),
                ]
            )
