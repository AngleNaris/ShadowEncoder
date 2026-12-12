import hashlib
import io
import json
import os
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import MagicMock, patch

import worker


class DownloadTests(unittest.TestCase):
    def test_cancel_after_final_chunk_discards_download(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            cancel = folder / "cancel"
            payload = b"model"

            def chunks(_size):
                yield payload
                cancel.touch()

            response = MagicMock()
            response.__enter__.return_value = response
            response.iter_content.side_effect = chunks
            file = dict(path="model.bin", size=len(payload),
                        sha256=hashlib.sha256(payload).hexdigest(), url="unused")
            with patch.object(worker.requests, "get", return_value=response):
                with self.assertRaises(InterruptedError):
                    worker.download({"cancel": str(cancel)}, folder, [file])
            self.assertEqual(list(folder.iterdir()), [cancel])

    def test_reports_byte_progress_and_publishes_verified_file(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            data = b"sample"
            response = MagicMock()
            response.__enter__.return_value = response
            response.iter_content.return_value = [data[:2], data[2:]]
            entry = dict(path="file", size=len(data), sha256=hashlib.sha256(data).hexdigest(), url="unused")
            with patch.object(worker.requests, "get", return_value=response), redirect_stdout(io.StringIO()) as out:
                worker.download({"stream": True}, folder, [entry])
            events = [json.loads(s) for s in out.getvalue().splitlines()]
            self.assertEqual((events[0]["completed"], events[-1]["completed"], events[-1]["total"]), (0, 6, 6))
            self.assertEqual(list(folder.iterdir()), [folder / "file"])


class ProtocolTests(unittest.TestCase):
    def test_paths_and_memory_policy(self):
        self.assertEqual(worker.argument(["main.py", "--base-directory=D:/media A"],
                                         "--base-directory", None), Path("D:/media A"))
        self.assertEqual(worker.argument(["main.py", "--base-directory", "D:/media A"],
                                         "--base-directory", None), Path("D:/media A"))
        self.assertIsNone(worker.argument(["main.py", "--base-directory"], "--base-directory", None))
        self.assertEqual(worker.seedvr2_memory({"vram_total": 16*worker.GIB, "vram_free": 13*worker.GIB}), (24, "cpu"))
        self.assertEqual(worker.seedvr2_memory({"vram_total": 24*worker.GIB, "vram_free": 8*worker.GIB}), (36, "cpu"))
        self.assertEqual(worker.seedvr2_memory({"vram_total": 32*worker.GIB, "vram_free": 24*worker.GIB}), (0, "none"))

    def test_seedvr2_retries_only_cuda_oom_once(self):
        graph = {str(n):{"inputs":{}} for n in (2,3,4)}
        worker.apply_seedvr2_memory(graph,24,"cpu")
        with patch.object(worker,"inference",side_effect=[RuntimeError("CUDA out of memory"),{"filename":"done.png"}]) as infer:
            self.assertEqual(worker.infer_seedvr2({},"url",graph)["filename"], "done.png")
        self.assertEqual(infer.call_count, 2)
        self.assertEqual(graph["2"]["inputs"]["blocks_to_swap"],36)
        with patch.object(worker,"inference",side_effect=RuntimeError("CUDA out of memory")) as infer:
            with self.assertRaisesRegex(RuntimeError,"CUDA out of memory"):
                worker.infer_seedvr2({},"url",graph)
        self.assertEqual(infer.call_count,1)

    def test_disconnected_status_reports_missing_text_model_no_download(self):
        with tempfile.TemporaryDirectory() as directory:
            request = {"op":"status", "dir":directory, "catalog":{"text":[{"path":"ocr.onnx","size":6}]}}
            with patch.object(worker, "connect", side_effect=RuntimeError("ComfyUI 未连接")), \
                 patch.object(worker, "download") as download:
                value = worker.main(request)
            download.assert_not_called()
            self.assertEqual(value["textModel"], {"ready":False,"state":"missing"})
            self.assertFalse(value["connected"])
            self.assertIn("未连接", value["reason"])

    def test_recavsr_cleanup_does_not_touch_other_prompts(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            path = base / "recavsr"
            path.mkdir()
            older, other, owned = (path / (digit * 32 + ".mp4") for digit in "123")
            older.touch()
            capture = worker.RecaTemp(base)
            other.touch()
            capture.observe({"queue_running":[[0,"other"]]}, "task")
            capture.observe({"queue_running":[[0,"task"]]}, "task")
            owned.touch()
            capture.observe({"queue_running":[[0,"task"]]}, "task")
            capture.clean()
            self.assertFalse(owned.exists())
            self.assertTrue(older.exists() and other.exists())

    def test_inference_events_and_targeted_cancel(self):
        with tempfile.TemporaryDirectory() as directory:
            cancel = Path(directory) / "cancel"
            request = {"stream":True,"cancel":str(cancel)}
            state = {"events":[(3, 7)]}
            with patch.object(worker, "api", return_value={"p":{"status":{"status_str":"success"},"outputs":{
                "4":{"videos":[{"type":"output","filename":"output.mp4"}]}}}}), redirect_stdout(io.StringIO()) as out:
                self.assertEqual(worker.wait_result(request,"url","p",state,None)["filename"],"output.mp4")
            self.assertIn('"completed": 3', out.getvalue())
            cancel.touch()
            running = {"queue_running": [[0, "p"]], "queue_pending": []}
            idle = {"queue_running": [], "queue_pending": []}
            with patch.object(worker, "api", side_effect=[None, running, None, running, idle, None]) as api, \
                 patch.object(worker.time, "sleep"), redirect_stdout(io.StringIO()):
                with self.assertRaises(InterruptedError):
                    worker.wait_result(request,"url","p",state,None)
            self.assertEqual([call.args for call in api.call_args_list],
                             [("url","/queue",{"delete":["p"]}), ("url","/queue"),
                              ("url","/interrupt",{"prompt_id":"p"}), ("url","/queue"), ("url","/queue"),
                              ("url","/free",{"unload_models":True,"free_memory":True})])

    def test_pending_cancel_and_busy_queue_do_not_interrupt_or_unload_others(self):
        other = {"queue_running": [[0, "other"]], "queue_pending": []}
        with patch.object(worker, "api", side_effect=[None, other]) as api:
            worker.stop_prompt("url", "pending", None)
            worker.release_idle("url", other)
            worker.release_idle("url", {"queue_running": [], "queue_pending": [[0, "next"]]})
        self.assertEqual([c.args for c in api.call_args_list],
                         [("url", "/queue", {"delete": ["pending"]}), ("url", "/queue")])

    def test_late_cancel_frees_finished_prompt_but_not_deleted_pending_prompt(self):
        idle = {"queue_running": [], "queue_pending": []}
        for history, expected in [({"p": {}}, True), ({}, False)]:
            with patch.object(worker, "api", side_effect=[None, idle, history, None]) as api:
                worker.stop_prompt("url", "p", None)
            self.assertEqual(api.call_args.args[1] == "/free", expected)

    def test_free_retries_only_while_idle_and_below_baseline(self):
        idle = {"queue_running": [], "queue_pending": []}
        busy = {"queue_running": [[1, "next"]], "queue_pending": []}
        low = {"devices": [{"type": "cuda", "vram_free": 8 * worker.GIB}]}
        recovered = {"devices": [{"type": "cuda", "vram_free": 14 * worker.GIB}]}
        for queue, count in [(idle, 2), (busy, 1)]:
            with patch.object(worker, "api", side_effect=[None, low, queue, None, recovered]) as api, \
                 patch.object(worker.time, "sleep"):
                worker.release_idle("url", idle, 14 * worker.GIB)
            self.assertEqual(sum(c.args[1] == "/free" for c in api.call_args_list), count)

    def test_unconfirmed_interrupt_is_not_reported_as_clean_cancel(self):
        with patch.object(worker, "check_cancel", side_effect=InterruptedError()), \
             patch.object(worker, "api", side_effect=[None, {"queue_running":[[0, "p"]]}, None]), \
             patch.object(worker.time, "monotonic", side_effect=[0, 121]):
            with self.assertRaisesRegex(RuntimeError, "等待节点停止超时"):
                worker.wait_result({}, "url", "p", {}, None)


class ImageTests(unittest.TestCase):
    def test_existing_output_rejected_before_staging(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            output = root / "中文 成品.png"
            output.write_bytes(b"keep")
            with self.assertRaises(FileExistsError):
                worker.render({"input": str(output), "destination": str(output)}, "url", (root,) * 4)
            self.assertEqual(output.read_bytes(), b"keep")

    def test_heic_rejected_before_staging_and_phone_rect_maps_to_coded_pixels(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)
            (p/"sample.heic").touch()
            request={"input":str(p/"sample.heic"),"destination":str(p/"out.png"),
                     "rect":[],"graphs":{"hypir":{}},"model":"hypir"}
            with self.assertRaisesRegex(ValueError,"HEIC / HEIF"):
                worker.render(request,"url",(p,p,p,p))
            self.assertFalse((p/"out.png").exists())
        rect = worker.coded_rect((0.1,0.2,0.3,0.4),90)
        self.assertEqual(tuple(round(n,3) for n in rect),(0.4,0.1,0.4,0.3))

    def test_wrong_scale_cannot_publish_and_alpha_edges_keep_source_color(self):
        Image = worker.dependency("PIL.Image")
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            source, model, dest = (root/x for x in ("source.png","model.png","out.png"))
            original = Image.new("RGBA",(5,3),(255,0,0,120))
            original.putpixel((0,0),(0,255,0,0))
            original.save(source)
            Image.new("RGB",original.size,"blue").save(model)
            with self.assertRaisesRegex(ValueError,"预期 10×6"):
                worker.save_image(source, model, dest, None, [])
            self.assertFalse(dest.exists())
            Image.new("RGB",(10,6),"blue").save(model)
            worker.save_image(source,model,dest,None,[])
            with Image.open(dest) as im:
                self.assertEqual((im.size, im.mode),((10,6),"RGBA"))
                self.assertLess(im.getpixel((0,0))[3],40)
                r,g,b,a=im.getpixel((5,2))
                self.assertTrue(r>b and g==0 and 100<=a<=140)

    def test_mask_feathers_edges_and_detects_every_third_frame(self):
        np=worker.dependency("numpy")
        db=MagicMock()
        db.detect.return_value=([np.array([[8,8],[14,8],[14,14],[8,14]],dtype=np.int32)], [])
        original=np.full((24,24,3),255,dtype=np.uint8)
        enhanced=np.zeros((48,48,3),dtype=np.uint8)
        masks=worker.TemporalMask(db)
        for i in range(6):
            mask=masks.update(original,i)
        self.assertEqual(db.detect.call_count,2)
        protected=worker.protect(original,enhanced,db,[],mask)
        self.assertGreater(protected[22,22,0],240)
        self.assertTrue(0 < protected[22,14,0] < 255)
        self.assertEqual(protected[0,0,0],0)


@unittest.skipUnless(os.environ.get("SHADOW_RUNTIME_FFMPEG") and os.environ.get("SHADOW_RUNTIME_FFPROBE"),
                     "需要显式指定受控 FFmpeg 和 FFprobe")
class RealVideoTests(unittest.TestCase):
    def test_copied_vfr_packets_mkv_subtitles_audio_and_displaymatrix(self):
        ff, fp = (os.environ[f"SHADOW_RUNTIME_{n}"] for n in ("FFMPEG","FFPROBE"))
        def cli(*args, program=ff):
            result = subprocess.run([program,*map(str,args)],capture_output=True,timeout=30)
            self.assertEqual(result.returncode,0,result.stderr.decode("utf-8","replace"))
            return result.stdout
        request={"ffmpeg":ff,"ffprobe":fp,"stream":True}
        with tempfile.TemporaryDirectory() as d:
            root=Path(d)
            srt=root/"captions.srt"
            srt.write_text("1\n00:00:00,000 --> 00:00:00,450\ntext\n",encoding="utf-8")
            base, src, model, out = (root/n for n in ("base.mp4","phone.mp4","model.mp4","final.mkv"))
            cli("-v","error","-f","lavfi","-i","testsrc2=s=64x48:r=10:d=0.4",
                "-f","lavfi","-i","sine=frequency=440:d=0.5","-i",srt,
                "-map","0:v","-map","1:a","-map","2:s","-vf","setpts=N+gte(N\\,2)",
                "-fps_mode","passthrough","-c:v","libx264","-c:a","aac","-c:s","mov_text",base)
            cli("-v","error","-display_rotation","90","-i",base,"-map","0","-c","copy",src)
            cli("-v","error","-f","lavfi","-i","testsrc2=s=128x96:r=10:d=0.4",
                "-c:v","libx264","-bf","2",model)
            with redirect_stdout(io.StringIO()) as log:
                worker.save_video(request,src,model,out,None,[])
            streams=worker.probe_media(request,out)["streams"]
            self.assertEqual([s["codec_name"] for s in streams],["h264","aac","subrip"])
            self.assertEqual((streams[0]["width"],streams[0]["height"],worker.rotation(streams[0])),(128,96,90))
            def stamps(path):
                data=json.loads(cli("-v","error","-select_streams","v:0","-show_entries","frame=best_effort_timestamp_time",
                                    "-of","json",path,program=fp))
                return [round(float(f["best_effort_timestamp_time"]),3) for f in data["frames"]]
            self.assertEqual(stamps(src), [0,0.1,0.3,0.4])
            self.assertEqual(stamps(out),stamps(src))
            def digest(path):
                return cli("-v","error","-i",path,"-map","0:v:0","-c","copy","-f","streamhash","-")
            self.assertEqual(digest(out),digest(model))
            self.assertIn('"phase": "mux"',log.getvalue())

            protected=root/"protected.mkv"
            with redirect_stdout(io.StringIO()):
                worker.save_video(request,src,model,protected,None,[0.1,0.1,0.4,0.4])
            self.assertEqual(stamps(protected),stamps(src))
            self.assertEqual(worker.rotation(worker.video_stream(worker.probe_media(request,protected))),90)


if __name__ == "__main__":
    unittest.main()
