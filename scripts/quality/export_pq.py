"""Offline build only. See docs/modules/quality.md for sources and notices."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

import numpy as np
import onnxruntime as ort
from safetensors.torch import load_file
import torch

REV = "2618e9d451b456e9328b39495b5e6234678aa550"
FILES = {
    "model.safetensors": "a5a3c2412649cc2384ec525ffd5180ce6c4778f43bed6108e0a1303de04d014e",
    "config.json": "0b8eabc5ced92cefed116a3aca8f1e59d2a33dc4d376b9e86dfb9c072e1d280d",
    "meta.zip": "9ba7f5e0bcef92974e98e89942a33da38ffe31a5bd0a04e103fe670ccab47d67",
}


def digest(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def fetch_weights():
    """Explicit build-time fetch only. Source code must be reviewed separately."""
    base = ("https://huggingface.co/facebook/audiobox-aesthetics/resolve/"
            "9b1dd8e5df9af7216e836a98974fe3b82c56ded6/")
    for name, size in (("config.json", 492), ("model.safetensors", 415472992)):
        dest = Path(name)
        if dest.exists() and digest(dest) == FILES[name]:
            continue
        tmp = dest.with_suffix(".part")
        try:
            subprocess.run(["curl", "-q", "-fsSL", "--proto", "=https", "--max-time",
                            "1800", "--max-filesize", str(size), base + name, "-o", str(tmp)],
                           check=True)
            if tmp.stat().st_size != size or digest(tmp) != FILES[name]:
                raise ValueError(name)
            tmp.replace(dest)
        finally:
            tmp.unlink(missing_ok=True)


class ProductionQuality(torch.nn.Module):
    def __init__(self, model):
        super().__init__()
        self.model = model

    def forward(self, wav, mask):
        normalized = self.model({"wav": wav, "mask": mask > 0})["PQ"]
        return normalized * 1.51466 + 6.57505


def main():
    if sys.argv[1:] == ["--fetch-weights", "--accept-cc-by-4.0"]:
        fetch_weights()
        return
    if sys.argv[1:]:
        raise SystemExit("See docs/modules/quality.md for usage and licensing")
    for file, expected in FILES.items():
        if digest(file) != expected:
            raise ValueError(f"SHA-256 mismatch: {file}")
    os.environ["HF_HUB_OFFLINE"] = "1"
    torch.set_num_threads(1)
    torch.set_num_interop_threads(1)
    torch.manual_seed(42)
    # Import the exact reviewed archive. No hub loader or user-defined models.
    sys.path.insert(0, str(Path("meta.zip").resolve()) + f"/audiobox-aesthetics-{REV}/src")
    from audiobox_aesthetics.model.aes import AesMultiOutput
    from audiobox_aesthetics.infer import make_inference_batch, Normalize

    config = json.loads(Path("config.json").read_text())
    model = AesMultiOutput(**config)
    model.load_state_dict(load_file("model.safetensors"), strict=True)
    model.eval()
    graph = Path("pq-fp32-v1.onnx.part")
    t = torch.arange(160000) / 16000
    clean = (0.16 * torch.sin(2 * torch.pi * 440 * t)).reshape(1, -1)
    noisy = clean + torch.randn_like(clean) * 0.04
    examples = [clean, noisy, clean[:, :32801], noisy[:, :1600]]
    transform = Normalize(**config["target_transform"]["PQ"])
    reference = []
    inputs = []
    with torch.no_grad():
        for example in examples:
            wavs, masks, *_ = make_inference_batch([example])
            wav, mask = torch.stack(wavs), torch.stack(masks)
            reference.append(transform.inverse(model({"wav": wav, "mask": mask})["PQ"]).item())
            inputs.append((wav, mask.float()))
        # The legacy exporter loses the channel axis for x[padding_mask] = 0.
        # Keep the reference above unchanged and make broadcasting explicit only for export.
        with tempfile.TemporaryDirectory() as folder:
            with zipfile.ZipFile("meta.zip") as archive:
                archive.extractall(folder)
            src = Path(folder) / f"audiobox-aesthetics-{REV}/src"
            package = src / "export_aes"
            (src / "audiobox_aesthetics").rename(package)
            wavlm = package / "model/wavlm.py"
            wavlm.write_text(wavlm.read_text(encoding="utf8").replace(
                "x[padding_mask] = 0", "x = x.masked_fill(padding_mask.unsqueeze(-1), 0)"
            ), encoding="utf8")
            sys.path.insert(0, str(src))
            from export_aes.model.aes import AesMultiOutput as ExportModel
            candidate = ExportModel(**config)
            candidate.load_state_dict(model.state_dict(), strict=True)
            pq = ProductionQuality(candidate).eval()
            torch.onnx.export(pq, inputs[2], graph, input_names=["wav", "mask"],
                              output_names=["pq"], opset_version=17, dynamo=False)
    options = ort.SessionOptions()
    options.intra_op_num_threads = options.inter_op_num_threads = 1
    session = ort.InferenceSession(str(graph), options, providers=["CPUExecutionProvider"])
    scores = [session.run(["pq"], {"wav": x.numpy(), "mask": m.numpy()})[0].item()
              for x, m in inputs]
    error = np.abs(np.subtract(scores, reference))
    print(json.dumps(dict(reference=reference, scores=scores, mae=error.mean(),
                          p95=np.percentile(error, 95), maximum=error.max())))
    if not error.max() < 0.001 or not np.array_equal(np.argsort(reference), np.argsort(scores)):
        raise ValueError("PQ regression failed")
    fingerprint = digest(graph)
    print(graph.stat().st_size, fingerprint)
    if (graph.stat().st_size, fingerprint) != (
        387602601, "72f3cc04d2b371632f9aba6cd802fb59051043578bb4e99af882c214804369a2"
    ):
        raise ValueError("Unregistered graph. Previous verified graph preserved.")
    shutil.copyfile(Path(__file__).resolve().parents[2] / "docs/modules/quality-notices.txt",
                    "pq-fp32-v1.NOTICE.txt")
    graph.replace("pq-fp32-v1.onnx")


if __name__ == "__main__":
    main()
