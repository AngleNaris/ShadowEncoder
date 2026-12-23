"""Offline acceptance fixture for a trusted checkout. Does not download or activate a Manager runtime."""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def verified(path, artifact):
    if path.stat().st_size != artifact["bytes"]:
        raise ValueError(f"Bad length: {artifact['filename']}")
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != artifact["sha256"]:
            raise ValueError(f"Bad SHA-256: {artifact['filename']}")
    return path


def stage(recipe, profile, cache, payload, weights):
    wheels = recipe["commonWheels"] + profile["wheels"]
    archives = [recipe["python"], *wheels]
    inputs = [verified(cache / a["filename"], a) for a in archives + recipe["tool"]]
    resources = [verified(ROOT / a["sourcePath"], a) for a in recipe["resources"]]
    verified(weights, recipe["weight"])
    payload.mkdir()
    python = payload / "env"
    tool = payload / "tool"
    tool.mkdir()
    for path in inputs[len(archives) :] + resources:
        shutil.copyfile(path, tool / path.name)
    with zipfile.ZipFile(inputs[0]) as archive:
        archive.extractall(python)
    for path in inputs[1 : len(archives)]:
        with zipfile.ZipFile(path) as archive:
            archive.extractall(python / "packages")
    with (python / "python312._pth").open("ab") as paths:
        paths.write(b"\r\npackages\r\n")
    return python / "python.exe"


PROBE = """
import importlib.metadata as meta, json, sys
import torch, torchvision, timm, numpy, einops, PIL
from packaging.requirements import Requirement
versions = json.loads(sys.argv[1])
assert sys.version_info[:3] == (3,12,10)
assert sys.flags.isolated and sys.maxsize == 2**63-1
dependencies = 0
for name, version in versions.items():
    if meta.version(name) != version:
        raise ValueError(name)
    for line in meta.requires(name) or []:
        req = Requirement(line)
        if not req.marker or req.marker.evaluate():
            assert req.specifier.contains(meta.version(req.name)), req.name
            dependencies += 1
device = sys.argv[2]
if device == 'cuda':
    assert torch.cuda.is_available() and torch.version.cuda == '12.8'
else:
    assert torch.version.cuda is None
x = torch.ones(4, device=device)
assert x.sum().item() == 4.0
print(json.dumps(dict(python=sys.version.split()[0], torch=torch.__version__,
                 torchvision=torchvision.__version__, wheels=len(versions), dependencies=dependencies,
                 device=x.device.type)))
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--noncommercial", action="store_true", required=True)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--payload", type=Path, required=True, help="New directory in isolated lab only")
    parser.add_argument("--weights", type=Path, required=True)
    recipe = json.loads((ROOT / "app/dover-runtime.json").read_bytes())
    parser.add_argument("--profile", choices=recipe["profiles"], required=True)
    args = parser.parse_args()
    profile = recipe["profiles"][args.profile]
    exe = stage(recipe, profile, args.cache, args.payload, args.weights)
    versions = {w["id"]: w["version"] for w in recipe["commonWheels"] + profile["wheels"]}
    subprocess.run(
        [exe.resolve(), "-I", "-B", "-c", PROBE, json.dumps(versions), profile["device"]],
        check=True,
        timeout=120,
        stdin=subprocess.DEVNULL,
        env=dict(
            os.environ,
            HF_HUB_OFFLINE="1",
            OMP_NUM_THREADS="1",
            MKL_NUM_THREADS="1",
            OPENBLAS_NUM_THREADS="1",
        ),
        creationflags=subprocess.CREATE_NO_WINDOW,
    )


if __name__ == "__main__":
    main()
