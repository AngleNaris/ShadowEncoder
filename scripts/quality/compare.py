"""Isolated Windows benchmark. See docs/verification/quality-comparison-20261223.md."""

import argparse
import csv
import ctypes
import json
import os
import re
import subprocess as sp
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ff = Path(os.environ["QUALITY_FF"])
flags = {"creationflags": sp.CREATE_NO_WINDOW, "stdin": sp.DEVNULL}
video = {
    "h264": ("libx264 -preset fast", [45, 29, 16]),
    "hevc": ("libx265 -preset fast -x265-params pools=2:log-level=error", [45, 29, 16]),
    "vp9": ("libvpx-vp9 -b:v 0 -cpu-used 4 -row-mt 1", [58, 34, 18]),
    "av1": ("libaom-av1 -b:v 0 -cpu-used 7 -row-mt 1", [58, 34, 18]),
}


def encode(*args):
    sp.run(
        [ff / "ffmpeg.exe", "-nostdin", "-v", "error", "-n", "-filter_threads", "1", *args],
        check=True,
        **flags,
    )


def pictures():
    graph = (
        "mandelbrot=s=640x360:r=24:maxiter=250:end_pts=220,"
        "format=yuv420p,drawbox=x=0:y=220:w=iw:h=140:c=black@0.75:t=fill,"
        "drawtext=fontfile=arial.ttf:text='SHADOW  0123456789':fontsize=28:"
        "x=15+13*t:y=265:fontcolor=white,"
        "drawgrid=w=45:h=45:t=1:c=gray@0.25,noise=alls=5:all_seed=71:allf=t"
    )
    with (out / "arial.ttf").open("xb") as font:
        font.write(Path(os.environ["WINDIR"], "Fonts/arial.ttf").read_bytes())
    encode("-f", "lavfi", "-i", graph, "-frames:v", "216", "-c:v", "ffv1", "-threads", "1", "ref.mkv")

    def variant(item):
        name, opts, crf = item
        encode(
            "-i",
            "ref.mkv",
            "-c:v",
            *opts.split(),
            "-crf",
            str(crf),
            "-threads",
            "3",
            "-g",
            "48",
            f"{name}-{crf}.mkv",
        )

    with ThreadPoolExecutor(3) as pool:
        list(pool.map(variant, [(k, opts, q) for k, (opts, qs) in video.items() for q in qs]))


# Sample the Windows peak working set of this process only, excluding child processes.
def measure(cmd, log, **kwargs):
    info = (ctypes.c_size_t * 10)()
    start = time.perf_counter()
    with log.open("wb") as stream:
        proc = sp.Popen(cmd, stdout=stream, stderr=sp.STDOUT, **flags, **kwargs)
        while proc.poll() is None:
            ctypes.windll.psapi.GetProcessMemoryInfo(
                ctypes.c_void_p(proc._handle), info, ctypes.sizeof(info)
            )
            time.sleep(0.05)
    if proc.returncode or not info[1]:
        raise RuntimeError(log.read_text(errors="replace")[-1400:])
    return {
        "wall_ms": round(1000 * (time.perf_counter() - start)),
        "peak_mib": round(info[1] / 2**20, 1),
    }


def external(media):
    print(media.name, flush=True)
    tool = Path(os.environ["DOVER_TOOL"]).resolve()
    result = media.with_suffix(".tech.json")
    stats = measure(
        [sys.executable, tool, "--noncommercial", media, result],
        media.with_suffix(".tool.log"),
        cwd=tool.parent,
    )
    if stats["peak_mib"] < 100:
        raise ValueError("Use the real CPython executable, not a venv launcher")
    media.with_suffix(".tool.json").write_text(json.dumps(stats))


def sounds():
    import math
    import random
    import wave
    from array import array

    rng = random.Random(71)
    pcm = array("h")
    for n in range(48000 * 12):
        t = n / 48000
        beat = t % 0.5
        tick = t % 0.125
        key = [220, 330, 392, 494, 440, 294, 370, 247][int(t * 2) % 8]
        kick = (
            0.32
            * math.sin(math.tau * (55 * beat + 3 * (1 - math.exp(-50 * beat))))
            * math.exp(-12 * beat)
        )
        hat = rng.uniform(-0.22, 0.22) * math.exp(-90 * tick)
        chord = sum(math.sin(math.tau * key * beat * i) / i for i in range(1, 22))
        mid = 0.19 * chord * math.exp(-4 * beat) + kick + hat
        for f in (1.5, 1.25):
            side = 0.11 * math.sin(math.tau * key * f * beat) * math.sin(math.tau * beat)
            pcm.append(round(32767 * (mid + side)))
    with wave.open("pcm.wav", "wb") as dest:
        dest.setparams((2, 2, 48000, 0, "NONE", ""))
        dest.writeframes(pcm.tobytes())
    for name, codec, ext in [
        ("aac", "aac", "m4a"),
        ("opus", "libopus", "opus"),
        ("mp3", "libmp3lame", "mp3"),
    ]:
        for rate in (32, 96, 256):
            encode(
                "-i",
                "pcm.wav",
                "-c:a",
                codec,
                "-b:a",
                f"{rate}k",
                "-ar",
                "48000",
                f"{name}-{rate}.{ext}",
            )
    for name, opts in [
        ("flac.flac", []),
        ("mono.wav", ["-ac", "1"]),
        ("rate44.wav", ["-ar", "44100"]),
        ("rate8.wav", ["-ar", "8000"]),
        ("anti.wav", ["-af", "pan=stereo|c0=c0|c1=-1*c0"]),
        ("tail.wav", ["-t", "10.001"]),
        ("limit.m4a", ["-t", "10", "-b:a", "96k"]),
    ]:
        encode("-i", "pcm.wav", *opts, name)


def samples():
    return sorted(
        p for p in out.iterdir() if p.suffix in (".wav", ".m4a", ".mp3", ".opus", ".flac", ".mkv")
    )


def scan():
    graph = Path(os.environ["QUALITY_LAB"]) / "pq-fp32-v1.onnx"
    registry = out / "models.json"
    entry = {
        "path": str(graph),
        "source": "managed",
        "version": "fp32-v1",
        "bytes": 387602601,
        "sha256": "72f3cc04d2b371632f9aba6cd802fb59051043578bb4e99af882c214804369a2",
    }
    registry.write_text(json.dumps({"schemaVersion": 1, "models": {"audiobox-pq": entry}}))
    env = dict(os.environ, SHADOW_MODELS_MANIFEST=str(registry), SHADOW_MODEL_AUDIOBOX_PQ=str(graph))
    for media in samples():
        print(media.name, flush=True)
        stats = measure(
            [
                os.environ["QUALITY_TEST"],
                "--ignored",
                "--exact",
                "quality::tests::comparison_sample",
                "--nocapture",
            ],
            media.with_suffix(".scan.log"),
            env=dict(env, QUALITY_SAMPLE=str(media)),
        )
        media.with_suffix(".scan.json").write_text(json.dumps(stats))


def read(path):
    return json.loads(path.read_bytes())


def psnr(media):
    result = sp.run(
        [
            ff / "ffmpeg.exe",
            "-nostdin",
            "-i",
            media,
            "-i",
            "ref.mkv",
            "-filter_complex",
            "psnr",
            "-f",
            "null",
            "-",
        ],
        stderr=sp.PIPE,
        check=True,
        **flags,
    )
    return float(re.search(rb"PSNR .*average:([\d.]+)", result.stderr)[1])


def signal(media):
    import numpy as np

    data = sp.check_output([ff / "ffmpeg.exe", "-v", "error", "-i", media, "-f", "f32le", "-"], **flags)
    return np.frombuffer(data, dtype="<f4").astype(float)


def row(media, reference):
    import numpy as np

    probe = json.loads(
        sp.check_output(
            [ff / "ffprobe.exe", "-v", "error", "-show_streams", "-of", "json", media], **flags
        )
    )["streams"][0]
    report = read(media.with_suffix(".report.json"))
    stats = read(media.with_suffix(".scan.json"))
    t = report["tracks"][0]
    if t["status"] != {"anti": "unavailable", "tail": "partial"}.get(media.stem, "measured"):
        raise ValueError((media, t["status"], t["reason"]))
    v = t["kind"] == "video"
    tool = read(media.with_suffix(".tool.json")) if v else {}
    metrics = t["metrics"]
    snr = None
    if media.stem.split("-")[0] in ("aac", "mp3", "opus", "flac"):
        x = signal(media)
        assert x.shape == reference.shape
        error = np.sum((reference - x) ** 2)
        snr = round(10 * np.log10(np.sum(reference**2) / error), 5) if error else "inf"
    if v:
        assert tool["peak_mib"] > 100 and probe["r_frame_rate"] == "24/1"
        assert probe["width"] == 640 and probe["height"] == 360
        segments = read(media.with_suffix(".tech.json"))["segments"]
        ref = read(out / "ref.tech.json")["segments"]
        assert [{k: w[k] for k in ("first", "xy", "pts")} for w in segments] == [
            {k: w[k] for k in ("first", "xy", "pts")} for w in ref
        ]
    d = {
        "file": media.name,
        "kind": t["kind"],
        "codec": probe["codec_name"],
        "size_bytes": media.stat().st_size,
        "seconds": t["duration"],
        "file_kbps": round(media.stat().st_size * 0.008 / t["duration"], 3),
        "video": "640x360 24p yuv420p" if v else None,
        "hz": t.get("sampleRate"),
        "channels": t.get("channels"),
        "model": t["model"],
        "status": t["status"],
        "raw": t["raw"],
        "covered_s": t["coveredSeconds"],
        "reason": t["reason"],
        "psnr_db": psnr(media) if v and media.stem != "ref" else None,
        "snr_db": snr,
        "scan_ms": report["elapsedMs"],
        "track_ms": t["elapsedMs"],
        "process_ms": stats["wall_ms"],
        "peak_mib": stats["peak_mib"],
        "tool_ms": t.get("external", {}).get("ms"),
        "tool_wall_ms": tool.get("wall_ms"),
        "tool_peak_mib": tool.get("peak_mib"),
        "sha256": report["asset"],
    }
    for i in range(3):
        w = t["windows"][i] if i < len(t["windows"]) else {}
        for key in ("start", "end", "samples", "raw", "ms"):
            d[f"w{i + 1}_{key}"] = w.get(key)
    for key in (
        "block",
        "blur",
        "signalstats.YDIF",
        "aphasemeter.phase",
        "aspectralstats.1.rolloff",
        "aspectralstats.2.rolloff",
    ):
        d[key + "_mean"] = metrics.get(key, {}).get("mean")
    for key in ("lufs", "lraLu", "truePeakDbtp", "overall.samples"):
        d[key] = metrics.get(key)
    d["cambi"] = json.dumps(t.get("cambi", []))
    d["events"] = json.dumps(t["events"])
    d["diagnostics"] = json.dumps(metrics, separators=(",", ":"))
    return d


def export():
    reference = signal("pcm.wav")
    rows = [row(m, reference) for m in samples()]
    assert len(rows) == 30
    with open("comparison.csv", "w", newline="", encoding="utf-8-sig") as stream:
        writer = csv.DictWriter(stream, list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("stage", choices=["video", "audio", "external", "scan", "csv"])
    parser.add_argument("directory", type=Path)
    parser.add_argument("--noncommercial", action="store_true")
    args = parser.parse_args()
    out = args.directory.resolve()
    out.mkdir(parents=True, exist_ok=True)
    os.chdir(out)
    if args.stage == "video":
        pictures()
    elif args.stage == "external":
        if not args.noncommercial:
            parser.error("Requires explicit --noncommercial for separate DOVER++ tool")
        with ThreadPoolExecutor(3) as pool:
            list(pool.map(external, sorted(out.glob("*.mkv"))))
    elif args.stage == "audio":
        sounds()
    elif args.stage == "scan":
        scan()
    elif args.stage == "csv":
        export()
