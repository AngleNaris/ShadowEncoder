use super::{engine, models, nut, Job, Mode, Result, RunRequest};
use crate::{alpha, OutputOptions, OutputPathReservation};
use serde_json::Value;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn msg(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn tool(name: &str) -> Result<Command> {
    if !crate::resolve_media_program(name).is_absolute() {
        return Err(format!(
            "未找到受控 {name}，请使用随包或 Shadow Manager 运行时"
        ));
    }
    Ok(crate::media_command(name))
}

struct Process {
    handle: super::ChildHandle,
    errors: Option<std::thread::JoinHandle<Vec<u8>>>,
}
impl Process {
    fn spawn(
        job: &Job,
        cmd: &mut Command,
        stdin: bool,
        stdout: bool,
    ) -> Result<(Self, Option<ChildStdin>, Option<ChildStdout>)> {
        job.check()?;
        let mut child = cmd
            .stdin(if stdin { Stdio::piped() } else { Stdio::null() })
            .stdout(if stdout {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::piped())
            .spawn()
            .map_err(msg)?;
        let (input, output, mut stderr) = (
            child.stdin.take(),
            child.stdout.take(),
            child.stderr.take().unwrap(),
        );
        let handle = Arc::new(Mutex::new(child));
        let errors = std::thread::spawn(move || {
            let mut tail = Vec::<u8>::new();
            let mut block = [0u8; 4096];
            while let Ok(n) = stderr.read(&mut block) {
                if n == 0 {
                    break;
                }
                tail.extend_from_slice(&block[..n]);
                if tail.len() > 16384 {
                    tail.drain(..tail.len() - 16384);
                }
            }
            tail
        });
        let proc = Self {
            handle,
            errors: Some(errors),
        };
        job.track(&proc.handle)?;
        Ok((proc, input, output))
    }
    fn finish(&mut self, job: &Job) -> Result<()> {
        let status = loop {
            job.check()?;
            if let Some(status) = self.handle.lock().map_err(msg)?.try_wait().map_err(msg)? {
                break status;
            }
            std::thread::sleep(Duration::from_millis(15));
        };
        let errors = self
            .errors
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_default();
        if status.success() {
            Ok(())
        } else {
            Err(format!(
                "FFmpeg 进程失败（{status}）：{}",
                String::from_utf8_lossy(&errors).trim()
            ))
        }
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        if let Ok(mut child) = self.handle.lock() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        if let Some(errors) = self.errors.take() {
            let _ = errors.join();
        }
    }
}

fn collect(job: &Job, cmd: &mut Command, input: Option<&[u8]>) -> Result<Vec<u8>> {
    let (mut proc, stdin, stdout) = Process::spawn(job, cmd, input.is_some(), true)?;
    std::thread::scope(|s| {
        let writer = stdin
            .zip(input)
            .map(|(mut io, bytes)| s.spawn(move || io.write_all(bytes)));
        let mut out = Vec::new();
        stdout.unwrap().read_to_end(&mut out).map_err(msg)?;
        proc.finish(job)?;
        if let Some(writer) = writer {
            writer
                .join()
                .map_err(|_| "FFmpeg 输入线程失败")?
                .map_err(msg)?;
        }
        Ok(out)
    })
}

pub(super) struct Source {
    pub w: usize,
    pub h: usize,
    rotation: i64,
    image: bool,
    frames: Option<u64>,
    audio: Vec<String>,
}
impl Source {
    fn bytes(&self) -> usize {
        self.w * self.h * 4
    }
    pub fn display_dimensions(&self) -> (usize, usize) {
        if self.rotation.rem_euclid(180) == 90 {
            (self.h, self.w)
        } else {
            (self.w, self.h)
        }
    }
}
fn angle(stream: &Value) -> i64 {
    stream["side_data_list"]
        .as_array()
        .and_then(|a| a.iter().find_map(|s| s["rotation"].as_f64()))
        .unwrap_or(0.0)
        .round() as i64
}

fn probe_info(job: &Job, path: &str) -> Result<Value> {
    let mut cmd = tool("ffprobe")?;
    cmd.args([
        "-v",
        "error",
        "-show_streams",
        "-show_format",
        "-of",
        "json",
        path,
    ]);
    serde_json::from_slice(&collect(job, &mut cmd, None)?).map_err(msg)
}
fn video_stream(info: &Value) -> Result<&Value> {
    info["streams"]
        .as_array()
        .and_then(|s| {
            s.iter()
                .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
        })
        .ok_or_else(|| "无法读取输入画面规格".into())
}
pub(super) fn probe(job: &Job, input: &str) -> Result<Source> {
    let extension = Path::new(input)
        .extension()
        .and_then(|p| p.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let image = matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff"
    );
    if !image
        && !matches!(
            extension.as_str(),
            "mp4" | "mov" | "mkv" | "webm" | "m4v" | "avi" | "mxf" | "mts" | "m2ts" | "ts"
        )
    {
        return Err(format!("不支持的抠图输入格式：{extension}"));
    }
    let probe = probe_info(job, input)?;
    let stream = video_stream(&probe)?;
    let dimension = |field| {
        stream[field]
            .as_u64()
            .filter(|n| (1..=8192).contains(n))
            .map(|n| n as usize)
            .ok_or("抠图画面尺寸无效或超过 8192 像素")
    };
    let frames = if image {
        Some(1)
    } else {
        stream["nb_frames"].as_str().and_then(|s| s.parse().ok())
    };
    let audio = probe["streams"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["codec_type"] == "audio")
        .map(|s| s["codec_name"].as_str().unwrap_or("").to_string())
        .collect();
    let rotation = angle(stream);
    if rotation.rem_euclid(90) != 0 {
        return Err("无法保留非直角显示矩阵，未输出文件".into());
    }
    Ok(Source {
        w: dimension("width")?,
        h: dimension("height")?,
        image,
        rotation,
        frames,
        audio,
    })
}

pub(super) fn one_frame(job: &Job, input: &str, time: f64, src: &Source) -> Result<Vec<u8>> {
    let mut cmd = tool("ffmpeg")?;
    cmd.args(["-v", "error", "-nostdin", "-noautorotate"]);
    if !src.image && time > 0.0 {
        cmd.args(["-ss", &time.to_string()]);
    }
    cmd.args([
        "-i",
        input,
        "-map",
        "0:V:0",
        "-frames:v",
        "1",
        "-c:v",
        "rawvideo",
        "-threads:v",
        "1",
        "-pix_fmt",
        "rgba",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    let output = collect(job, &mut cmd, None)?;
    if output.len() != src.bytes() {
        return Err("该时间处没有完整视频帧".into());
    }
    Ok(output)
}
pub(super) fn png(job: &Job, rgba: &[u8], src: &Source, mask: bool) -> Result<Vec<u8>> {
    let mut cmd = tool("ffmpeg")?;
    cmd.args([
        "-v",
        "error",
        "-nostdin",
        "-f",
        "rawvideo",
        "-pixel_format",
        "rgba",
        "-video_size",
        &format!("{}x{}", src.w, src.h),
        "-i",
        "pipe:0",
    ]);
    let mut filters = Vec::new();
    match src.rotation.rem_euclid(360) {
        90 => filters.push("transpose=cclock"),
        180 => {
            filters.push("hflip");
            filters.push("vflip");
        }
        270 => filters.push("transpose=clock"),
        _ => (),
    }
    if mask {
        filters.push("alphaextract");
    }
    if !filters.is_empty() {
        cmd.args(["-vf", &filters.join(",")]);
    }
    cmd.args([
        "-frames:v",
        "1",
        "-c:v",
        "png",
        "-threads:v",
        "1",
        "-f",
        "image2pipe",
        "pipe:1",
    ]);
    collect(job, &mut cmd, Some(rgba))
}

pub(super) fn infer_frame(
    engine: &mut engine::Engine,
    job: &Job,
    opts: &ort::session::RunOptions,
    rgba: &mut [u8],
    source: &Source,
    rotated: &mut Vec<u8>,
) -> Result<()> {
    let turn = source.rotation.rem_euclid(360);
    if turn == 0 {
        return engine.apply(rgba, source.w, source.h, opts, || job.check());
    }
    let (width, height) = source.display_dimensions();
    rotated.resize(rgba.len(), 0);
    let target = |x: usize, y: usize| {
        let (u, v) = match turn {
            90 => (y, source.w - 1 - x),
            180 => (source.w - 1 - x, source.h - 1 - y),
            _ => (source.h - 1 - y, x),
        };
        (v * width + u) * 4
    };
    for y in 0..source.h {
        for x in 0..source.w {
            let i = (y * source.w + x) * 4;
            let j = target(x, y);
            rotated[j..j + 4].copy_from_slice(&rgba[i..i + 4]);
        }
    }
    engine.apply(rotated, width, height, opts, || job.check())?;
    for y in 0..source.h {
        for x in 0..source.w {
            let i = (y * source.w + x) * 4;
            let j = target(x, y);
            rgba[i..i + 4].copy_from_slice(&rotated[j..j + 4]);
        }
    }
    Ok(())
}

struct PendingOutput {
    final_path: PathBuf,
    temporary: PathBuf,
    _scratch: alpha::Scratch,
    _reservation: OutputPathReservation,
}
impl PendingOutput {
    fn new(path: PathBuf) -> Result<Self> {
        let res = OutputPathReservation::for_unique_output(&path, true);
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let scratch = alpha::Scratch::new(parent, "matting-output")?;
        let temporary = scratch.0.join(path.file_name().ok_or("输出没有文件名")?);
        Ok(Self {
            final_path: path,
            temporary,
            _scratch: scratch,
            _reservation: res,
        })
    }
}
fn publish(job: &Job, outputs: Vec<PendingOutput>) -> Result<Vec<String>> {
    job.check()?;
    let mut published: Vec<&Path> = Vec::new();
    for item in &outputs {
        if let Err(e) = alpha::publish_new(&item.temporary, &item.final_path) {
            for file in published {
                let _ = std::fs::remove_file(file);
            }
            return Err(format!(
                "无法发布抠图输出 {}：{e}",
                item.final_path.display()
            ));
        }
        published.push(&item.final_path);
    }
    Ok(published
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect())
}

fn orientation(job: &Job, pending: &mut PendingOutput, expected: i64) -> Result<()> {
    if expected == 0 {
        return Ok(());
    }
    let old = pending.temporary.to_string_lossy();
    if (angle(video_stream(&probe_info(job, &old)?)?) - expected).rem_euclid(360) == 0 {
        return Ok(());
    }
    let fixed = pending._scratch.0.join(format!(
        "rotated.{}",
        pending
            .temporary
            .extension()
            .and_then(|s| s.to_str())
            .ok_or("输出无扩展名")?
    ));
    let mut cmd = tool("ffmpeg")?;
    cmd.args([
        "-v",
        "error",
        "-nostdin",
        "-copyts",
        "-noautorotate",
        "-display_rotation:v:0",
        &expected.to_string(),
        "-i",
        &old,
        "-map",
        "0",
        "-c",
        "copy",
        "-avoid_negative_ts",
        "disabled",
    ]);
    if fixed.extension().is_some_and(|e| e == "mov" || e == "mp4") {
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.arg(&fixed);
    let (mut p, _, _) = Process::spawn(job, &mut cmd, false, false)?;
    p.finish(job)?;
    let actual = angle(video_stream(&probe_info(job, &fixed.to_string_lossy())?)?);
    if (actual - expected).rem_euclid(360) != 0 {
        return Err("目标容器未保留原片显示旋转，未输出".into());
    }
    pending.temporary = fixed;
    Ok(())
}

fn video_flow(
    job: &Job,
    input: &str,
    src: &Source,
    opts: &RunRequest,
    output: Option<&OutputOptions>,
    mut apply: impl FnMut(&mut [u8], u64) -> Result<()>,
) -> Result<Vec<String>> {
    let projection = match opts.mode {
        Mode::Transparent => None,
        mode => {
            let mut raw = opts
                .alpha_options
                .clone()
                .unwrap_or_else(|| serde_json::json!({}));
            if !raw.is_object() {
                return Err("alphaOptions 必须是对象".into());
            }
            raw["mode"] = serde_json::json!(if matches!(mode, Mode::Stack) {
                "stack"
            } else {
                "split"
            });
            if raw.get("format").is_none() && opts.format.is_some() {
                raw["format"] = serde_json::json!(opts.format);
            }
            // The command's common preset can be used for both modes.
            let mut projected: alpha::Decompose = serde_json::from_value(raw).map_err(msg)?;
            projected.fill_preset(opts.preset.clone());
            Some(projected)
        }
    };
    let (filter, plan) = alpha::matting_plan(
        input,
        projection,
        opts.format.as_deref(),
        opts.preset.as_ref(),
        output,
        &src.audio,
        src.rotation,
    )?;
    let mut encoder = tool("ffmpeg")?;
    encoder.args([
        "-v",
        "error",
        "-nostdin",
        "-copyts",
        "-noautorotate",
        "-f",
        "nut",
        "-i",
        "pipe:0",
        "-i",
        input,
        "-filter_complex_threads",
        "1",
    ]);
    let clock_source = if filter.is_some() { "filter" } else { "demux" };
    if let Some(graph) = filter {
        encoder.args(["-filter_complex", &graph]);
    }
    let mut staged = Vec::new();
    for (path, args) in plan {
        let item = PendingOutput::new(path)?;
        encoder.args(args).args([
            "-map_metadata",
            "1",
            "-map_chapters",
            "1",
            "-avoid_negative_ts",
            "disabled",
            "-enc_time_base:v",
            clock_source,
        ]);
        encoder.arg(&item.temporary);
        staged.push(item);
    }
    let (mut output_proc, stdin, _) = Process::spawn(job, &mut encoder, true, false)?;
    let mut decoder = tool("ffmpeg")?;
    decoder.args([
        "-v",
        "error",
        "-nostdin",
        "-copyts",
        "-noautorotate",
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
        "rgba",
        "-fps_mode",
        "passthrough",
        "-enc_time_base:v",
        "demux",
        "-write_index",
        "0",
        "-f",
        "nut",
        "pipe:1",
    ]);
    let (mut input_proc, _, stdout) = Process::spawn(job, &mut decoder, false, true)?;
    let input = BufReader::with_capacity(128 * 1024, stdout.unwrap());
    let output = BufWriter::with_capacity(128 * 1024, stdin.unwrap());
    let relayed = nut::relay(input, output, src.bytes(), |frame, n| {
        job.check()?;
        apply(frame, n)?;
        job.check()
    });
    if let Err(e) = relayed {
        // Terminate both sides before returning any partial attempt.
        if job.check().is_err() {
            return job.check().map(|_| Vec::new());
        }
        // On a broken encoder pipe prefer FFmpeg's actionable error.
        if output_proc
            .handle
            .lock()
            .map_err(msg)?
            .try_wait()
            .map_err(msg)?
            .is_some()
        {
            output_proc.finish(job)?;
        }
        return Err(e);
    }
    input_proc.finish(job)?;
    output_proc.finish(job)?;
    for pending in &mut staged {
        orientation(job, pending, src.rotation)?;
    }
    publish(job, staged)
}

pub(super) fn run(
    job: &Job,
    root: &Path,
    input: &str,
    model: models::Model,
    opts: &RunRequest,
    output: Option<&OutputOptions>,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<(Vec<String>, engine::Metrics)> {
    let src = probe(job, input)?;
    let scratch = alpha::Scratch::new(&std::env::temp_dir(), "matting-profile")?;
    let mut engine = engine::Engine::new(root, model, opts.params, scratch.0.join("ort"), || {
        job.check()
    })?;
    let run = job.run_options()?;
    let mut rotated = Vec::new();
    let mut apply = |rgba: &mut [u8], n| {
        infer_frame(&mut engine, job, &run, rgba, &src, &mut rotated)?;
        progress(n + 1, src.frames);
        Ok(())
    };
    let outputs = if src.image {
        let mut frame = one_frame(job, input, 0.0, &src)?;
        apply(&mut frame, 0)?;
        let mut paths = Vec::new();
        for mask in [false, true] {
            if mask && !opts.mask {
                break;
            }
            let suffix = if mask { "_alpha" } else { "_matte" };
            let key = alpha::matting_image_destination(input, output, suffix)?;
            let next = PendingOutput::new(key)?;
            std::fs::write(&next.temporary, png(job, &frame, &src, mask)?).map_err(msg)?;
            paths.push(next);
        }
        publish(job, paths)?
    } else {
        video_flow(job, input, &src, opts, output, &mut apply)?
    };
    Ok((outputs, engine.metrics()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matting::{models::RVM_MOBILE, preview, PreviewOptions};

    #[test]
    fn late_collision_preserves_existing_mask_and_rolls_back_rgb() -> Result<()> {
        let dir = alpha::Scratch::new(&std::env::temp_dir(), "matting-collision")?;
        let rgb = dir.0.join("人像 彩色.png");
        let mask = dir.0.join("人像 蒙版.png");
        let mut pending = Vec::new();
        for path in [&rgb, &mask] {
            let item = PendingOutput::new(crate::unique_output_path(path.clone())?)?;
            std::fs::write(&item.temporary, b"new").map_err(msg)?;
            pending.push(item);
        }
        std::fs::write(&mask, b"existing").map_err(msg)?;
        assert!(publish(&Job::new(), pending).is_err());
        assert_eq!(std::fs::read(mask).map_err(msg)?, b"existing");
        assert!(!rgb.exists());
        assert_eq!(std::fs::read_dir(&dir.0).map_err(msg)?.count(), 1);
        Ok(())
    }

    fn make_video(job: &Job, input: Option<&Path>, target: &Path) -> Result<()> {
        let intermediate = target.with_file_name("base.mov");
        let mut cmd = tool("ffmpeg")?;
        cmd.args(["-v", "error", "-nostdin"]);
        if let Some(image) = input {
            cmd.args(["-loop", "1", "-framerate", "10", "-i"])
                .arg(image);
        } else {
            cmd.args(["-f", "lavfi", "-i", "testsrc2=s=48x32:r=10:d=0.4"]);
        }
        cmd.args([
            "-f",
            "lavfi",
            "-i",
            "sine=f=400:d=0.6",
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-vf",
            r"scale=96:72,transpose=clock,setpts=N+gte(N\,2)",
            "-frames:v",
            "4",
            "-fps_mode",
            "passthrough",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ])
        .arg(&intermediate);
        let (mut p, _, _) = Process::spawn(job, &mut cmd, false, false)?;
        p.finish(job)?;
        let mut cmd = tool("ffmpeg")?;
        cmd.args(["-v", "error", "-nostdin", "-display_rotation", "90", "-i"])
            .arg(intermediate)
            .args(["-map", "0", "-c", "copy"])
            .arg(target);
        let (mut p, _, _) = Process::spawn(job, &mut cmd, false, false)?;
        p.finish(job)
    }

    fn timestamps(job: &Job, path: &str) -> Result<Vec<String>> {
        let mut cmd = tool("ffprobe")?;
        cmd.args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=best_effort_timestamp_time",
            "-of",
            "json",
            path,
        ]);
        let info: Value = serde_json::from_slice(&collect(job, &mut cmd, None)?).map_err(msg)?;
        Ok(info["frames"]
            .as_array()
            .ok_or("未读到视频 PTS")?
            .iter()
            .map(|f| f["best_effort_timestamp_time"].as_str().unwrap().into())
            .collect())
    }

    fn fixture_output(
        job: &Job,
        input: &str,
        out: &str,
        expected: &[String],
        has_alpha: bool,
        has_audio: bool,
    ) -> Result<()> {
        let info = probe_info(job, out)?;
        let track = video_stream(&info)?;
        assert_eq!(angle(track).rem_euclid(360), 90);
        assert_eq!(
            crate::alpha::has_alpha(track),
            has_alpha,
            "{input} -> {out}"
        );
        assert_eq!(
            info["streams"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["codec_type"] == "audio"),
            has_audio
        );
        assert_eq!(timestamps(job, out)?, expected);
        Ok(())
    }

    #[test]
    fn ffmpeg_nut_relay_keeps_vfr_audio_rotation_and_w1b_outputs() -> Result<()> {
        let job = Job::new();
        let scratch = alpha::Scratch::new(&std::env::temp_dir(), "matting-pipe-test")?;
        let input = scratch.0.join("vfr.mov");
        make_video(&job, None, &input)?;
        let input = input.to_str().unwrap();
        let src = probe(&job, input)?;
        let expected = timestamps(&job, input)?;
        let clock = expected
            .iter()
            .map(|s| s.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        let relative = clock
            .iter()
            .map(|&p| ((p - clock[0]) * 1000.0).round() as i64)
            .collect::<Vec<_>>();
        assert_eq!(relative, [0, 100, 300, 400]);
        for mode in [Mode::Transparent, Mode::Split, Mode::Stack] {
            let options = RunRequest {
                mode,
                format: Some(
                    if matches!(mode, Mode::Transparent) {
                        "ffv1_alpha"
                    } else {
                        "h264"
                    }
                    .into(),
                ),
                ..Default::default()
            };
            let outputs = video_flow(&job, input, &src, &options, None, |frame, _| {
                for (n, p) in frame.chunks_exact_mut(4).enumerate() {
                    p[3] = if n % 96 < 48 { 0 } else { 255 };
                }
                Ok(())
            })?;
            assert_eq!(
                outputs.len(),
                if matches!(mode, Mode::Split) { 2 } else { 1 }
            );
            for (i, path) in outputs.iter().enumerate() {
                fixture_output(
                    &job,
                    input,
                    path,
                    &expected,
                    matches!(mode, Mode::Transparent),
                    i == 0,
                )?;
            }
        }
        Ok(())
    }

    #[test]
    fn stopping_relay_reaps_children_and_leaves_no_partial_output() -> Result<()> {
        let job = Job::new();
        let dir = alpha::Scratch::new(&std::env::temp_dir(), "matting-cancel-media")?;
        let input = dir.0.join("source.mov");
        make_video(&job, None, &input)?;
        let input = input.to_str().unwrap();
        let source = probe(&job, input)?;
        let mut stop = None;
        let error = video_flow(
            &job,
            input,
            &source,
            &RunRequest::default(),
            None,
            |_pixels, frame| {
                if frame == 1 {
                    stop = Some(std::time::Instant::now());
                    job.cancel();
                }
                Ok(())
            },
        )
        .unwrap_err();
        assert!(error.contains("取消"), "{error}");
        let latency = stop
            .ok_or("did not reach the cancellation point")?
            .elapsed();
        assert!(latency.as_secs_f32() < 2.0, "cancel took {latency:?}");
        println!(
            "active raw-pipe cancel and teardown: {:.0} ms",
            latency.as_secs_f64() * 1000.0
        );
        assert_eq!(std::fs::read_dir(&dir.0).map_err(msg)?.count(), 2);
        Ok(())
    }

    #[test]
    #[ignore = "requires RVM MobileNetV3 weights, DirectML and synthetic portrait PNG/MP4"]
    fn directml_exports_and_cancels_without_overwriting() -> Result<()> {
        let cache = PathBuf::from(std::env::var_os("SHADOW_MATTING_TEST_MODELS").ok_or("models")?);
        let dir = alpha::Scratch::new(&std::env::temp_dir(), "matting-export")?;
        let opts: RunRequest = serde_json::from_value(serde_json::json!({
            "device":"directml", "deviceId":0, "format":"ffv1_alpha", "mask":true
        }))
        .map_err(msg)?;
        for (name, ext, expected) in [
            ("SHADOW_MATTING_TEST_PORTRAIT", "png", 1),
            ("SHADOW_MATTING_TEST_VIDEO", "mp4", 8),
        ] {
            let source = dir.0.join(format!("合成 人像.{ext}"));
            std::fs::copy(std::env::var_os(name).ok_or(name)?, &source).map_err(msg)?;
            let input = source.to_str().unwrap();
            let prior = source.with_file_name(if ext == "png" {
                "合成人像_matte.png"
            } else {
                "合成人像_matte.mkv"
            });
            std::fs::write(&prior, b"keep").map_err(msg)?;
            let job = Job::new();
            let start = std::time::Instant::now();
            let mut frames = Vec::new();
            let (paths, metrics) = run(&job, &cache, input, RVM_MOBILE, &opts, None, |n, _| {
                frames.push(n)
            })?;
            let elapsed = start.elapsed();
            assert_eq!(frames, (1..=expected).collect::<Vec<_>>());
            assert!(metrics.dml_nodes > 0 && metrics.frames == expected);
            assert_eq!(std::fs::read(&prior).map_err(msg)?, b"keep");
            assert!(paths[0].ends_with(if ext == "png" {
                "_matte_2.png"
            } else {
                "_matte_2.mkv"
            }));
            let src = probe(&job, input)?;
            let out = probe(&job, &paths[0])?;
            assert_eq!((out.w, out.h, &out.audio), (src.w, src.h, &src.audio));
            let mut cmd = tool("ffmpeg")?;
            cmd.args([
                "-v", "error", "-xerror", "-i", &paths[0], "-pix_fmt", "rgba", "-f", "rawvideo",
                "pipe:1",
            ]);
            let bytes = collect(&job, &mut cmd, None)?;
            assert_eq!(bytes.len(), src.bytes() * expected as usize);
            let mut ranges = Vec::new();
            for frame in bytes.chunks_exact(src.bytes()) {
                let (lo, hi) = frame
                    .chunks_exact(4)
                    .fold((255, 0), |(lo, hi), p| (lo.min(p[3]), hi.max(p[3])));
                assert!(lo < 32 && hi > 225, "alpha {lo}..{hi}");
                assert!(frame.chunks_exact(4).any(|p| p[3] > 225 && p[0] > 100));
                ranges.push((lo, hi));
            }
            println!(
                "{ext} {}x{} {elapsed:?} alpha {ranges:?} {metrics:?}",
                src.w, src.h
            );
            if src.image {
                let mask = one_frame(&job, &paths[1], 0.0, &src)?;
                assert!(mask
                    .chunks_exact(4)
                    .zip(bytes.chunks_exact(4))
                    .all(|(m, p)| m[0] == p[3]));
            } else {
                assert_eq!(timestamps(&job, input)?, timestamps(&job, &paths[0])?);
            }
            let count = std::fs::read_dir(&dir.0).map_err(msg)?.count();
            let mut stopped = None;
            let result = run(&job, &cache, input, RVM_MOBILE, &opts, None, |_, _| {
                stopped = Some(std::time::Instant::now());
                job.cancel();
            });
            assert!(result.unwrap_err().contains("取消"));
            println!("{ext} teardown {:?}", stopped.unwrap().elapsed());
            assert_eq!(std::fs::read_dir(&dir.0).map_err(msg)?.count(), count);
            assert!(job
                .children
                .lock()
                .unwrap()
                .iter()
                .all(|child| child.upgrade().is_none()));
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires official RVM weights, DirectML runtime and a portrait fixture"]
    fn directml_rvm_preview_and_video() -> Result<()> {
        let job = Job::new();
        let scratch = alpha::Scratch::new(&std::env::temp_dir(), "matting-dml-test")?;
        let cache = PathBuf::from(
            std::env::var_os("SHADOW_MATTING_TEST_MODELS").ok_or("SHADOW_MATTING_TEST_MODELS")?,
        );
        let image = PathBuf::from(
            std::env::var_os("SHADOW_MATTING_TEST_PORTRAIT")
                .ok_or("SHADOW_MATTING_TEST_PORTRAIT")?,
        );
        let params = engine::Params {
            device: engine::Device::Directml,
            ..Default::default()
        };
        let preview = preview(
            &job,
            &cache,
            image.to_str().unwrap(),
            0.0,
            RVM_MOBILE,
            PreviewOptions { params, mask: true },
        )?;
        assert!(preview
            .rgba_png
            .starts_with("data:image/png;base64,iVBORw0KGgo"));
        assert!(preview
            .mask_png
            .as_ref()
            .unwrap()
            .starts_with("data:image/png;base64,iVBORw0KGgo"));
        assert!(preview.metrics.dml_nodes > 0);
        use base64::Engine as _;
        let png = base64::engine::general_purpose::STANDARD
            .decode(preview.rgba_png.split_once(',').unwrap().1)
            .map_err(msg)?;
        let png_path = scratch.0.join("preview.png");
        std::fs::write(&png_path, &png).map_err(msg)?;
        let src = probe(&job, png_path.to_str().unwrap())?;
        let pixels = one_frame(&job, png_path.to_str().unwrap(), 0.0, &src)?;
        let (lo, hi) = pixels
            .chunks_exact(4)
            .fold((255, 0), |(l, h), p| (l.min(p[3]), h.max(p[3])));
        assert!(
            lo < 32 && hi > 225,
            "real portrait alpha extremes: {lo} {hi}"
        );
        println!(
            "Preview {}x{} alpha {lo}..{hi}: {:?}",
            preview.width, preview.height, preview.metrics
        );
        let input = scratch.0.join("rvm.mov");
        make_video(&job, Some(&image), &input)?;
        let input = input.to_str().unwrap();
        let expected = timestamps(&job, input)?;
        for mode in [Mode::Transparent, Mode::Split] {
            let start = std::time::Instant::now();
            let transparent = matches!(mode, Mode::Transparent);
            let opts = RunRequest {
                params,
                mode,
                format: Some(if transparent { "ffv1_alpha" } else { "h264" }.into()),
                ..Default::default()
            };
            let (outputs, metrics) = run(&job, &cache, input, RVM_MOBILE, &opts, None, |_, _| {})?;
            assert!(metrics.dml_nodes > 0 && metrics.frames == 4);
            let elapsed = start.elapsed().as_secs_f64();
            println!(
                "{}: {:?}, total {:.1} ms, {:.2} fps",
                if transparent { "transparent" } else { "split" },
                metrics,
                elapsed * 1000.0,
                4.0 / elapsed
            );
            for (i, path) in outputs.iter().enumerate() {
                fixture_output(&job, input, path, &expected, transparent, i == 0)?;
            }
        }
        Ok(())
    }
}
