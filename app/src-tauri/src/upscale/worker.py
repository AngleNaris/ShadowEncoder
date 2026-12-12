"""Windows ComfyUI worker. JSON request on stdin, JSON Lines events on stdout."""

import asyncio
import contextlib
import hashlib
import importlib
import json
import math
import os
import queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from pathlib import Path

try:
    import requests
except ImportError:
    sys.exit("超分 Python 缺少 requests，请安装到 SHADOW_UPSCALE_PYTHON 指定的环境")

# 首版预设门槛（GiB）。16 GB / 32 GB 级设备上报的容量可能略低。
MODELS = {
    "hypir": {"label": "HYPIR 2×", "kind": "image", "vram": 8},
    "seedvr2": {"label": "SeedVR2 7B FP8", "kind": "image", "vram": 15, "compute": 8},
    "recavsr": {
        "label": "ReCaVSR INT8",
        "kind": "video",
        "vram": 15,
        "compute": 8,
        "ram": 30,
    },
}
HTTP = requests.Session()
HTTP.trust_env = False  # Loopback requests must stay on this machine.
GIB = 1024**3
NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)


def dependency(module, package=None):
    try:
        return importlib.import_module(module)
    except (ImportError, OSError) as error:
        raise RuntimeError(f"超分 Python 缺少或无法加载 {package or module}：{error}") from error


def progress(request, phase, completed=None, total=None, detail=None):
    if not request.get("stream"):
        return
    print(json.dumps({"type": "progress", "phase": phase, "completed": completed,
                      "total": total, "detail": detail}, ensure_ascii=False), flush=True)


def check_cancel(request):
    if request.get("cancel") and Path(request["cancel"]).exists():
        raise InterruptedError("已取消")


def api(url, path, payload=None):
    if payload is None:
        response = HTTP.get(url + path, timeout=12)
    else:
        response = HTTP.post(url + path, json=payload, timeout=30)
    if not response.ok:
        raise RuntimeError(
            f"ComfyUI {path}：{response.status_code} {response.text[:600]}"
        )
    return response.json() if response.content else None


def argument(argv, key, fallback):
    for i, arg in enumerate(argv):
        if arg.startswith(key + "=") and arg[len(key) + 1:]:
            return Path(arg[len(key) + 1:])
        if arg == key and i + 1 < len(argv):
            return Path(argv[i + 1])
    return fallback


def connect(request):
    for port in (8000, 8188):
        url = f"http://127.0.0.1:{port}"
        try:
            stats = api(url, "/system_stats")
            break
        except (requests.RequestException, RuntimeError):
            continue
    else:
        raise RuntimeError("请启动本机 ComfyUI，监听 127.0.0.1:8000 或 8188")
    argv = stats["system"]["argv"]
    base = argument(argv, "--base-directory", Path(argv[0]).resolve().parent)
    models = argument(argv, "--models-directory", base / "models")
    if request["dir"] and Path(request["dir"]).resolve() != models.resolve():
        raise ValueError(f"当前 ComfyUI 使用的模型目录为 {models}")
    custom_temp = argument(argv, "--temp-directory", None)
    folders = (
        models,
        argument(argv, "--input-directory", base / "input"),
        argument(argv, "--output-directory", base / "output"),
        (custom_temp if custom_temp is not None else base) / "temp",
    )
    return url, stats, folders


def is_installed(folder, files):
    return all(
        (folder / f["path"]).is_file()
        and (folder / f["path"]).stat().st_size == f["size"]
        for f in files
    )


def gpu_capability(device):
    # Use the driver's telemetry, not a fresh CUDA context inside the worker.
    try:
        query = subprocess.run(
            ["nvidia-smi", "--query-gpu=index,name,compute_cap", "--format=csv,noheader"],
            capture_output=True, text=True, timeout=4, check=True, creationflags=NO_WINDOW,
        )
        rows = [line.split(",", 2) for line in query.stdout.splitlines()]
        exact = [major for _, name, major in rows if name.strip().lower() in device["name"].lower()]
        if exact and len(set(exact)) == 1:
            return int(exact[0].split(".")[0])
    except (OSError, ValueError, KeyError, subprocess.SubprocessError):
        pass
    return None


def seedvr2_memory(device):
    free = min(device.get("vram_free", 0), device.get("vram_total", 0)) / GIB
    # Leave room for activations and VAE on 16 GB cards. Unknown headroom takes the safe tier.
    blocks = 0 if free >= 22 else 16 if free >= 16 else 24 if free >= 12 else 36
    return blocks, "cpu" if blocks else "none"


def apply_seedvr2_memory(graph, blocks, offload):
    graph["2"]["inputs"].update(blocks_to_swap=blocks, swap_io_components=blocks >= 24)
    for node in ("2", "3", "4"):
        graph[node]["inputs"]["offload_device"] = offload


def infer_seedvr2(request, url, graph):
    try:
        return inference(request, url, graph)
    except RuntimeError as error:
        message = str(error).lower()
        if ("cuda" not in message or "out of memory" not in message
                or graph["2"]["inputs"]["blocks_to_swap"] == 36):
            raise
        check_cancel(request)
        apply_seedvr2_memory(graph, 36, "cpu")
        progress(request, "inference", detail="CUDA 显存不足，启用完整 CPU 换块重试一次")
        return inference(request, url, graph)


def text_state(request, models):
    files = request["catalog"]["text"]
    ready = models is not None and is_installed(models, files)
    return {"ready": ready, "state": "ready" if ready else ("missing" if models is not None else "unknown")}


def probe(request, url, stats, models):
    device = next((g for g in stats["devices"] if g["type"] == "cuda"), {})
    gpu = device.get("name", "未检测到 CUDA 显卡")
    shared_reason = "" if device and "NVIDIA" in gpu.upper() else "需要可用的 NVIDIA CUDA 推理设备"
    major = gpu_capability(device) if not shared_reason else None
    nodes = api(url, "/object_info")
    result = []
    for model, spec in MODELS.items():
        missing = [
            n["class_type"]
            for n in request["graphs"][model].values()
            if n["class_type"] not in nodes
        ]
        reason = shared_reason
        if not reason and missing:
            reason = "缺少 ComfyUI 节点：" + "、".join(missing)
        if not reason and major is not None and major < spec.get("compute", 0):
            reason = f"该预设需要 CUDA 计算能力 {spec['compute']}.0 或更高"
        if not reason and device["vram_total"] < spec["vram"] * 1024**3:
            reason = f"该预设至少需要 {spec['vram']} GiB 显存"
        if not reason and stats["system"]["ram_total"] < spec.get("ram", 0) * 1024**3:
            reason = f"该预设至少需要 {spec['ram']} GiB 系统内存"
        result.append(
            {
                "id": model,
                "label": spec["label"],
                "kind": spec["kind"],
                "compatible": not reason,
                "reason": reason,
                "installed": is_installed(models, request["catalog"][model]),
            }
        )
    return {"gpu": gpu, "models": result, "modelDir": str(models), "connected": True,
            "textModel": text_state(request, models), "vramFree": device.get("vram_free")}


def download(request, models, files):
    total = sum(f["size"] for f in files)
    done = 0
    progress(request, "download", done, total)
    for f in files:
        check_cancel(request)
        dest = models / f["path"]
        if dest.exists():
            if (
                dest.stat().st_size != f["size"]
                or file_hash(dest, request) != f["sha256"]
            ):
                raise ValueError(f"已有文件校验失败，请移走后重试：{dest}")
            done += f["size"]
            progress(request, "download", done, total, dest.name)
            continue
        dest.parent.mkdir(parents=True, exist_ok=True)
        digest = hashlib.sha256()
        temp = dest.with_name(dest.name + "." + uuid.uuid4().hex + ".part")
        next_event = 0.0
        try:
            with (
                requests.get(f["url"], stream=True, timeout=(15, 60)) as response,
                temp.open("xb") as out,
            ):
                response.raise_for_status()
                for chunk in response.iter_content(1024 * 1024):
                    check_cancel(request)
                    out.write(chunk)
                    digest.update(chunk)
                    done += len(chunk)
                    if time.monotonic() >= next_event:
                        progress(request, "download", done, total, dest.name)
                        next_event = time.monotonic() + 0.2
            if temp.stat().st_size != f["size"] or digest.hexdigest() != f["sha256"]:
                raise ValueError(f"下载校验失败：{dest.name}")
            check_cancel(request)
            temp.rename(dest)
            progress(request, "download", done, total, dest.name)
        finally:
            temp.unlink(missing_ok=True)


def file_hash(path, request):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(4 * 1024**2), b""):
            check_cancel(request)
            digest.update(block)
    return digest.hexdigest()


@contextlib.contextmanager
def progress_socket(request, url):
    # aiohttp ships with ComfyUI. History remains authoritative if progress drops.
    aiohttp = dependency("aiohttp")
    client = uuid.uuid4().hex
    state = {"job": None, "events": []}
    done, ready = threading.Event(), threading.Event()

    async def read():
        try:
            async with aiohttp.ClientSession(timeout=aiohttp.ClientTimeout(total=None, connect=2)) as session:
                async with session.ws_connect(url + "/ws", params={"clientId": client}) as ws:
                    ready.set()
                    while not done.is_set():
                        try:
                            msg = await asyncio.wait_for(ws.receive(), timeout=0.25)
                        except asyncio.TimeoutError:
                            continue
                        if msg.type in (aiohttp.WSMsgType.CLOSED, aiohttp.WSMsgType.ERROR):
                            break
                        if msg.type != aiohttp.WSMsgType.TEXT:
                            continue
                        event = msg.json()
                        data = event.get("data", {})
                        if not state["job"] or data.get("prompt_id") != state["job"]:
                            continue
                        if event["type"] == "progress":
                            state["events"][:] = [(data.get("value"), data.get("max"))]
                        elif event["type"] == "execution_start":
                            state["events"][:] = [(None, None)]
        except (OSError, ValueError, KeyError, asyncio.TimeoutError, aiohttp.ClientError):
            pass
        finally:
            ready.set()

    reader = threading.Thread(target=lambda: asyncio.run(read()), daemon=True)
    reader.start()
    ready.wait(timeout=2.5)
    try:
        yield client, state
    finally:
        done.set()
        reader.join(timeout=1)


class RecaTemp:
    """Only collect UUID files seen while this same prompt owned the running slot."""

    def __init__(self, root):
        self.root = root / "recavsr"
        self.before = self.files()
        self.last = self.before
        self.running = False
        self.owned = set()

    def files(self):
        if self.root.is_symlink() or self.root.resolve() != self.root.absolute():
            return set()
        return {p for p in self.root.glob("*.mp4") if not p.is_symlink() and p.is_file()
                and len(p.stem) == 32 and all(c in "0123456789abcdef" for c in p.stem)}

    def observe(self, queue, job):
        running = queue.get("queue_running", [])
        current = len(running) == 1 and running[0][1] == job
        files = self.files()
        if current and self.running:
            self.owned.update(files - self.last)
        self.last, self.running = files, current

    def match_output(self, request, enhanced):
        # If the first poll missed creation, match encoded video packets, not timestamps
        # or directory order. SaveVideo may have remuxed the MP4.
        candidates = self.files() - self.before - self.owned
        if not candidates:
            return

        def digest(file):
            cmd = [request["ffmpeg"], "-v", "error", "-i", str(file), "-map", "0:v:0",
                   "-c", "copy", "-f", "streamhash", "-"]
            out = subprocess.run(cmd, capture_output=True, timeout=20, creationflags=NO_WINDOW)
            return out.stdout if out.returncode == 0 and out.stdout.strip() else None

        with contextlib.suppress(OSError, subprocess.TimeoutExpired):
            expected = digest(enhanced)
            if expected:
                matches = [p for p in candidates if digest(p) == expected]
                if len(matches) == 1:
                    self.owned.add(matches[0])

    def clean(self):
        for file in self.owned:
            with contextlib.suppress(OSError):
                file.unlink(missing_ok=True)


def inference(request, url, graph, recatemp=None):
    check_cancel(request)
    with progress_socket(request, url) as (client, state):
        check_cancel(request)
        job = api(url, "/prompt", {"prompt": graph, "client_id": client})["prompt_id"]
        state["job"] = job
        return wait_result(request, url, job, state, recatemp)


def cuda_free(stats):
    return next((d.get("vram_free") for d in stats["devices"] if d["type"] == "cuda"), None)


def release_idle(url, queue, before=None):
    # /free only schedules collection. A wakeup during ComfyUI's own GC can be missed.
    for delay in (0.5, 1.0, 1.5):
        if queue.get("queue_running") != [] or queue.get("queue_pending") != []:
            return
        api(url, "/free", {"unload_models": True, "free_memory": True})
        if not before:
            return
        time.sleep(delay)
        available = cuda_free(api(url, "/system_stats"))
        if available is None or available >= before - GIB // 2:
            return
        queue = api(url, "/queue")


def stop_prompt(url, job, recatemp, before=None):
    with contextlib.suppress(requests.RequestException, RuntimeError):
        api(url, "/queue", {"delete": [job]})
    queue = api(url, "/queue")
    if not any(entry[1] == job for entry in queue["queue_running"]):
        if any(entry[1] == job for entry in queue["queue_pending"]):
            raise RuntimeError("任务仍在队列中")
        # A short prompt may have finished between our last poll and cancellation.
        if not queue["queue_running"] and not queue["queue_pending"] and job in api(url, "/history/" + job):
            release_idle(url, queue, before)
        return
    api(url, "/interrupt", {"prompt_id": job})
    # Custom nodes can finish a GPU block or close a video writer after /interrupt.
    # Keep the worker, scratch files and active lock alive until the slot clears.
    deadline = time.monotonic() + 120
    while any(entry[1] == job for entry in queue["queue_running"]):
        if time.monotonic() >= deadline:
            raise TimeoutError("等待节点停止超时")
        if recatemp:
            recatemp.observe(queue, job)
        time.sleep(0.2)
        queue = api(url, "/queue")
    release_idle(url, queue, before)


def wait_result(request, url, job, state, recatemp):
    progress(request, "queued", detail="等待 ComfyUI")
    last = None
    try:
        while True:
            check_cancel(request)
            if recatemp:
                recatemp.observe(api(url, "/queue"), job)
            if state["events"]:
                event = state["events"][-1]
                if event != last:
                    progress(request, "inference", *event)
                    last = event
            record = api(url, "/history/" + job).get(job)
            if record:
                with contextlib.suppress(Exception):
                    release_idle(url, api(url, "/queue"), request.get("vramBefore"))
                check_cancel(request)
                if record["status"]["status_str"] != "success":
                    messages = record["status"].get("messages", [])
                    failure = next(
                        (
                            m[1].get("exception_message")
                            for m in messages
                            if m[0] == "execution_error"
                        ),
                        None,
                    )
                    raise RuntimeError(failure or "ComfyUI 推理中断")
                for node in record["outputs"].values():
                    for key in ("images", "video", "videos", "gifs"):
                        for item in node.get(key, []):
                            if item.get("type") == "output":
                                return item
                raise RuntimeError("推理完成但未返回输出")
            time.sleep(0.5)
    except BaseException as error:
        try:
            stop_prompt(url, job, recatemp, request.get("vramBefore"))
        except Exception as cleanup:
            if isinstance(error, InterruptedError):
                raise RuntimeError(f"无法确认 ComfyUI 已停止任务 {job}：{cleanup}") from cleanup
        if recatemp and recatemp.owned:
            # Windows may still have a writer on the owned file during interruption.
            for _ in range(10):
                recatemp.clean()
                if not any(p.exists() for p in recatemp.owned):
                    break
                time.sleep(0.2)
        raise


def detector(request, models):
    cv2 = dependency("cv2", "opencv-python")
    files = request["catalog"]["text"]
    if not is_installed(models, files):
        raise ValueError("自动文字保护模型未下载，请先下载文字模型（text）或关闭自动文字保护")
    db = cv2.dnn_TextDetectionModel_DB(str(models / files[0]["path"]))
    db.setBinaryThreshold(0.3)
    db.setPolygonThreshold(0.5)
    db.setUnclipRatio(1.6)
    # Model.setInputScale takes a scalar. Per-channel normalization is applied
    # explicitly before DB swaps the BGR input into the model's RGB order.
    db.setInputMean((0, 0, 0))
    db.setInputScale(1)
    db.setInputSwapRB(True)
    return db


def auto_mask(original, db):
    cv2 = dependency("cv2", "opencv-python")
    np = dependency("numpy")
    h, w = original.shape[:2]
    out = np.zeros((h, w), np.uint8)
    if db is not None:
        factor = min(1.0, 1280 / max(w, h))
        size = tuple(max(32, round(v * factor / 32) * 32) for v in (w, h))
        db.setInputSize(size)
        sample = cv2.resize(original, size, interpolation=cv2.INTER_AREA) if factor < 1 else original
        normal = sample.astype(np.float32)
        normal /= 255
        normal -= np.array((0.406, 0.456, 0.485), dtype=np.float32)
        normal /= np.array((0.225, 0.224, 0.229), dtype=np.float32)
        polygons, _ = db.detect(normal)
        for polygon in polygons:
            if factor < 1:
                polygon = np.rint(polygon * (w / size[0], h / size[1])).astype(np.int32)
            cv2.fillPoly(out, [polygon], 255)
    return out


def protect(original, enhanced, db, rect, mask=None):
    cv2 = dependency("cv2", "opencv-python")
    np = dependency("numpy")

    h, w = original.shape[:2]
    mask = auto_mask(original, db) if mask is None else mask.copy()
    if rect:
        x, y, rw, rh = rect
        mask[
            int(y * h) : math.ceil((y + rh) * h), int(x * w) : math.ceil((x + rw) * w)
        ] = 255
    if not mask.any():
        return enhanced
    radius = max(1, min(6, round(min(h, w) * 0.003)))
    kernel = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (2 * radius + 1, 2 * radius + 1))
    mask = cv2.GaussianBlur(cv2.dilate(mask, kernel), (0, 0), sigmaX=max(0.8, radius * 0.75))
    size = enhanced.shape[1::-1]
    ref = cv2.resize(original, size, interpolation=cv2.INTER_LANCZOS4)
    alpha = (
        cv2.resize(mask, size, interpolation=cv2.INTER_LINEAR).astype(np.float32) / 255
    )
    return cv2.blendLinear(ref, enhanced, alpha, 1 - alpha)


class TemporalMask:
    def __init__(self, db, angle=0):
        self.db, self.current, self.target = db, None, None
        angle = round(angle) % 360
        self.turns = angle // 90 if angle % 90 == 0 else 0

    def update(self, frame, index):
        if self.db is None:
            return None
        cv2 = dependency("cv2", "opencv-python")
        if index % 3 == 0:
            if self.turns:
                np = dependency("numpy")
                mask = auto_mask(np.rot90(frame, self.turns), self.db)
                self.target = np.ascontiguousarray(np.rot90(mask, -self.turns))
            else:
                self.target = auto_mask(frame, self.db)
        self.current = (self.target if self.current is None else
                        cv2.addWeighted(self.current, 0.45, self.target, 0.55, 0))
        return self.current


def save_image(source, enhanced, dest, db, rect):
    Image = dependency("PIL.Image", "Pillow")
    ImageOps = dependency("PIL.ImageOps", "Pillow")

    with Image.open(source) as img, Image.open(enhanced) as result:
        original = ImageOps.exif_transpose(img)
        validate_size(original.size, result.size)
        pixels = result.convert("RGB")
        if db is not None or rect:
            cv2 = dependency("cv2", "opencv-python")
            np = dependency("numpy")

            def bgr(im):
                return cv2.cvtColor(np.array(im.convert("RGB")), cv2.COLOR_RGB2BGR)

            pixels = Image.fromarray(
                cv2.cvtColor(
                    protect(bgr(original), bgr(pixels), db, rect), cv2.COLOR_BGR2RGB
                )
            )
        if "A" in original.getbands() or "transparency" in original.info:
            alpha = original.convert("RGBA").getchannel("A").resize(pixels.size, Image.Resampling.LANCZOS)
            # On partially transparent edges use an alpha-aware resize so hidden
            # RGB from the inference result cannot produce colored halos.
            edge = original.convert("RGBA").resize(pixels.size, Image.Resampling.LANCZOS)
            from PIL import ImageChops
            blend = ImageChops.invert(alpha).point(lambda x: max(0, min(255, (x - 63) * 2)))
            pixels = Image.composite(edge.convert("RGB"), pixels, blend)
            pixels.putalpha(alpha)
        pixels.save(dest)


def validate_size(source_size, result_size):
    expected = tuple(n * 2 for n in source_size)
    if tuple(result_size) != expected:
        raise ValueError(f"超分结果尺寸错误：实际 {result_size[0]}×{result_size[1]}，预期 {expected[0]}×{expected[1]}（2×），未保存")


def probe_media(request, file):
    command = [request["ffprobe"], "-v", "error", "-show_streams", "-show_format", "-of", "json", str(file)]
    out = subprocess.run(command, capture_output=True, timeout=30, creationflags=NO_WINDOW)
    if out.returncode:
        raise RuntimeError(f"无法读取视频规格：{out.stderr.decode('utf-8', 'replace').strip()}")
    return json.loads(out.stdout)


def video_stream(info):
    return next(s for s in info["streams"] if s["codec_type"] == "video" and not s.get("disposition", {}).get("attached_pic"))


def rotation(stream):
    return next((item["rotation"] for item in stream.get("side_data_list", ()) if "rotation" in item), 0)


def coded_rect(rect, angle):
    if not rect:
        return rect
    x, y, w, h = rect
    return {
        90: (max(0, 1-y-h), x, h, w),
        180: (max(0, 1-x-w), max(0, 1-y-h), w, h),
        270: (y, max(0, 1-x-w), h, w),
    }.get(round(angle) % 360, rect)


def copy_video_timeline(request, original_path, enhanced_path, dest):
    """Copy the model bitstream, assigning source timestamps by presentation order."""
    from bisect import bisect_right
    from fractions import Fraction

    av = dependency("av", "PyAV")
    with av.open(str(original_path)) as original:
        stream = original.streams.video[0]
        original_times = []
        for frame in original.decode(stream):
            check_cancel(request)
            if frame.pts is None:
                raise ValueError("原视频缺少画面时间戳，无法原样保留时序")
            original_times.append((frame.pts * frame.time_base,
                                   frame.duration * frame.time_base if frame.duration else 0))
    with av.open(str(enhanced_path)) as enhanced:
        stream = enhanced.streams.video[0]
        timing = []
        for packet in enhanced.demux(stream):
            check_cancel(request)
            if not packet.size:
                continue
            if packet.pts is None or packet.dts is None:
                raise ValueError("模型输出缺少视频包时间戳，无法无重编码封装")
            timing.append((packet.pts * packet.time_base, packet.dts * packet.time_base))
    encoded_times = sorted(t[0] for t in timing)
    expected_times = [t[0] for t in original_times]
    if (not timing or len(timing) != len(original_times)
            or len(set(encoded_times)) != len(timing)
            or any(a >= b for a, b in zip(expected_times, expected_times[1:]))):
        raise ValueError("模型输出帧数或时间戳与原视频不兼容，未保存")
    if encoded_times == expected_times:
        return enhanced_path

    source_by_pts = dict(zip(encoded_times, original_times))
    def map_dts(dts):
        if len(encoded_times) == 1:
            return expected_times[0] + dts - encoded_times[0]
        i = max(0, min(len(encoded_times) - 2, bisect_right(encoded_times, dts) - 1))
        ratio = (dts - encoded_times[i]) / (encoded_times[i + 1] - encoded_times[i])
        return expected_times[i] + ratio * (expected_times[i + 1] - expected_times[i])

    with av.open(str(enhanced_path)) as enhanced, av.open(str(dest), "w", format="mp4") as output:
        stream = enhanced.streams.video[0]
        timed = output.add_stream_from_template(stream)
        # Preserve sub-millisecond VFR offsets until final Matroska muxing.
        clock = Fraction(1, 90_000)
        timed.time_base = clock
        for index, packet in enumerate(p for p in enhanced.demux(stream) if p.size):
            check_cancel(request)
            pts, dts = timing[index]
            target_pts, duration = source_by_pts[pts]
            packet.stream, packet.time_base = timed, clock
            packet.pts, packet.dts = round(target_pts / clock), round(map_dts(dts) / clock)
            packet.duration = round(duration / clock)
            output.mux(packet)
            if index % 24 == 0:
                progress(request, "video", index + 1, len(timing), "无损重写视频时间戳")
    return dest


def encode_text_video(request, source, enhanced, dest, db, rect, frames, angle):
    from fractions import Fraction
    from itertools import zip_longest

    av = dependency("av", "PyAV")
    with (av.open(str(source)) as original, av.open(str(enhanced)) as result,
          av.open(str(dest), "w") as output):
        ref_stream = original.streams.video[0]
        sr_stream = result.streams.video[0]
        enc = output.add_stream("libx264", rate=ref_stream.average_rate or Fraction(30))
        enc.width, enc.height = sr_stream.width, sr_stream.height
        enc.pix_fmt = "yuv420p"
        enc.options = {"crf": "17"}
        enc.codec_context.time_base = ref_stream.time_base
        masks = TemporalMask(db, angle)
        for i, (ref, frame) in enumerate(zip_longest(original.decode(ref_stream), result.decode(sr_stream))):
            check_cancel(request)
            if ref is None or frame is None:
                raise RuntimeError("模型输出帧数与原片不一致")
            original_pixels = ref.to_ndarray(format="bgr24")
            pixels = protect(original_pixels, frame.to_ndarray(format="bgr24"),
                             db, rect, masks.update(original_pixels, i))
            frame = av.VideoFrame.from_ndarray(pixels, format="bgr24")
            frame.time_base, frame.pts = ref.time_base, ref.pts
            for packet in enc.encode(frame):
                output.mux(packet)
            if i % 6 == 0:
                progress(request, "video", i + 1, frames, "文字保护")
        for packet in enc.encode():
            output.mux(packet)


def mux_video(request, video, source, dest, original):
    angle = rotation(video_stream(original))
    cmd = [request["ffmpeg"], "-nostdin", "-loglevel", "error",
           "-progress", "pipe:1", "-stats_period", "0.2", "-nostats", "-copyts", "-noautorotate",
           "-display_rotation:v:0", str(angle), "-i", str(video), "-i", str(source),
           "-map", "0:v:0", "-map", "1:a?", "-map", "1:s?", "-map_metadata", "1",
           "-map_chapters", "1", "-c", "copy", "-avoid_negative_ts", "disabled"]
    subtitles = [s for s in original["streams"] if s["codec_type"] == "subtitle"]
    for idx, stream in enumerate(subtitles):
        if stream["codec_name"] == "mov_text":
            cmd += [f"-c:s:{idx}", "srt"]
    cmd.append(str(dest))
    duration = float(original.get("format", {}).get("duration", 0) or 0)
    stderr_file = dest.with_name("ffmpeg.stderr")
    with stderr_file.open("w+b") as err:
        with subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=err, text=True,
                              encoding="utf-8", errors="replace", creationflags=NO_WINDOW) as child:
            progress_lines = queue.Queue()

            def read():
                try:
                    for line in child.stdout:
                        if line.startswith("out_time_us="):
                            progress_lines.put(line)
                finally:
                    progress_lines.put(None)

            reader = threading.Thread(target=read, daemon=True)
            reader.start()
            try:
                while True:
                    check_cancel(request)
                    try:
                        line = progress_lines.get(timeout=0.2)
                    except queue.Empty:
                        continue
                    if line is None:
                        break
                    if duration > 0:
                        value = line.partition("=")[2].strip()
                        if value.lstrip("-").isdigit():
                            progress(request, "mux", max(0, int(value) / 1_000_000), duration)
                check_cancel(request)
                code = child.wait()
            except BaseException:
                child.kill()
                child.wait()
                raise
            finally:
                reader.join(timeout=1)
        if code:
            err.seek(0)
            raise RuntimeError("FFmpeg 无法封装超分视频：" + err.read().decode("utf-8", "replace").strip())
    actual = rotation(video_stream(probe_media(request, dest)))
    if (round(actual) - round(angle)) % 360:
        raise RuntimeError("输出未保留原视频 displaymatrix 旋转，未保存")


def save_video(request, source, enhanced, dest, db, rect):
    original = probe_media(request, source)
    input_stream, output_stream = video_stream(original), video_stream(probe_media(request, enhanced))
    validate_size((input_stream["width"], input_stream["height"]),
                  (output_stream["width"], output_stream["height"]))
    if db is not None or rect:
        video = dest.with_name("text.mkv")
        frame_count = input_stream.get("nb_frames")
        if not str(frame_count).isdigit():
            from fractions import Fraction
            try:
                frame_count = round(float(original["format"]["duration"]) * float(Fraction(input_stream["avg_frame_rate"])))
            except (ValueError, KeyError, ZeroDivisionError):
                frame_count = None
        else:
            frame_count = int(frame_count)
        angle = rotation(input_stream)
        encode_text_video(request, source, enhanced, video, db, coded_rect(rect, angle), frame_count, angle)
    else:
        video = copy_video_timeline(request, source, enhanced, dest.with_name("timed.mp4"))
    progress(request, "mux", detail="保留原音轨、字幕和显示旋转")
    mux_video(request, video, source, dest, original)

def render(request, url, folders):
    models, inputs, outputs, temp = folders
    source = Path(request["input"]).resolve(strict=True)
    dest = Path(request["destination"]).resolve()
    if dest.exists():
        raise FileExistsError(f"超分输出已存在：{dest}")
    rect = request["rect"]
    if rect and (
        len(rect) != 4
        or not all(math.isfinite(v) and 0 <= v <= 1 for v in rect)
        or min(rect[2:]) <= 0
        or rect[0] + rect[2] > 1.000001
        or rect[1] + rect[3] > 1.000001
    ):
        raise ValueError("文字保护框超出画面")
    model = request["model"]
    graph = request["graphs"][model]
    is_video = MODELS[model]["kind"] == "video"
    if not is_video:
        if source.suffix.lower() in (".heic", ".heif"):
            raise ValueError("当前超分不支持 HEIC / HEIF，请先转换成 PNG、TIFF 或 JPEG")
        Image = dependency("PIL.Image", "Pillow")
        ImageOps = dependency("PIL.ImageOps", "Pillow")
        with Image.open(source) as image:
            if getattr(image, "is_animated", False):
                raise ValueError("图片模式仅支持单帧，请将动图转为视频后使用视频超分")
    else:
        dependency("av", "PyAV")
        for name in ("ffmpeg", "ffprobe"):
            if not Path(request[name]).is_absolute():
                raise ValueError(f"未找到受控的 {name}，请配置 Shadow Manager 运行时或使用随包版本")
    db = detector(request, models) if request["autoText"] else None
    with contextlib.ExitStack() as stack:
        uid = "shadowencoder-" + uuid.uuid4().hex
        staged = inputs / (uid + source.suffix)
        stack.callback(staged.unlink, missing_ok=True)
        try:
            os.link(source, staged)
        except OSError:
            with source.open("rb") as src, staged.open("xb") as dst:
                while chunk := src.read(4 * 1024 * 1024):
                    check_cancel(request)
                    dst.write(chunk)
        run_out = outputs / uid
        stack.callback(shutil.rmtree, run_out, ignore_errors=True)
        graph["1"]["inputs"]["file" if is_video else "image"] = staged.name
        saver = next(
            n for n in graph.values() if n["class_type"] in ("SaveVideo", "SaveImage")
        )
        saver["inputs"]["filename_prefix"] = uid + "/result"
        if model == "seedvr2":
            with Image.open(source) as img:
                graph["4"]["inputs"]["resolution"] = (
                    min(ImageOps.exif_transpose(img).size) * 2
                )
            graph["3"]["inputs"].update(encode_tiled=True, decode_tiled=True)
        recatemp = RecaTemp(temp) if model == "recavsr" else None
        if recatemp is not None:
            stack.callback(recatemp.clean)
        item = (infer_seedvr2(request, url, graph) if model == "seedvr2"
                else inference(request, url, graph, recatemp))
        enhanced = (outputs / item.get("subfolder", "") / item["filename"]).resolve()
        if not enhanced.is_relative_to(run_out.resolve()):
            raise ValueError("ComfyUI 返回的文件不在当前任务目录")
        if recatemp is not None:
            recatemp.match_output(request, enhanced)
        tmp = Path(stack.enter_context(tempfile.TemporaryDirectory(dir=dest.parent))) / (
            "result" + dest.suffix
        )
        if is_video:
            save_video(request, source, enhanced, tmp, db, rect)
        else:
            save_image(source, enhanced, tmp, db, rect)
        check_cancel(request)
        tmp.rename(dest)  # This worker runs on Windows, where rename never replaces.
        return str(dest)


def main(request):
    check_cancel(request)
    try:
        url, stats, folders = connect(request)
        status = probe(request, url, stats, folders[0])
    except Exception as error:
        if request["op"] != "status":
            raise
        gpu = "未检测到 NVIDIA CUDA 设备"
        try:
            result = subprocess.run(
                [
                    "nvidia-smi",
                    "--query-gpu=name,memory.total",
                    "--format=csv,noheader",
                ],
                capture_output=True,
                check=False,
                text=True,
                timeout=5,
                creationflags=NO_WINDOW,
            )
            if result.returncode == 0 and result.stdout.strip():
                gpu = " / ".join(result.stdout.splitlines())
        except (OSError, subprocess.TimeoutExpired):
            pass
        return {
            "gpu": gpu,
            "connected": False,
            "reason": str(error),
            "modelDir": request["dir"],
            "textModel": text_state(request, Path(request["dir"]) if request["dir"] else None),
            "models": [
                {
                    "id": model,
                    "label": spec["label"],
                    "kind": spec["kind"],
                    "compatible": False,
                    "installed": False,
                    "reason": str(error),
                }
                for model, spec in MODELS.items()
            ],
        }
    if request["op"] == "status":
        return status
    if request["op"] == "download" and request["model"] == "text":
        download(request, folders[0], request["catalog"]["text"])
        return None
    model = next((m for m in status["models"] if m["id"] == request["model"]), None)
    if model is None:
        raise ValueError("未知超分模型")
    if not model["compatible"]:
        raise ValueError(model["reason"])
    if request["op"] == "download":
        files = request["catalog"][model["id"]]
        needed = sum(f["size"] for f in files if not (folders[0] / f["path"]).exists())
        if shutil.disk_usage(folders[0]).free < needed:
            raise ValueError("模型目录磁盘空间不足")
        download(request, folders[0], files)
        return None
    if not model["installed"]:
        raise ValueError("请先下载所选模型")
    request["vramBefore"] = status["vramFree"]
    if model["id"] == "seedvr2":
        device = next(g for g in stats["devices"] if g["type"] == "cuda")
        blocks, offload = seedvr2_memory(device)
        for node in ("2", "3"):
            request["graphs"]["seedvr2"][node]["inputs"]["device"] = f"cuda:{device['index']}"
        apply_seedvr2_memory(request["graphs"]["seedvr2"], blocks, offload)
    return render(request, url, folders)


if __name__ == "__main__":
    try:
        print(json.dumps({"type": "result", "value": main(json.load(sys.stdin))}, ensure_ascii=False), flush=True)
    except Exception as error:  # noqa: BLE001 - one error message at the IPC boundary
        sys.exit(str(error))
