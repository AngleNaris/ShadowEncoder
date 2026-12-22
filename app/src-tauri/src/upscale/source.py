"""Load only the pinned bytes selected by Rust, in this job's empty scratch directory."""
import hashlib
import io
import os
from pathlib import Path
import shutil
import sys
import zipfile


def unpack(filename, digest, wheel=False):
    with (Path(sys.argv[2]) / filename).open("rb") as stream:
        data = stream.read(50 * 1024 * 1024)
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("模型组件校验失败，请重新下载")
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        for item in archive.infolist():
            parts = Path(item.filename).parts
            if not wheel:
                parts = parts[1:]  # GitHub's repository-commit prefix
            if item.is_dir() or not parts or parts[0] in {"assets", "examples", "docs", ".github", "example_workflows"}:
                continue
            target = Path(*parts)
            if target.anchor or ".." in parts:
                raise ValueError("模型组件路径无效")
            target.parent.mkdir(parents=True, exist_ok=True)
            with archive.open(item) as src, target.open("xb") as dst:
                shutil.copyfileobj(src, dst)


unpack(sys.argv[5], sys.argv.pop())
if sys.argv[6] == "recavsr":
    unpack(os.environ.pop("SHADOW_TRITON_FILE"), os.environ.pop("SHADOW_TRITON_SHA"), wheel=True)
sys.argv[5] = str(Path.cwd() / "src" if sys.argv[6] == "kandinsky_imagesr_2" else Path.cwd())
