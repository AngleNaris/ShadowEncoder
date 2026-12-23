"""Run the standalone CUDA tool on the synthetic 13-file matrix and re-import via Encoder tests."""

import argparse
import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path


def invoke(cmd, **env):
    result = subprocess.run(
        cmd,
        env={**os.environ, **env},
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=180,
        creationflags=subprocess.CREATE_NO_WINDOW,
        check=True,
    )
    return result.stdout.decode("utf-8", errors="replace")


def read(path):
    return json.loads(path.read_bytes())


def verify(folder, media, runner):
    path = folder / media.name
    shutil.copyfile(media, path)
    output = path.with_suffix(".tech.json")
    log = invoke(
        [
            os.environ["SHADOW_DOVER_PYTHON"],
            "-I",
            "-B",
            runner,
            "--noncommercial",
            "--device",
            "cuda",
            path,
            output,
        ]
    )
    (stats,) = [
        json.loads(s.removeprefix("CUDA_STATS "))
        for s in log.splitlines()
        if s.startswith("CUDA_STATS ")
    ]
    cpu = read(media.with_suffix(".tech.json"))
    cuda = read(output)
    assert cpu["backend"].endswith(" CPU") and cuda["backend"].endswith(" CUDA")
    assert stats["peakBytes"] > 0
    for key in ("asset", "protocol", "revision", "stream", "sha256", "seed"):
        assert cpu[key] == cuda[key], key
    assert len(cpu["segments"]) == len(cuda["segments"]) == 3
    for a, b in zip(cpu["segments"], cuda["segments"]):
        assert all(a[k] == b[k] for k in ("first", "pts", "xy"))
    invoke(
        [os.environ["QUALITY_TEST"], "--ignored", "--exact", "quality::tests::comparison_sample"],
        QUALITY_SAMPLE=str(path),
    )
    report = read(path.with_suffix(".report.json"))
    track = report["tracks"][0]
    assert track["backend"] == cuda["backend"] and track["status"] == "measured"
    reference = [s["raw"] for s in cpu["segments"]]
    actual = [s["raw"] for s in track["windows"]]
    assert len(actual) == 3
    delta = max(abs(x - y) for x, y in zip(reference, actual))
    assert delta < 0.001, (media.name, delta)
    return dict(
        file=media.name,
        cpu=reference,
        cuda=actual,
        maxDelta=delta,
        toolMs=cuda["elapsed_ms"],
        encoderMs=report["elapsedMs"],
        **stats,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--noncommercial", action="store_true", required=True)
    parser.add_argument("matrix", type=Path)
    parser.add_argument("result", type=Path)
    args = parser.parse_args()
    if not __debug__ or os.environ.get("QUALITY_BENCH_CONSENT") != "cc-by-4.0+noncommercial":
        parser.error("Requires explicit benchmark consent with assertions enabled")
    runner = Path(os.environ["SHADOW_DOVER_ROOT"]) / "independent_technical.py"
    names = ["ref.mkv"]
    for codec in ("h264", "hevc", "vp9", "av1"):
        for crf in (16, 29, 45) if codec in ("h264", "hevc") else (18, 34, 58):
            names.append(f"{codec}-{crf}.mkv")
    rows = []
    with tempfile.TemporaryDirectory(dir=args.result.parent) as scratch:
        for name in names:
            row = verify(Path(scratch), args.matrix / name, runner)
            print(name, row["maxDelta"], flush=True)
            rows.append(row)

    def ranking(field):
        return sorted(names, key=lambda name: sum(rows[names.index(name)][field]))

    assert ranking("cpu") == ranking("cuda")
    args.result.write_text(json.dumps(rows, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
