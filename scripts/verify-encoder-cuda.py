"""Verify a trusted Encoder CUDA payload, optionally against the unpacked Manager manifest."""
import argparse
import hashlib
import importlib.metadata
import json
import os
from pathlib import Path
import re
import subprocess

IMPORTS = {
    "kandinsky": "import diffusers, transformers, accelerate",
    "hypir": "import diffusers, peft, torchvision",
    "seedvr2": "import diffusers, peft, torchvision, gguf",
    "flashvsrplus": "import imageio, imageio_ffmpeg, huggingface_hub",
    "recavsr": "import diffusers, av",
}


def check_files(root, manifest):
    data = json.loads(manifest.read_text(encoding="utf8"))
    files = {f["path"]: f for f in data["files"]}
    actual = {p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file()}
    if actual != files.keys() or len(files) != len(data["files"]):
        raise ValueError("File set differs from package manifest")
    for name, entry in files.items():
        path = root / name
        with path.open("rb") as f:
            sha = hashlib.file_digest(f, "sha256").hexdigest()
        if sha != entry["sha256"] or path.stat().st_size != entry["size"]:
            raise ValueError(f"File mismatch: {name}")
    print(f"SHA-256 verified: {len(files)} files", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("payload", type=Path)
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--require-triton", action="store_true", help="Require the ReCaVSR compiler extension")
    args = parser.parse_args()
    root = args.payload.resolve()
    if args.manifest:
        check_files(root, args.manifest)
    lock = (root / "encoder-cuda-1.0.0-packages.txt").read_text(encoding="utf8")
    site = Path("Lib/site-packages")
    shared = root / "env" / site
    exe = root / "env/python.exe"
    reca = root / "layers/recavsr" / site
    triton = args.require_triton or (reca / "triton").exists()
    if triton:
        for path in ("triton_windows-3.6.0.post26.dist-info/METADATA", "triton/__init__.py",
                     "triton/backends/nvidia/bin/ptxas.exe", "triton/runtime/tcc/tcc.exe"):
            if not (reca / path).is_file():
                raise ValueError(f"Missing ReCaVSR component: {path}")
    sections = dict(re.findall(r"\[([^]]+)\]\n([^\[]+)", lock))
    expected = {"env/Lib/site-packages"} | {f"layers/{k}/Lib/site-packages" for k in IMPORTS}
    if sections.keys() != expected:
        raise ValueError("Unexpected package sections")
    for folder, body in sections.items():
        packages = root / folder
        found = [f"{d.name}=={d.version}" for d in importlib.metadata.distributions(path=[str(packages)])]
        wanted = body.strip().splitlines()
        if packages == reca and triton:
            wanted.append("triton-windows==3.6.0.post26")
        if sorted(found) != sorted(wanted):
            raise ValueError(f"Dependency mismatch: {folder}")
    probe = """import sys
sys.path[:0] = sys.argv[1:]
import torch, numpy
assert sys.version_info[:3] == (3, 13, 15) and sys.maxsize == 2**63-1
assert torch.__version__ == '2.11.0+cu128' and torch.version.cuda == '12.8'
assert torch.cuda.is_available() and torch.cuda.is_bf16_supported(including_emulation=False)
"""
    for name in ["env", *IMPORTS]:
        env = dict(os.environ, HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1",
                   PYTORCH_CUDA_ALLOC_CONF="backend:native", OMP_NUM_THREADS="1",
                   OPENBLAS_NUM_THREADS="1", MKL_NUM_THREADS="1")
        paths = [shared]
        if name != "env":
            layer = root / "layers" / name
            local = layer / site
            paths = [local, shared] if name == "kandinsky" else [shared, local]
            if any(layer.glob("source-*")) or (local / "kandinsky_image_sr").exists() or (local != reca and (local / "triton").exists()):
                raise ValueError(f"Unexpected model implementation or compiler in {layer}")
            if any((local / "imageio_ffmpeg/binaries").glob("*.exe")):
                raise ValueError("Unexpected second FFmpeg")
        version = "2.5.5" if name == "kandinsky" else "2.2.6"
        code = probe + f"assert numpy.__version__ == '{version}'\n" + IMPORTS.get(name, "")
        if name == "recavsr" and triton:
            code += "\nimport triton"
        subprocess.run([exe, "-I", "-B", "-S", "-X", "utf8", "-c", code, *paths],
                       env=env, check=True, timeout=180)
        print(f"{name}: import OK, NumPy {version}", flush=True)


if __name__ == "__main__":
    main()
