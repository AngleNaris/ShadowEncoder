//! Local restoration at model-supported scales. Optional standalone CUDA worker for images and video.
mod inference;
use crate::{
    ai::{
        cuda,
        media::*,
        models::{SR, TEXT},
        root, runtime, Active, Job, Result,
    },
    OutputOptions,
};
use serde_json::{json, Value};
use std::{io::Read, os::windows::process::CommandExt, path::Path, process::Command};
use tauri::Emitter;

#[tauri::command]
pub async fn upscale_status(window: tauri::Window) -> Result<Value> {
    let dir = root(&window)?;
    crate::run_blocking(move || {
        let availability = runtime::available();
        let gpu = if matches!(availability, Ok(true)) {
            runtime::gpu_name()
        } else {
            None
        };
        let mut device = gpu
            .map(|v| format!("{v} · DirectML"))
            .unwrap_or_else(|| "CPU".into());
        let text = TEXT.entry(&dir).ready;
        let installed = SR.entry(&dir).ready;
        let reason = availability.err();
        let mut models = ["image", "video"]
            .map(|kind| {
                json!({
                    "id": SR.id, "label": SR.name, "scales": [2], "kind": kind, "installed": installed,
                    "compatible": reason.is_none(), "reason": reason.as_deref().unwrap_or("")
                })
            })
            .to_vec();
        let workers = cuda::entries(&dir);
        let cuda_ready = workers.iter().any(|m| m["compatible"] == true && m["runtimeReady"] == true);
        if reason.is_some() && cuda_ready {
            device = "NVIDIA CUDA".into();
        }
        let connected = reason.is_none() || cuda_ready;
        models.extend(workers);
        Ok(json!({
            "gpu": device, "connected": connected, "reason": reason,
            "modelDir": dir, "models": models,
            "textModel": {"ready": text, "state": if text {"ready"} else {"missing"}}
        }))
    })
    .await
}

#[tauri::command]
pub async fn upscale_run(
    model: String,
    scale: Option<usize>,
    image_options: Option<serde_json::Map<String, Value>>,
    input: String,
    output: OutputOptions,
    auto_text: bool,
    rect: Vec<f64>,
    window: tauri::Window,
) -> Result<String> {
    if model != SR.id && cuda::get(&model).is_none() {
        return Err("请选择本地超分模型".into());
    }
    let scale = scale.unwrap_or(2);
    let supported = cuda::get(&model).map_or(&[2][..], |b| b.scales);
    if !supported.contains(&scale) {
        return Err(format!("当前模型不支持 {scale}×，请重新选择倍率"));
    }
    let options = image_options.unwrap_or_default();
    for (key, value) in &options {
        shadowencoder_agent_core::validate_scalar_field("upscale", key, value)?;
    }
    let active = Active::start(&window)?;
    let dir = root(&window)?;
    crate::run_blocking(move || {
        let job = &active.job;
        let src = probe(job, &input)?;
        if let Some(bundle) = cuda::get(&model) {
            if src.image != (bundle.kind == "image") {
                return Err("请选择与素材类型匹配的模型".into());
            }
        }
        if !src.image && (src.w * scale % 2 != 0 || src.h * scale % 2 != 0) {
            return Err("视频输出宽高须为偶数，请选择 2× 或 4×".into());
        }
        let dest = destination(
            &input,
            if src.image { "png" } else { "mkv" },
            output,
            &model,
            scale,
        )?;
        let progress = |n: u64, total: Option<u64>, detail: &str| {
            let percent = total
                .filter(|&t| t > 0)
                .map(|t| 100.0 * n as f32 / t as f32);
            let _ = window.emit(
                "model-progress",
                json!({
                    "operation": "run", "phase":"inference", "sourcePath":input, "model":model,
                    "completed":n, "total":total, "detail":detail, "percent":percent
                }),
            );
        };
        progress(0, src.frames, "正在加载模型");
        render(
            job, &dir, &input, src, dest, auto_text, &rect, &model, scale, &Value::Object(options), progress,
        )
    })
    .await
}

fn destination(
    input: &str,
    extension: &str,
    mut output: OutputOptions,
    model: &str,
    scale: usize,
) -> Result<PendingOutput> {
    output.unique_name = true;
    PendingOutput::new(crate::resolve_output_path(
        input,
        Some(&output),
        &cuda::get(model).map_or("_RealESRGAN_2x", |b| b.suffix).replace("_2x", &format!("_{scale}x")),
        extension,
    )?)
}

fn worker(root: &Path, scratch: &Path, b: &cuda::Bundle, w: usize, h: usize, scale: usize) -> Result<Command> {
    let py = b.python()?;
    let script = if b.id == crate::ai::kandinsky::ID {
        concat!(include_str!("source.py"), "\n", include_str!("kandinsky.py"))
    } else {
        concat!(include_str!("source.py"), "\n", include_str!("standalone.py"))
    };
    let mut cmd = Command::new(py.exe);
    cmd.current_dir(scratch);
    if b.id == "recavsr" {
        cmd.env("SHADOW_TRITON_FILE", cuda::TRITON.file)
            .env("SHADOW_TRITON_SHA", cuda::TRITON.sha256.unwrap());
    }
    cmd.creation_flags(0x08000000)
        .args(["-I", "-B", "-S", "-X", "utf8", "-c", script])
        .arg(py.packages)
        .arg(b.directory(root))
        .arg(w.to_string())
        .arg(h.to_string())
        .arg(b.source.file)
        .arg(b.id)
        .arg(b.free.to_string())
        .arg(scale.to_string())
        .arg(py.shared)
        .arg(b.source.sha256.unwrap())
        .env("IMAGEIO_FFMPEG_EXE", crate::resolve_media_program("ffmpeg"))
        .env("CUDA_VISIBLE_DEVICES", b.device(root)?)
        .env("HF_HUB_OFFLINE", "1")
        .env("TRANSFORMERS_OFFLINE", "1")
        .env("OMP_NUM_THREADS", "1")
        .env("MKL_NUM_THREADS", "1")
        .env("OPENBLAS_NUM_THREADS", "1");
    Ok(cmd)
}

// Wait for each ImageSR milestone, not for the whole image. A stalled child must
// be terminated before joining the pipe threads or releasing the global AI lock.
fn kandinsky_image(
    job: &Job,
    cmd: &mut Command,
    frame: &[u8],
    progress: impl Fn(u64, Option<u64>, &str),
    idle: std::time::Duration,
) -> Result<Vec<u8>> {
    use std::io::Write;
    use std::sync::mpsc::{self, RecvTimeoutError};
    let (mut child, input, output) = Process::spawn(job, cmd, true, true)?;
    std::thread::scope(|scope| {
        let (tx, rx) = mpsc::channel();
        let writer = scope.spawn(move || input.unwrap().write_all(frame));
        let reader = scope.spawn(move || -> Result<Vec<u8>> {
            let mut stdout = output.unwrap();
            let mut header = [0; 12];
            loop {
                if stdout.read_exact(&mut header).is_err() {
                    child.finish(job).map_err(worker_error)?;
                    return Err("Kandinsky 未返回完整图片".into());
                }
                if header[..4] != [0; 4] { break; }
                let n = u32::from_le_bytes(header[4..8].try_into().unwrap());
                let total = u32::from_le_bytes(header[8..].try_into().unwrap());
                tx.send((n as u64, total as u64)).map_err(msg)?;
            }
            let mut data = header.to_vec();
            stdout.read_to_end(&mut data).map_err(msg)?;
            child.finish(job).map_err(worker_error)?;
            Ok(data)
        });
        loop {
            match rx.recv_timeout(idle) {
                Ok((1, 0)) => progress(27, Some(100), "正在启动 Kandinsky 运行环境"),
                Ok((_, 0)) => progress(30, Some(100), "正在加载 Kandinsky 权重"),
                Ok((n, total)) => progress(35 + n * 55 / total, Some(100),
                    &format!("Kandinsky 分块增强 {n}/{total}")),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    job.check()?;
                    job.cancel();
                    return Err("Kandinsky 长时间未返回进度，已停止任务。请检查显存或缩小输入图片".into());
                }
            }
        }
        let data = reader.join().map_err(|_| "读取 Kandinsky 输出失败")??;
        writer.join().map_err(|_| "写入 Kandinsky 输入失败")?.map_err(msg)?;
        Ok(data)
    })
}

fn worker_error(error: String) -> String {
    if error.contains("取消") {
        return error;
    }
    #[cfg(debug_assertions)]
    eprintln!("{error}");
    if error.contains("显存") || error.contains("out of memory") {
        return "可用显存不足，请关闭占用显卡的应用、减小画面尺寸或选择 Real-ESRGAN".into();
    }
    if error.contains("ModuleNotFoundError") || error.contains("ImportError") || error.contains("DLL load failed") {
        return "模型依赖加载失败，请在 Manager 修复 Encoder CUDA 后重启".into();
    }
    "模型未能完成放大，请检查显卡驱动，校验模型并确认已安装对应的运行环境".into()
}

// Let the temporal model read ahead independently. The NUT relay remains the
// authority for the output timeline and for the source pixels used by OCR.
fn video_worker(
    job: &Job,
    input: &str,
    mut cmd: Command,
) -> Result<(Process, Process, std::process::ChildStdout)> {
    let mut decode = tool("ffmpeg")?;
    decode.args([
        "-nostdin",
        "-v",
        "error",
        "-noautorotate",
        "-threads",
        "1",
        "-filter_threads",
        "1",
        "-i",
        input,
        "-map",
        "0:V:0",
        "-an",
        "-sn",
        "-c:v",
        "rawvideo",
        "-threads:v",
        "1",
        "-pix_fmt",
        "rgb24",
        "-fps_mode",
        "passthrough",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    let (decoder, _, raw) = Process::spawn(job, &mut decode, false, true)?;
    let (process, _, frames) = Process::spawn_input(job, &mut cmd, raw.unwrap().into(), true)?;
    Ok((decoder, process, frames.unwrap()))
}

fn render(
    job: &Job,
    root: &Path,
    input: &str,
    mut src: Source,
    mut dest: PendingOutput,
    auto: bool,
    rect: &[f64],
    model: &str,
    scale: usize,
    options: &Value,
    progress: impl Fn(u64, Option<u64>, &str),
) -> Result<String> {
    let (w, h) = (src.w, src.h);
    let region = inference::region(rect, src.rotation);
    let bundle = cuda::get(model);
    if let Some(b) = bundle {
        b.python()?;
        b.device(root)?;
        b.action(root, "verify", job, |n, total| {
            progress(
                n,
                Some(total * 4),
                &format!("正在校验 {} · {}%", b.name, n * 100 / total),
            )
        })?;
        progress(1, Some(4), &format!("正在使用 {} 放大画面", b.name));
    }
    // Keep extracted code outside the model library and clean it even on cancellation.
    let scratch = bundle.map(|_| crate::alpha::Scratch::new(&std::env::temp_dir(), "sr")).transpose()?;
    let command = |b| worker(root, &scratch.as_ref().unwrap().0, b, w, h, scale);
    if src.image {
        let frame = one_frame(job, input, 0., &src)?;
        let output = if let Some(b) = bundle {
            let mut cmd = command(b)?;
            cmd.env("SHADOW_IMAGE_OPTIONS", options.to_string());
            let mut data = if model == crate::ai::kandinsky::ID {
                kandinsky_image(job, &mut cmd, &frame, &progress, std::time::Duration::from_secs(180))?
            } else {
                collect(job, &mut cmd, Some(&frame)).map_err(worker_error)?
            };
            if data.len() != 12 + src.bytes() * scale * scale
                || data[..4] != ((scale * w) as u32).to_le_bytes()
                || data[4..8] != ((scale * h) as u32).to_le_bytes()
            {
                return Err("模型输出尺寸或像素长度不正确".into());
            }
            let peak = u32::from_le_bytes(data[8..12].try_into().unwrap());
            progress(
                92,
                Some(100),
                &format!("恢复透明度和文字 · 显存峰值 {peak} MiB"),
            );
            inference::Protection::new(job, root, auto)?.apply(
                job,
                &frame,
                w,
                h,
                &mut data[12..],
                region,
                scale,
            )?;
            progress(97, Some(100), "正在编码 PNG");
            data.drain(..12);
            data
        } else {
            let mut output = vec![0; src.bytes() * 4];
            inference::Engine::new(job, root, auto)?.apply(
                job,
                &frame,
                w,
                h,
                &mut output,
                region,
                |n, total| progress(n, Some(total), "分块增强"),
            )?;
            output
        };
        src.w *= scale;
        src.h *= scale;
        std::fs::write(&dest.temporary, png(job, &output, &src, false)?).map_err(msg)?;
    } else {
        let mut engine = if bundle.is_none() {
            Some(inference::Engine::new(job, root, auto)?)
        } else {
            None
        };
        let mut protection = inference::Protection::new(job, root, auto && bundle.is_some())?;
        let mut video = bundle
            .map(|b| video_worker(job, input, command(b)?))
            .transpose()?;
        let mut encoder = tool("ffmpeg")?;
        encoder
            .args([
                "-nostdin",
                "-v",
                "error",
                "-copyts",
                "-noautorotate",
                "-f",
                "nut",
                "-i",
                "pipe:0",
                "-i",
                input,
                "-map",
                "0:v:0",
                "-map",
                "1:a?",
                "-map",
                "1:s?",
                "-map_metadata",
                "1",
                "-map_chapters",
                "1",
                "-c:v",
                "libx264",
                "-threads:v",
                "2",
                "-filter_threads",
                "1",
                "-crf",
                "17",
                "-pix_fmt",
                "yuv420p",
                "-fps_mode",
                "passthrough",
                "-enc_time_base:v",
                "demux",
                "-c:a",
                "copy",
                "-c:s",
                "copy",
                "-avoid_negative_ts",
                "disabled",
            ])
            .arg(&dest.temporary);
        let mut frame = Vec::with_capacity(src.bytes());
        relay(job, input, &src, scale, encoder, |pixels, n| {
            frame.clear();
            for row in pixels.chunks_exact(4 * w * scale).take(h) {
                frame.extend_from_slice(&row[..4 * w]);
            }
            if let Some((_, process, stream)) = &mut video {
                if stream.read_exact(pixels).is_err() {
                    process.finish(job).map_err(worker_error)?;
                    return Err("视频输出帧数不足".into());
                }
                protection.apply(job, &frame, w, h, pixels, region, scale)?;
            } else if let Some(engine) = &mut engine {
                engine.apply(job, &frame, w, h, pixels, region, |_, _| {})?;
            }
            if bundle.is_some() {
                progress(
                    src.frames.unwrap_or(0) + 3 * (n + 1),
                    src.frames.map(|v| v * 4),
                    "正在放大视频",
                );
            } else {
                progress(n + 1, src.frames, "逐帧增强");
            }
            Ok(())
        })?;
        if let Some((mut decoder, mut process, mut stream)) = video {
            let mut tail = Vec::new();
            stream
                .by_ref()
                .take(5)
                .read_to_end(&mut tail)
                .map_err(msg)?;
            if tail.len() > 4 {
                return Err("视频输出帧数过多".into());
            }
            process.finish(job).map_err(worker_error)?;
            decoder.finish(job)?;
            let peak = u32::from_le_bytes(tail.try_into().map_err(|_| "视频处理未完成")?);
            progress(1, Some(1), &format!("视频已放大 · 显存峰值 {peak} MiB"));
        }
        orientation(job, &mut dest, src.rotation)?;
    }
    progress(99, Some(100), "正在保存输出文件");
    Ok(publish(job, vec![dest])?.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::kandinsky;

    #[test]
    #[ignore = "helper subprocess for idle_worker_times_out"]
    fn silent_image_worker() {
        if std::env::var_os("SHADOW_TEST_SILENT_CHILD").is_some() {
            std::thread::sleep(std::time::Duration::from_secs(20));
        }
    }

    #[test]
    fn idle_worker_times_out() {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.creation_flags(0x08000000)
            .args(["--ignored", "--exact", "upscale::tests::silent_image_worker"])
            .env("SHADOW_TEST_SILENT_CHILD", "1");
        let job = Job::new();
        let start = std::time::Instant::now();
        let error = kandinsky_image(&job, &mut cmd, &[0; 65536], |_, _, _| {},
            std::time::Duration::from_millis(250)).unwrap_err();
        assert!(error.contains("未返回进度"), "{error}");
        assert!(start.elapsed().as_secs() < 5);
        assert!(job.check().is_err());
    }

    #[test]
    fn same_stem_batch_protects_existing_and_in_flight_outputs() -> Result<()> {
        let dir = crate::alpha::Scratch::new(&std::env::temp_dir(), "upscale-names")?;
        let options = serde_json::from_value::<crate::OutputOptions>(json!({
            "mode":"fixed", "directory":dir.0, "uniqueName":false
        }))
        .unwrap();
        for (model, ext) in [("png", "png"), ("mkv", "mkv")] {
            let base = "同名_RealESRGAN_2x";
            let old = dir.0.join(format!("{base}.{ext}"));
            std::fs::write(&old, b"keep").unwrap();
            let first = destination("A/同名.png", model, options.clone(), SR.id, 2)?;
            let a = first.final_path.clone();
            let second = destination("B/同名.png", model, options.clone(), SR.id, 2)?;
            let b = second.final_path.clone();
            assert_eq!(a, dir.0.join(format!("{base}_2.{ext}")));
            assert_eq!(b, dir.0.join(format!("{base}_3.{ext}")));
            assert_eq!(std::fs::read(old).unwrap(), b"keep");
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires Real-ESRGAN, OCR, transparent PNG and 8-frame MP4"]
    fn native_image_and_video() -> Result<()> {
        let dir = crate::alpha::Scratch::new(&std::env::temp_dir(), "upscale-test")?;
        let mut cases = vec![
            ("png", "SHADOW_UPSCALE_TEST_IMAGE", 768, 1, SR.id),
            ("mkv", "SHADOW_UPSCALE_TEST_VIDEO", 512, 8, SR.id),
        ];
        if std::env::var_os("SHADOW_TEST_KANDINSKY").is_some() {
            cases.push(("png", "SHADOW_UPSCALE_TEST_IMAGE", 768, 1, kandinsky::ID));
        }
        if let Ok(id) = std::env::var("SHADOW_TEST_CUDA") {
            let b = cuda::get(&id).ok_or("unknown worker")?;
            cases = if b.kind == "image" {
                vec![("png", "SHADOW_UPSCALE_TEST_IMAGE", 768, 1, b.id)]
            } else {
                vec![("mkv", "SHADOW_UPSCALE_TEST_VIDEO", 256, 31, b.id)]
            };
        }
        for (model, key, width, frames, id) in cases {
            let scale = std::env::var("SHADOW_TEST_SCALE").ok().map(|v| v.parse().unwrap()).unwrap_or(2);
            let width = if model == "png" {
                std::env::var("SHADOW_TEST_IMAGE_WIDTH").ok().and_then(|s| s.parse().ok()).unwrap_or(width / 2)
            } else { width / 2 } * scale;
            let input = std::env::var(key).map_err(|_| key)?;
            let output = serde_json::from_value(json!({"mode":"fixed","directory":dir.0})).unwrap();
            let pending = destination(&input, model, output, id, scale)?;
            let path = pending.final_path.clone();
            let start = std::time::Instant::now();
            let root =
                std::path::PathBuf::from(std::env::var("SHADOW_UPSCALE_TEST_MODELS").map_err(msg)?);
            let job = Job::new();
            let src = probe(&job, &input)?;
            if id != SR.id && std::env::var_os("SHADOW_TEST_CANCEL").is_some() {
                let temporary = pending.temporary.clone();
                let result = std::thread::scope(|scope| {
                    render(
                        &job,
                        &root,
                        &input,
                        src,
                        pending,
                        false,
                        &[],
                        id,
                        scale,
                        &json!({}),
                        |_, _, detail| {
                            if detail.starts_with("正在使用") {
                                scope.spawn(|| {
                                    std::thread::sleep(std::time::Duration::from_secs(3));
                                    job.cancel();
                                });
                            }
                        },
                    )
                });
                assert_eq!(result.unwrap_err(), "任务已取消");
                assert!(!path.exists() && !temporary.exists());
                continue;
            }
            let result = render(
                &job,
                &root,
                &input,
                src,
                pending,
                true,
                &[0., 0., 0.15, 0.1],
                id,
                scale,
                &match std::env::var("SHADOW_TEST_IMAGE_OPTIONS") {
                    Ok(s) => serde_json::from_str(&s).map_err(msg)?,
                    Err(_) => json!({}),
                },
                |_, _, detail| {
                    if id != SR.id {
                        println!("{detail}");
                    }
                },
            )?;
            if id == kandinsky::ID {
                assert!(result.ends_with(&format!("_Kandinsky_{scale}x.png")));
            }
            assert_eq!(Path::new(&result), path);
            if model == "mkv" {
                for (stream, field) in [("a:0", "data_hash"), ("v:0", "pts_time")] {
                    let values = |p: &Path| {
                        let result = crate::media_command("ffprobe")
                            .args([
                                "-v",
                                "error",
                                "-select_streams",
                                stream,
                                "-show_packets",
                                "-show_data_hash",
                                "sha256",
                                "-show_entries",
                                &format!("packet={field}"),
                                "-of",
                                "json",
                            ])
                            .arg(p)
                            .output()
                            .unwrap();
                        assert!(result.status.success());
                        let records: Value = serde_json::from_slice(&result.stdout).unwrap();
                        let mut values = records["packets"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|r| r[field].as_str().unwrap().to_owned())
                            .collect::<Vec<_>>();
                        if field == "pts_time" {
                            values.sort();
                        }
                        values
                    };
                    let expected = values(Path::new(&input));
                    assert!(!expected.is_empty());
                    assert_eq!(expected, values(&path));
                }
            }
            println!("{model} {:?}", start.elapsed());
            let decoded = crate::media_command("ffmpeg")
                .args(["-v", "error", "-xerror", "-i"])
                .arg(&path)
                .args(["-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
                .output()
                .unwrap();
            assert!(decoded.status.success());
            let stride = width * width * 4;
            assert_eq!(decoded.stdout.len(), stride * frames);
            for frame in decoded.stdout.chunks_exact(stride) {
                assert!(frame.chunks_exact(4).any(|p| p[0] > 100 && p[3] == 255));
                if model == "png" {
                    assert_eq!(frame[3], 0);
                    assert_eq!(&frame[0..4], &[255, 0, 0, 0]);
                    assert!(frame.chunks_exact(4).any(|p| p[3] == 120));
                }
            }
        }
        Ok(())
    }
}
