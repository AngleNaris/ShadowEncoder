use super::{nut, Job, Result};
use crate::{alpha, OutputPathReservation};
use serde_json::Value;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) fn msg(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(crate) fn tool(name: &str) -> Result<Command> {
    if !crate::resolve_media_program(name).is_absolute() {
        return Err(format!(
            "未找到受控 {name}，请使用随包或 Shadow Manager 运行时"
        ));
    }
    Ok(crate::media_command(name))
}

pub(crate) struct Process {
    handle: super::ChildHandle,
    errors: Option<std::thread::JoinHandle<Vec<u8>>>,
}
impl Process {
    pub(crate) fn spawn(
        job: &Job,
        cmd: &mut Command,
        stdin: bool,
        stdout: bool,
    ) -> Result<(Self, Option<ChildStdin>, Option<ChildStdout>)> {
        Self::spawn_input(
            job,
            cmd,
            if stdin { Stdio::piped() } else { Stdio::null() },
            stdout,
        )
    }
    pub(crate) fn spawn_input(
        job: &Job,
        cmd: &mut Command,
        stdin: Stdio,
        stdout: bool,
    ) -> Result<(Self, Option<ChildStdin>, Option<ChildStdout>)> {
        job.check()?;
        let mut child = cmd
            .stdin(stdin)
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
    pub(crate) fn finish(&mut self, job: &Job) -> Result<()> {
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
                "子进程失败（{status}）：{}",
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

pub(crate) fn collect(job: &Job, cmd: &mut Command, input: Option<&[u8]>) -> Result<Vec<u8>> {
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

pub(crate) struct Source {
    pub w: usize,
    pub h: usize,
    pub rotation: i64,
    pub image: bool,
    pub frames: Option<u64>,
    pub audio: Vec<String>,
}
impl Source {
    pub(crate) fn bytes(&self) -> usize {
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
pub(crate) fn angle(stream: &Value) -> i64 {
    stream["side_data_list"]
        .as_array()
        .and_then(|a| a.iter().find_map(|s| s["rotation"].as_f64()))
        .unwrap_or(0.0)
        .round() as i64
}

pub(crate) fn probe_info(job: &Job, path: &str) -> Result<Value> {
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
pub(crate) fn video_stream(info: &Value) -> Result<&Value> {
    info["streams"]
        .as_array()
        .and_then(|s| {
            s.iter()
                .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
        })
        .ok_or_else(|| "无法读取输入画面规格".into())
}
pub(crate) fn probe(job: &Job, input: &str) -> Result<Source> {
    let extension = Path::new(input)
        .extension()
        .and_then(|p| p.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let image = matches!(
        extension.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "bmp"
            | "tif"
            | "tiff"
            | "avif"
            | "gif"
            | "heic"
            | "heif"
            | "ico"
            | "jfif"
            | "tga"
    );
    if !image
        && !matches!(
            extension.as_str(),
            "mp4"
                | "mov"
                | "mkv"
                | "webm"
                | "m4v"
                | "avi"
                | "mxf"
                | "mts"
                | "m2ts"
                | "ts"
                | "3g2"
                | "3gp"
                | "asf"
                | "flv"
                | "mpeg"
                | "mpg"
                | "ogv"
                | "rm"
                | "rmvb"
                | "vob"
                | "wmv"
        )
    {
        return Err(format!("不支持的媒体输入格式：{extension}"));
    }
    let probe = probe_info(job, input)?;
    let stream = video_stream(&probe)?;
    let dimension = |field| {
        stream[field]
            .as_u64()
            .filter(|n| (1..=8192).contains(n))
            .map(|n| n as usize)
            .ok_or("媒体画面尺寸无效或超过 8192 像素")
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

pub(crate) fn one_frame(job: &Job, input: &str, time: f64, src: &Source) -> Result<Vec<u8>> {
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
pub(crate) fn png(job: &Job, rgba: &[u8], src: &Source, mask: bool) -> Result<Vec<u8>> {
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

pub(crate) struct PendingOutput {
    pub final_path: PathBuf,
    pub temporary: PathBuf,
    _scratch: alpha::Scratch,
    _reservation: OutputPathReservation,
}
impl PendingOutput {
    pub(crate) fn new(path: PathBuf) -> Result<Self> {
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
pub(crate) fn publish(job: &Job, outputs: Vec<PendingOutput>) -> Result<Vec<String>> {
    job.check()?;
    let mut published: Vec<&Path> = Vec::new();
    for item in &outputs {
        if let Err(e) = alpha::publish_new(&item.temporary, &item.final_path) {
            for file in published {
                let _ = std::fs::remove_file(file);
            }
            return Err(format!(
                "无法发布媒体输出 {}：{e}",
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

pub(crate) fn orientation(job: &Job, pending: &mut PendingOutput, expected: i64) -> Result<()> {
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

pub(crate) fn relay(
    job: &Job,
    input: &str,
    src: &Source,
    scale: usize,
    mut encoder: Command,
    mut apply: impl FnMut(&mut [u8], u64) -> Result<()>,
) -> Result<()> {
    let (mut output_proc, stdin, _) = Process::spawn(job, &mut encoder, true, false)?;
    let mut decoder = tool("ffmpeg")?;
    decoder.args([
        "-v",
        "error",
        "-nostdin",
        "-copyts",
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
        "rgba",
        "-fps_mode",
        "passthrough",
        "-enc_time_base:v",
        "demux",
        "-write_index",
        "0",
        "-f",
        "nut",
    ]);
    // NUT packets retain the source clock. Reserve output space without resampling the original.
    if scale > 1 {
        decoder.args(["-vf", &format!("format=rgba,pad=iw*{scale}:ih*{scale}:0:0")]);
    }
    decoder.arg("pipe:1");
    let (mut input_proc, _, stdout) = Process::spawn(job, &mut decoder, false, true)?;
    let input = BufReader::with_capacity(128 * 1024, stdout.unwrap());
    let output = BufWriter::with_capacity(128 * 1024, stdin.unwrap());
    let relayed = nut::relay(input, output, src.bytes() * scale * scale, |frame, n| {
        job.check()?;
        apply(frame, n)?;
        job.check()
    });
    if let Err(e) = relayed {
        // Terminate both sides before returning any partial attempt.
        if job.check().is_err() {
            return job.check();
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
    Ok(())
}
