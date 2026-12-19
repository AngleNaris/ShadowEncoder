"""Drive transcode through the signed application's production GUI task bridge."""
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from time import monotonic, sleep
import sys

ROOT = Path(__file__).resolve().parents[1]
APP = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else (
    ROOT / "src-tauri/target/aarch64-apple-darwin/release/bundle/macos/ShadowEncoder.app"
)
CLI = APP / "Contents/MacOS/shadowencoder-cli"
MAIN = APP / "Contents/MacOS/shadowencoder"
MEDIA = APP / "Contents/Resources/media"


def capture(args, env):
    return subprocess.check_output(args, env=env, text=True, timeout=15)


def agent(env, *args):
    response = json.loads(subprocess.run([CLI, *args], env=env, text=True, stdout=subprocess.PIPE, timeout=15).stdout)
    if not response["ok"]:
        raise RuntimeError(response["error"])
    return response["result"]


subprocess.run(["codesign", "--verify", "--deep", "--strict", APP], check=True)
with TemporaryDirectory(prefix="se.", dir="/tmp") as workspace:
    home = Path(workspace)
    env = dict(os.environ, HOME=workspace, PATH="/usr/bin:/bin", SHADOWENCODER_VIDEOTOOLBOX="1")
    for name in ("SHADOW_RUNTIME_FFMPEG", "SHADOW_RUNTIME_FFPROBE", "SHADOW_MANAGED_PRODUCT_ID"):
        env.pop(name, None)
    print(capture([MAIN, "--shadow-self-test"], env).strip())
    movie = home / "本地 样片.mov"
    subprocess.run([MEDIA / "ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                    "testsrc2=s=128x128:r=24:d=1", "-c:v", "mpeg4", movie], env=env, check=True)
    ffmpeg_wrapper = home / "ffmpeg"
    force_failure = home / "force-hardware-failure"
    failure_observed = home / "hardware-failure-observed"
    ffmpeg_wrapper.write_text(
        "#!/bin/sh\n"
        'case "$*" in *"-progress pipe:2"*"-allow_sw 0"*)\n'
        '  if [ -f "$HOME/force-hardware-failure" ]; then\n'
        '    : > "$HOME/hardware-failure-observed"\n'
        '    echo "Injected hardware encoder error" >&2\n'
        '    exit 1\n'
        '  fi;;\n'
        'esac\n'
        'exec "$WAVE2_REAL_FFMPEG" "$@"\n'
    )
    ffmpeg_wrapper.chmod(0o700)
    env["WAVE2_REAL_FFMPEG"] = str(MEDIA / "ffmpeg")
    env["SHADOW_RUNTIME_FFMPEG"] = str(ffmpeg_wrapper)
    with subprocess.Popen([MAIN], env=env) as app:
        try:
            endpoint = home / "Library/Application Support/com.shadowencoder.app/agent.sock"
            deadline = monotonic() + 12
            while not endpoint.is_socket():
                if app.poll() is not None or monotonic() >= deadline:
                    raise RuntimeError("Packaged GUI did not open its local Agent socket")
                sleep(0.1)
            # Let the initial renderer preset hydration finish.
            sleep(1)
            source = agent(env, "source", "add", str(movie))
            agent(env, "source", "select", source["id"], "--revision", str(source["revision"]))
            for label, mode in [("software", "crf"), ("hardware", "bitrate"), ("fallback", "bitrate")]:
                if label == "fallback":
                    force_failure.touch()
                preset = agent(env, "preset", "create", "--type", "encode", "--name", f"macOS {label}")
                for field, value in [
                    ("videoCodec", "libx264"), ("fps", "24"), ("tune", "none"),
                    ("rateMode", mode), ("videoBitrate", "800")
                ]:
                    preset = agent(env, "preset", "set", preset["id"], field, value,
                                   "--revision", str(preset["revision"]))
                task = agent(env, "task", "start", "encode", "--preset", preset["id"], "--scope",
                             "selected", "--revision", str(preset["revision"]))
                deadline = monotonic() + 25
                while task["status"] not in {"completed", "failed", "canceled", "cancelled"}:
                    if app.poll() is not None or monotonic() >= deadline:
                        raise RuntimeError(f"GUI task did not finish: {task['status']}")
                    sleep(0.2)
                    task = agent(env, "task", "show", task["id"], "--json")
                assert task["status"] == "completed", task
                output, = task["outputPaths"]
                assert Path(output).resolve().parent == home.resolve()
                details = json.loads(capture([
                    MEDIA / "ffprobe", "-v", "error", "-select_streams", "v:0",
                    "-show_entries", "stream=codec_name,width,height,nb_frames,encoder:stream_tags=encoder",
                    "-of", "json", output], env))["streams"][0]
                assert (details["codec_name"], details["width"], details["height"]) == ("h264", 128, 128)
                assert int(details["nb_frames"]) == 24
                expected = "h264_videotoolbox" if label == "hardware" else "libx264"
                assert details["tags"]["encoder"].endswith(expected), details
                if label == "fallback":
                    assert failure_observed.is_file()
                print(json.dumps({"mode": label, **details}))
        finally:
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()
