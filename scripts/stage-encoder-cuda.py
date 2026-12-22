"""Stage a dependency-only Encoder CUDA payload from the pinned Windows dev installs."""
import argparse
import base64
import csv
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess

REPO = Path(__file__).resolve().parents[1]
LOCK = REPO / "docs/encoder-cuda-1.0.0-packages.txt"
SITE = Path("Lib/site-packages")


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256")


def stage_package(site, dest, requirement):
    name, version = requirement.split("==")
    info = re.sub(r"[-_.]+", "_", name.lower()) + "-" + version + ".dist-info"
    record = Path(info) / "RECORD"
    kept = []
    with (site / record).open(encoding="utf8", newline="") as stream:
        for name, expected, size in csv.reader(stream):
            rel = Path(name)
            if rel.is_absolute() or rel.drive or ".." in rel.parts:
                continue  # venv Scripts and share are outside the import tree
            if rel.parts[:2] == ("imageio_ffmpeg", "binaries") and rel.suffix == ".exe":
                continue  # Media tools come from the Manager FFmpeg runtime.
            if rel == record or rel.suffix in {".pyc", ".whl"} or rel.name in {
                "direct_url.json", "uv_build.json", "uv_cache.json", "INSTALLER", "REQUESTED"
            }:
                continue
            src, target = site / rel, dest / rel
            actual = base64.urlsafe_b64encode(digest(src).digest()).decode().rstrip("=")
            if expected != "sha256=" + actual or src.stat().st_size != int(size):
                raise ValueError(f"RECORD mismatch: {requirement} / {rel}")
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, target)
            kept.append([name, expected, size])
    with (dest / record).open("w", encoding="utf8", newline="") as stream:
        csv.writer(stream, lineterminator="\n").writerows(kept + [[record.as_posix(), "", ""]])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("payload", type=Path, help="new, non-existent payload directory")
    parser.add_argument("--base", type=Path, default=Path(os.environ["LOCALAPPDATA"]) / "com.shadowencoder.app")
    args = parser.parse_args()
    cfg = (args.base / "hypir-runtime-313/pyvenv.cfg").read_text(encoding="utf8")
    home = Path(next(line[7:] for line in cfg.splitlines() if line.startswith("home = ")))
    subprocess.run([home / "python.exe", "-I", "-B", "-S", "-c",
                    "import sys;sys.exit(sys.version_info[:3]!=(3,13,15) or sys.maxsize!=2**63-1)"], check=True)
    root = args.payload
    root.mkdir(parents=True, exist_ok=False)
    env = root / "env"
    env.mkdir()
    for name in ("python.exe", "python313.dll", "python3.dll", "vcruntime140.dll", "vcruntime140_1.dll", "LICENSE.txt"):
        shutil.copyfile(home / name, env / name)
    for name in ("DLLs", "Lib", "include", "libs", "tcl"):
        shutil.copytree(home / name, env / name,
                        ignore=shutil.ignore_patterns("site-packages", "__pycache__", "*.pyc"))
    lock = LOCK.read_text(encoding="utf8")
    (root / LOCK.name).write_text(lock, encoding="utf8", newline="\n")
    for path, body in re.findall(r"\[([^]]+)\]\n([^\[]+)", lock):
        dest = root / path
        layer = dest.parent.parent
        dev_name = {"env": "hypir", "flashvsrplus": "flashvsr_plus"}.get(layer.name, layer.name)
        site = args.base / f"{dev_name}-runtime-313" / SITE
        for requirement in body.strip().splitlines():
            stage_package(site, dest, requirement)
        print(f"Verified and staged {layer.name}", flush=True)
    shutil.copyfile(REPO / "docs/encoder-cuda-NOTICES.txt", root / "LICENSE.txt")


if __name__ == "__main__":
    main()
