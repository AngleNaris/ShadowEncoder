#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent_ipc;
#[cfg(windows)]
mod quality;
#[cfg(not(windows))]
mod quality {
    #[tauri::command]
    pub async fn scan_quality() -> Result<(), String> {
        Err("未测 · 本地质量评测目前仅支持 Windows x64，请使用 Manager 中的 Windows 运行环境".into())
    }
}
mod alpha;
#[cfg(windows)]
mod ai;
#[cfg(windows)]
mod matting;
#[cfg(target_os = "linux")]
mod mpv_gpu;
#[cfg(not(target_os = "macos"))]
mod mpv_player;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod mpv_windows;
#[cfg(windows)]
mod upscale;
mod workflow_script;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager};
#[cfg(target_os = "windows")]
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[cfg(windows)]
fn runtime_entry(id: &str) -> Option<Value> {
    let path = PathBuf::from(std::env::var_os("SHADOW_RUNTIMES_MANIFEST")?);
    let registry: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    registry.get("runtimes")?.get(id).cloned()
}

#[cfg(windows)]
fn media_pair() -> &'static Option<[PathBuf; 2]> {
    static PAIR: OnceLock<Option<[PathBuf; 2]>> = OnceLock::new();
    PAIR.get_or_init(|| {
        let entry = runtime_entry("ffmpeg");
        let pair = ["SHADOW_RUNTIME_FFMPEG", "SHADOW_RUNTIME_FFPROBE"].map(|key| {
            std::env::var_os(key).map(PathBuf::from)
                .or_else(|| entry.as_ref()?["env"][key].as_str().map(PathBuf::from))
                .unwrap_or_default()
        });
        let valid = |paths: &[PathBuf; 2]| {
            let versions = [0, 1].map(|i| {
                if !paths[i].is_absolute() { return None; }
                let tool = ["ffmpeg", "ffprobe"][i];
                let out = Command::new(&paths[i]).creation_flags(CREATE_NO_WINDOW)
                    .arg("-version").output().ok()?;
                let text = String::from_utf8_lossy(&out.stdout);
                if !out.status.success() || parse_media_major(&text, tool) != Some(9) { return None; }
                Some(text.split_whitespace().nth(2)?.to_owned())
            });
            versions[0].is_some() && versions[0] == versions[1]
        };
        if valid(&pair) { return Some(pair); }
        if cfg!(debug_assertions) {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ffmpeg/win");
            let dev = [dir.join("ffmpeg.exe"), dir.join("ffprobe.exe")];
            if valid(&dev) { return Some(dev); }
        }
        None
    })
}

fn resolve_media_program(program: &str) -> PathBuf {
    #[cfg(windows)]
    if matches!(program, "ffmpeg" | "ffprobe") {
        return media_pair().as_ref().map(|paths| paths[usize::from(program == "ffprobe")].clone())
            .unwrap_or_default();
    }
    #[cfg(target_os = "macos")]
    if matches!(program, "ffmpeg" | "ffprobe") {
        let variable = if program == "ffmpeg" { "SHADOW_RUNTIME_FFMPEG" } else { "SHADOW_RUNTIME_FFPROBE" };
        if let Some(path) = std::env::var_os(variable).map(PathBuf::from) {
            if path.is_absolute() && path.is_file() {
                return path;
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let bundled = dir.join("../Resources/media").join(program);
                if bundled.is_file() {
                    return bundled;
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    if matches!(program, "ffmpeg" | "ffprobe") {
        for dir in ["/opt/homebrew/bin", "/usr/local/bin"] {
            let path = Path::new(dir).join(program);
            if path.is_file() {
                return path;
            }
        }
    }
    PathBuf::from(program)
}

fn media_command(program: &str) -> Command {
    let command = Command::new(resolve_media_program(program));
    #[cfg(target_os = "windows")]
    let command = {
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    command
}

#[derive(Clone, Serialize)]
struct Progress {
    percent: f32,
    file_percent: f32,
    file_index: usize,
    file_count: usize,
    fps: f32,
    detail: String,
    time_seconds: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_path: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutputOptions {
    mode: String,
    #[serde(default)]
    name_template: String,
    #[serde(default)]
    subdirectory: String,
    #[serde(default)]
    directory: String,
    #[serde(default)]
    preset_name: String,
    #[serde(default)]
    resolution: String,
    #[serde(default)]
    fps_label: String,
    #[serde(default)]
    codec_label: String,
    #[serde(default)]
    bitrate_label: String,
    #[serde(default)]
    unique_name: bool,
}

fn sanitize_filename_component(value: &str) -> String {
    value
        .trim()
        .chars()
        .filter(|character| !character.is_whitespace())
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                )
            {
                '_'
            } else {
                character
            }
        })
        .collect::<String>()
        .trim_end_matches(['.', ' '])
        .to_string()
}

fn ensure_simple_relative_dir(value: &str) -> Result<PathBuf, String> {
    let path = Path::new(value.trim());
    if value.trim().is_empty()
        || path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err("子目录必须位于原文件目录内".into());
    }
    Ok(path.to_path_buf())
}

fn output_paths_equal(input: &Path, output: &Path) -> bool {
    if cfg!(windows) {
        input
            .to_string_lossy()
            .eq_ignore_ascii_case(&output.to_string_lossy())
    } else {
        input == output
    }
}

fn unique_output_path(path: PathBuf) -> Result<PathBuf, String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or_else(|| format!("无法为同名输出生成唯一文件名: {}", path.display()))?;
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    let mut reservations = reserved_output_paths()
        .lock()
        .map_err(|error| error.to_string())?;
    for index in 1..=1_000_000_u32 {
        let filename = if extension.is_empty() {
            if index == 1 {
                stem.to_string()
            } else {
                format!("{stem}_{index}")
            }
        } else {
            if index == 1 {
                format!("{stem}.{extension}")
            } else {
                format!("{stem}_{index}.{extension}")
            }
        };
        let candidate = parent.join(filename);
        let key = output_reservation_key(&candidate);
        if !candidate.exists() && reservations.insert(key) {
            return Ok(candidate);
        }
    }
    Err(format!("无法为同名输出生成唯一文件名: {}", path.display()))
}

static RESERVED_OUTPUT_PATHS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn reserved_output_paths() -> &'static Mutex<HashSet<String>> {
    RESERVED_OUTPUT_PATHS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn output_reservation_key(path: &Path) -> String {
    let path = path.to_string_lossy().to_string();
    if cfg!(windows) {
        path.to_ascii_lowercase()
    } else {
        path
    }
}

struct OutputPathReservation {
    key: Option<String>,
}

impl OutputPathReservation {
    fn for_unique_output(path: &Path, unique_name: bool) -> Self {
        Self {
            key: unique_name.then(|| output_reservation_key(path)),
        }
    }
}

impl Drop for OutputPathReservation {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            if let Ok(mut reservations) = reserved_output_paths().lock() {
                reservations.remove(&key);
            }
        }
    }
}

fn unique_output_directory(path: PathBuf) -> Result<PathBuf, String> {
    if !path.exists() {
        return Ok(path);
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let directory_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| format!("无法为同名序列帧目录生成唯一名称: {}", path.display()))?;
    for index in 2..=1_000_000_u32 {
        let candidate = parent.join(format!("{directory_name}_{index}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "无法为同名序列帧目录生成唯一名称: {}",
        path.display()
    ))
}

fn resolve_output_path(
    input: &str,
    options: Option<&OutputOptions>,
    default_suffix: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    let input_path = Path::new(input);
    let parent = input_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = input_path
        .file_stem()
        .and_then(|value| value.to_str())
        .map(sanitize_filename_component)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("无法解析输入文件名: {input}"))?;
    let extension = extension.trim_start_matches('.');
    let default_name = format!("{stem}{default_suffix}.{extension}");
    let output = match options.map(|value| value.mode.as_str()).unwrap_or("source") {
        "source" | "" => {
            if let Some(labels) = options.filter(|value| !value.codec_label.is_empty()) {
                return resolve_output_path(
                    input,
                    Some(&OutputOptions {
                        mode: "rename".into(),
                        name_template: "{name}_{res}_{fps}_{codec}_{bitrate}".into(),
                        ..labels.clone()
                    }),
                    default_suffix,
                    extension,
                );
            }
            let preset = options
                .map(|value| sanitize_filename_component(&value.preset_name))
                .filter(|value| !value.is_empty());
            parent.join(
                preset
                    .map(|value| format!("{stem}_{value}.{extension}"))
                    .unwrap_or(default_name),
            )
        }
        mode @ ("rename" | "fixedRename" | "subdirRename") => {
            let template = options
                .map(|value| value.name_template.trim())
                .filter(|value| !value.is_empty())
                .unwrap_or("{name}{suffix}");
            let rendered = template
                .replace("{name}", &stem)
                .replace("{suffix}", default_suffix)
                .replace(
                    "{preset}",
                    options
                        .map(|value| value.preset_name.as_str())
                        .unwrap_or(""),
                )
                .replace(
                    "{res}",
                    options
                        .map(|value| value.resolution.as_str())
                        .filter(|value| !value.is_empty())
                        .unwrap_or("orig"),
                )
                .replace(
                    "{resolution}",
                    options
                        .map(|value| value.resolution.as_str())
                        .filter(|value| !value.is_empty())
                        .unwrap_or("orig"),
                )
                .replace(
                    "{fps}",
                    options
                        .map(|value| value.fps_label.as_str())
                        .filter(|value| !value.is_empty())
                        .unwrap_or("orig"),
                )
                .replace(
                    "{codec}",
                    options
                        .map(|value| value.codec_label.as_str())
                        .filter(|value| !value.is_empty())
                        .unwrap_or("enc"),
                )
                .replace(
                    "{bitrate}",
                    options
                        .map(|value| value.bitrate_label.as_str())
                        .filter(|value| !value.is_empty())
                        .unwrap_or("default"),
                )
                .replace("{ext}", extension);
            let rendered = sanitize_filename_component(&rendered);
            if rendered.is_empty() || Path::new(&rendered).components().count() != 1 {
                return Err("文件名模板不能包含目录路径".into());
            }
            let file_name = if rendered
                .to_lowercase()
                .ends_with(&format!(".{}", extension.to_lowercase()))
            {
                PathBuf::from(rendered)
            } else {
                PathBuf::from(format!("{rendered}.{extension}"))
            };
            let destination = if mode == "fixedRename" {
                Path::new(
                    options
                        .map(|value| value.directory.trim())
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| "请选择指定输出目录".to_string())?,
                )
            } else {
                parent
            };
            if mode == "subdirRename" {
                destination
                    .join(ensure_simple_relative_dir(
                        options
                            .map(|value| value.subdirectory.as_str())
                            .unwrap_or(""),
                    )?)
                    .join(file_name)
            } else {
                destination.join(file_name)
            }
        }
        "subdir" => parent
            .join(ensure_simple_relative_dir(
                options
                    .map(|value| value.subdirectory.as_str())
                    .unwrap_or(""),
            )?)
            .join(default_name),
        "fixed" => Path::new(
            options
                .map(|value| value.directory.trim())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| "请选择固定输出目录".to_string())?,
        )
        .join(default_name),
        mode => return Err(format!("未知的输出位置模式: {mode}")),
    };
    let unique = options.is_some_and(|value| value.unique_name);
    if !unique && output_paths_equal(input_path, &output) {
        return Err("输出文件不能覆盖原文件".into());
    }
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("无法创建输出目录 {}: {error}", parent.display()))?;
    }
    if unique { unique_output_path(output) } else { Ok(output) }
}

// Reserve the name for concurrent branches and claim the file exclusively before using -y.
// A failed encoder may only remove the empty/partial file created by this invocation.
struct MediaOutput {
    path: String,
    committed: bool,
    _reservation: OutputPathReservation,
}

impl MediaOutput {
    fn claim(path: PathBuf, options: Option<&OutputOptions>) -> Result<Self, String> {
        let path = if options.is_some_and(|o| o.unique_name) {
            path
        } else {
            unique_output_path(path)?
        };
        let reservation = OutputPathReservation::for_unique_output(&path, true);
        std::fs::File::create_new(&path)
            .map_err(|e| format!("无法创建输出文件 {}: {e}", path.display()))?;
        Ok(Self {
            path: path.to_string_lossy().into_owned(),
            committed: false,
            _reservation: reservation,
        })
    }

    fn finish(&mut self) -> Result<(), String> {
        if !std::fs::metadata(&self.path).is_ok_and(|m| m.len() > 0) {
            return Err(format!("未生成有效输出文件: {}", self.path));
        }
        self.committed = true;
        Ok(())
    }
}

impl Drop for MediaOutput {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// 解析 ffmpeg 的 `time=HH:MM:SS.ss` 为秒
fn parse_time_to_secs(t: &str) -> Option<f32> {
    let unsigned = t.strip_prefix('-').unwrap_or(t);
    let parts: Vec<&str> = unsigned.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: f32 = parts[0].parse().ok()?;
    let m: f32 = parts[1].parse().ok()?;
    let s: f32 = parts[2].parse().ok()?;
    let seconds = h * 3600.0 + m * 60.0 + s;
    Some(if t.starts_with('-') {
        -seconds
    } else {
        seconds
    })
}

fn parse_progress(line: &str, duration: f32) -> Option<Progress> {
    let t = line.split("time=").nth(1)?.split_whitespace().next()?;
    let secs = parse_time_to_secs(t)?.max(0.0);
    let percent = if duration > 0.0 {
        (secs / duration * 100.0).min(100.0)
    } else {
        0.0
    };
    let fps = line
        .split("fps=")
        .nth(1)
        .and_then(|s| s.split(',').next()?.split_whitespace().next())
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(0.0);
    Some(Progress {
        percent,
        file_percent: percent,
        file_index: 1,
        file_count: 1,
        fps,
        detail: format!("time={}", t),
        time_seconds: secs,
        source_path: None,
    })
}

#[derive(Clone, Copy)]
struct ProgressContext {
    file_index: usize,
    file_count: usize,
    phase_index: usize,
    phase_count: usize,
}

impl ProgressContext {
    fn single() -> Self {
        Self {
            file_index: 0,
            file_count: 1,
            phase_index: 0,
            phase_count: 1,
        }
    }

    fn aggregate(self, local_percent: f32) -> f32 {
        let file_count = self.file_count.max(1) as f32;
        let phase_count = self.phase_count.max(1) as f32;
        let phase_progress =
            (self.phase_index as f32 + local_percent.clamp(0.0, 100.0) / 100.0) / phase_count;
        ((self.file_index as f32 + phase_progress) / file_count * 100.0).clamp(0.0, 100.0)
    }
}

fn emit_progress_value(
    window: &tauri::Window,
    stage: &str,
    source_path: Option<&str>,
    context: ProgressContext,
    local_percent: f32,
    time_seconds: f32,
    fps: f32,
) {
    let file_index = context.file_index + 1;
    let file_count = context.file_count.max(1);
    let _ = window.emit(
        "ffmpeg-progress",
        Progress {
            percent: context.aggregate(local_percent),
            file_percent: local_percent.clamp(0.0, 100.0),
            file_index,
            file_count,
            fps,
            detail: format!(
                "({file_index}/{file_count}) {stage} | time={}",
                format_progress_time(time_seconds)
            ),
            time_seconds,
            source_path: source_path.map(str::to_string),
        },
    );
}

fn format_progress_time(seconds: f32) -> String {
    let seconds = seconds.max(0.0);
    let hours = (seconds / 3600.0).floor() as u32;
    let minutes = ((seconds % 3600.0) / 60.0).floor() as u32;
    let secs = seconds % 60.0;
    format!("{hours:02}:{minutes:02}:{secs:06.3}")
}

/// 向前端推送一条日志（对应原 ActivityLog 行）
fn emit_log(window: &tauri::Window, line: &str) {
    let _ = window.emit("ffmpeg-log", line.to_string());
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskLogEvent {
    kind: String,
    queue_index: usize,
    queue_total: usize,
    filename: String,
    source_path: String,
    tone: String,
    message: String,
}

fn emit_file_log(
    window: &tauri::Window,
    kind: &str,
    queue_index: usize,
    queue_total: usize,
    source_path: &str,
    tone: &str,
    message: &str,
) {
    let filename = Path::new(source_path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(source_path)
        .to_string();
    let _ = window.emit(
        "ffmpeg-log",
        TaskLogEvent {
            kind: kind.to_string(),
            queue_index,
            queue_total,
            filename,
            source_path: source_path.to_string(),
            tone: tone.to_string(),
            message: message.to_string(),
        },
    );
}

/// 通用：spawn ffmpeg，逐行解析进度并推事件，返回 (success, last_stderr)
type ActiveFfmpeg = Arc<Mutex<Option<Child>>>;

type ActiveFfmpegTasks = HashMap<usize, ActiveFfmpeg>;

static ACTIVE_FFMPEG: OnceLock<Mutex<HashMap<String, ActiveFfmpegTasks>>> = OnceLock::new();
static GIF_CANCEL_FLAGS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
static DIT_CANCEL_FLAGS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
type MediaBatches = HashMap<String, (usize, Arc<AtomicBool>)>;
static MEDIA_BATCHES: OnceLock<Mutex<MediaBatches>> = OnceLock::new();
static DIT_TEMP_SEQUENCE: AtomicUsize = AtomicUsize::new(0);
static FFMPEG_TASK_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

fn active_ffmpeg() -> &'static Mutex<HashMap<String, ActiveFfmpegTasks>> {
    ACTIVE_FFMPEG.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_ffmpeg_task_id() -> usize {
    FFMPEG_TASK_SEQUENCE
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1)
}

fn register_active_ffmpeg(key: &str, task_id: usize, active: ActiveFfmpeg) -> Result<(), String> {
    active_ffmpeg()
        .lock()
        .map_err(|error| error.to_string())?
        .entry(key.to_string())
        .or_default()
        .insert(task_id, active);
    Ok(())
}

fn remove_active_ffmpeg(key: &str, task_id: usize) -> Result<(), String> {
    let mut processes = active_ffmpeg().lock().map_err(|error| error.to_string())?;
    let remove_window = processes
        .get_mut(key)
        .map(|tasks| {
            tasks.remove(&task_id);
            tasks.is_empty()
        })
        .unwrap_or(false);
    if remove_window {
        processes.remove(key);
    }
    Ok(())
}

fn gif_cancel_flags() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    GIF_CANCEL_FLAGS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn dit_cancel_flags() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    DIT_CANCEL_FLAGS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn media_batches() -> &'static Mutex<MediaBatches> {
    MEDIA_BATCHES.get_or_init(|| Mutex::new(HashMap::new()))
}

// Parallel DAG branches share a stop signal until the last command leaves the window.
struct MediaBatch {
    key: String,
    cancelled: Arc<AtomicBool>,
}

impl MediaBatch {
    fn start(key: &str) -> Result<Self, String> {
        let mut batches = media_batches().lock().map_err(|e| e.to_string())?;
        let (users, signal) = batches.entry(key.to_owned()).or_default();
        if signal.load(Ordering::Relaxed) {
            return Err("任务已取消".into());
        }
        *users += 1;
        Ok(Self { key: key.to_owned(), cancelled: signal.clone() })
    }

    fn cancel(key: &str) -> Result<bool, String> {
        let batches = media_batches().lock().map_err(|e| e.to_string())?;
        if let Some((_, signal)) = batches.get(key) {
            signal.store(true, Ordering::Relaxed);
            return Ok(true);
        }
        Ok(false)
    }

    fn check(key: &str) -> Result<(), String> {
        let batches = media_batches().lock().map_err(|e| e.to_string())?;
        if batches.get(key).is_some_and(|(_, signal)| signal.load(Ordering::Relaxed)) {
            return Err("任务已取消".into());
        }
        Ok(())
    }
}

impl Drop for MediaBatch {
    fn drop(&mut self) {
        if let Ok(mut batches) = media_batches().lock() {
            if let Some((users, _)) = batches.get_mut(&self.key) {
                *users -= 1;
                if *users == 0 {
                    batches.remove(&self.key);
                }
            }
        }
    }
}

fn summarize_ffmpeg_stderr(lines: &VecDeque<String>) -> String {
    const SIGNALS: [&str; 8] = [
        "error",
        "failed",
        "invalid",
        "could not",
        "not supported",
        "unsupported",
        "unable",
        "cannot",
    ];
    let diagnostics = lines
        .iter()
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            SIGNALS.iter().any(|signal| lower.contains(signal))
                && lower.trim() != "conversion failed!"
        })
        .rev()
        .take(4)
        .collect::<Vec<_>>();
    if !diagnostics.is_empty() {
        return diagnostics
            .into_iter()
            .rev()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
    }
    lines
        .iter()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

fn run_with_progress_source(
    args: &[String],
    duration: f32,
    window: &tauri::Window,
    stage: &str,
    source_path: Option<&str>,
    context: ProgressContext,
) -> Result<(), String> {
    run_media(args, duration, window, stage, source_path, context, |_| {})
}

// 编码器缓冲首批帧时 out_time 可能持续为 N/A，不能据此估算百分比。
fn initial_frame_count(line: &str, latest_time: f32) -> Option<u64> {
    if latest_time > 0.0 {
        return None;
    }
    line.strip_prefix("frame=")?.trim().parse().ok().filter(|n| *n > 0)
}

fn run_media(
    args: &[String],
    duration: f32,
    window: &tauri::Window,
    stage: &str,
    source_path: Option<&str>,
    context: ProgressContext,
    mut observe: impl FnMut(&str),
) -> Result<(), String> {
    let key = window.label().to_string();
    let task_id = next_ffmpeg_task_id();
    let active = Arc::new(Mutex::new(None));
    let mut cmd = media_command("ffmpeg");
    let mut active_child = active.lock().map_err(|error| error.to_string())?;
    register_active_ffmpeg(&key, task_id, active.clone())?;
    if let Err(error) = MediaBatch::check(&key) {
        remove_active_ffmpeg(&key, task_id)?;
        return Err(error);
    }

    cmd.args(["-nostdin", "-progress", "pipe:2", "-nostats"])
        .args(args)
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => {
            remove_active_ffmpeg(&key, task_id)?;
            return Err(format!("无法启动 ffmpeg: {error}"));
        }
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        remove_active_ffmpeg(&key, task_id)?;
        return Err("无法读取 ffmpeg 错误输出".to_string());
    };
    *active_child = Some(child);
    drop(active_child);
    emit_progress_value(window, stage, source_path, context, 0.0, 0.0, 0.0);
    let mut stderr_tail = VecDeque::with_capacity(24);
    let mut latest_fps = 0.0_f32;
    let mut latest_time = 0.0_f32;
    for bytes in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
        let line = String::from_utf8_lossy(&bytes);
        let trimmed = line.trim();
        if trimmed.contains("pblack:") {
            observe(trimmed);
            continue;
        }
        if let Some(frames) = initial_frame_count(trimmed, latest_time) {
            emit_progress_value(
                window, &format!("{stage} · 已编码 {frames} 帧"), source_path,
                context, 0.0, 0.0, latest_fps,
            );
            continue;
        }
        if let Some(value) = trimmed.strip_prefix("fps=") {
            latest_fps = value.trim().parse::<f32>().unwrap_or(latest_fps);
            continue;
        }
        let machine_time = trimmed
            .strip_prefix("out_time=")
            .and_then(parse_time_to_secs)
            .or_else(|| {
                trimmed
                    .strip_prefix("out_time_us=")
                    .and_then(|value| value.parse::<f64>().ok())
                    .map(|value| (value / 1_000_000.0) as f32)
            });
        if let Some(seconds) = machine_time {
            latest_time = seconds.max(0.0);
            let local_percent = if duration > 0.0 {
                latest_time / duration * 100.0
            } else {
                0.0
            };
            emit_progress_value(
                window,
                stage,
                source_path,
                context,
                local_percent,
                latest_time,
                latest_fps,
            );
            continue;
        }
        if trimmed == "progress=end" {
            emit_progress_value(
                window,
                stage,
                source_path,
                context,
                100.0,
                if duration > 0.0 {
                    duration
                } else {
                    latest_time
                },
                latest_fps,
            );
            continue;
        }
        if trimmed.starts_with("progress=")
            || (trimmed.starts_with("frame=") && !trimmed.contains("time="))
            || trimmed.starts_with("bitrate=")
            || trimmed.starts_with("total_size=")
            || trimmed.starts_with("out_time_ms=")
            || trimmed.starts_with("dup_frames=")
            || trimmed.starts_with("drop_frames=")
            || trimmed.starts_with("speed=")
        {
            continue;
        }
        if let Some(p) = parse_progress(trimmed, duration) {
            emit_progress_value(
                window,
                stage,
                source_path,
                context,
                p.percent,
                p.time_seconds,
                p.fps,
            );
        } else if !trimmed.is_empty() {
            if stderr_tail.len() == 24 {
                stderr_tail.pop_front();
            }
            stderr_tail.push_back(line.into_owned());
        }
    }
    let status = active
        .lock()
        .map_err(|error| error.to_string())?
        .take()
        .ok_or_else(|| "任务已取消".to_string())?
        .wait()
        .map_err(|error| error.to_string());
    remove_active_ffmpeg(&key, task_id)?;
    MediaBatch::check(&key)?;
    let status = status?;
    if status.success() {
        emit_log(window, &format!("[PASS] {} 完成", stage));
        Ok(())
    } else {
        let msg = summarize_ffmpeg_stderr(&stderr_tail);
        let msg = if msg.is_empty() {
            "未知错误".to_string()
        } else {
            msg
        };
        emit_log(window, &format!("[FAIL] {}: {}", stage, msg));
        Err(format!("ffmpeg 失败: {}", msg))
    }
}

fn run_with_progress(
    args: &[String],
    duration: f32,
    window: &tauri::Window,
    stage: &str,
) -> Result<(), String> {
    run_with_progress_source(
        args,
        duration,
        window,
        stage,
        None,
        ProgressContext::single(),
    )
}

fn stop_active_ffmpeg(key: &str) -> Result<usize, String> {
    let active = active_ffmpeg()
        .lock()
        .map_err(|error| error.to_string())?
        .get(key)
        .map(|tasks| tasks.values().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    let mut stopped = 0usize;
    for active in active {
        let mut child = active.lock().map_err(|error| error.to_string())?;
        if let Some(process) = child.as_mut() {
            if process.kill().is_ok() {
                stopped += 1;
            }
        }
    }
    Ok(stopped)
}

#[tauri::command]
async fn cancel_ffmpeg(window: tauri::Window) -> Result<bool, String> {
    // Waiting for native cancellation must not block the WebView message loop.
    run_blocking(move || cancel_window_tasks(window)).await
}

fn cancel_window_tasks(window: tauri::Window) -> Result<bool, String> {
    #[cfg(windows)]
    let ai_cancelled = ai::cancel_for(window.label());
    #[cfg(not(windows))]
    let ai_cancelled = false;
    let gif_cancelled = if let Some(cancelled) = gif_cancel_flags()
        .lock()
        .map_err(|error| error.to_string())?
        .get(window.label())
        .cloned()
    {
        cancelled.store(true, Ordering::Relaxed);
        true
    } else {
        false
    };
    let dit_cancelled = if let Some(cancelled) = dit_cancel_flags()
        .lock()
        .map_err(|error| error.to_string())?
        .get(window.label())
        .cloned()
    {
        cancelled.store(true, Ordering::Relaxed);
        true
    } else {
        false
    };
    let media_cancelled = MediaBatch::cancel(window.label())?;
    let stopped = stop_active_ffmpeg(window.label())?;
    if dit_cancelled {
        emit_log(&window, "[CANCEL] 正在停止 DIT 备份任务");
    }
    if stopped > 0 {
        emit_log(
            &window,
            &format!("[CANCEL] 正在停止 {stopped} 个 FFmpeg 任务"),
        );
    } else if gif_cancelled {
        emit_log(&window, "[CANCEL] 正在停止 Gifski 编码");
    }
    Ok(stopped > 0
        || gif_cancelled
        || dit_cancelled
        || media_cancelled
        || ai_cancelled)
}

async fn run_blocking<F, T>(task: F) -> Result<T, String>
where
    F: FnOnce() -> Result<T, String> + Send + 'static,
    T: Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| format!("任务线程失败: {error}"))?
}

fn null_device() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

fn probe_duration(path: &str) -> f32 {
    probe_duration_until(path, &AtomicBool::new(false)).unwrap_or(0.0)
}

fn probe_duration_until(path: &str, cancelled: &AtomicBool) -> Result<f32, String> {
    // 仅输出一行时长，避免在等待退出时被错误日志填满管道。
    let child = media_command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
            path,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("无法启动 ffprobe: {e}"))?;
    wait_for_duration(child, cancelled, Duration::from_secs(30))
}

fn wait_for_duration(mut child: Child, cancelled: &AtomicBool, timeout: Duration) -> Result<f32, String> {
    let started = std::time::Instant::now();
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        let stopped = cancelled.load(Ordering::Relaxed);
        if stopped || started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if stopped {
                "任务已取消".into()
            } else {
                format!("读取媒体时长超时（{} 秒）", timeout.as_secs())
            });
        }
        thread::sleep(Duration::from_millis(30));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0.0))
}

fn display_dimensions_from_probe(probe: &Value) -> Option<(i32, i32)> {
    let stream = probe["streams"]
        .as_array()?
        .iter()
        .find(|stream| stream["codec_type"] == "video")?;
    let mut width = stream["width"].as_i64()? as i32;
    let mut height = stream["height"].as_i64()? as i32;
    let rotation = stream["side_data_list"]
        .as_array()
        .and_then(|items| items.iter().find_map(|item| item["rotation"].as_i64()))
        .or_else(|| {
            stream["tags"]["rotate"]
                .as_str()
                .and_then(|value| value.parse::<i64>().ok())
        })
        .unwrap_or(0);
    if rotation.rem_euclid(180) == 90 {
        std::mem::swap(&mut width, &mut height);
    }
    Some((width, height))
}

fn probe_display_dimensions(path: &str) -> Result<(i32, i32), String> {
    let output = media_command("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_type,width,height:stream_tags=rotate:stream_side_data=rotation",
            "-of",
            "json",
            path,
        ])
        .output()
        .map_err(|error| format!("无法探测视频尺寸: {error}"))?;
    let probe: Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("无法解析视频尺寸: {error}"))?;
    display_dimensions_from_probe(&probe).ok_or_else(|| "视频尺寸无效".into())
}

fn clamp_crop_to_dimensions(
    crop: Option<(i32, i32, i32, i32)>,
    dimensions: (i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    let (x, y, width, height) = crop?;
    let (video_width, video_height) = dimensions;
    if video_width <= 0 || video_height <= 0 || width <= 0 || height <= 0 {
        return None;
    }
    let x = x.clamp(0, video_width.saturating_sub(1));
    let y = y.clamp(0, video_height.saturating_sub(1));
    let width = width.min(video_width - x).max(1);
    let height = height.min(video_height - y).max(1);
    Some((x, y, width, height))
}

fn sanitize_crop_for_input(
    input: &str,
    crop: Option<(i32, i32, i32, i32)>,
) -> Result<Option<(i32, i32, i32, i32)>, String> {
    match crop {
        Some(crop) => Ok(clamp_crop_to_dimensions(
            Some(crop),
            probe_display_dimensions(input)?,
        )),
        None => Ok(None),
    }
}

#[derive(Clone, Copy)]
enum InputMediaKind {
    AudioVisual,
    Video,
}

#[derive(Default)]
struct ExpandedInputs {
    files: Vec<String>,
    skipped: usize,
}

fn is_video_extension(extension: &str) -> bool {
    matches!(
        extension,
        "3g2"
            | "3gp"
            | "asf"
            | "avi"
            | "flv"
            | "m2ts"
            | "m4v"
            | "mkv"
            | "mov"
            | "mp4"
            | "mpeg"
            | "mpg"
            | "mts"
            | "mxf"
            | "ogv"
            | "rm"
            | "rmvb"
            | "ts"
            | "vob"
            | "webm"
            | "wmv"
    )
}

fn is_audio_extension(extension: &str) -> bool {
    matches!(
        extension,
        "aac"
            | "ac3"
            | "aif"
            | "aiff"
            | "alac"
            | "amr"
            | "ape"
            | "caf"
            | "dts"
            | "eac3"
            | "flac"
            | "m4a"
            | "mka"
            | "mp2"
            | "mp3"
            | "ogg"
            | "opus"
            | "pcm"
            | "wav"
            | "wma"
    )
}

fn is_supported_input(path: &Path, kind: InputMediaKind) -> bool {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_lowercase();
    match kind {
        InputMediaKind::AudioVisual => {
            is_video_extension(&extension) || is_audio_extension(&extension)
        }
        InputMediaKind::Video => is_video_extension(&extension),
    }
}

fn ensure_video_input(input: &str) -> Result<(), String> {
    if is_supported_input(Path::new(input), InputMediaKind::Video) {
        Ok(())
    } else {
        Err(format!("当前功能不支持该素材类型: {input}"))
    }
}

/// 把目录展开为当前功能支持的媒体文件列表（recursive 控制是否递归）。
fn expand_inputs(paths: &[String], recursive: bool, kind: InputMediaKind) -> ExpandedInputs {
    let mut out: Vec<String> = Vec::new();
    let mut skipped = 0usize;
    for p in paths {
        let meta = std::fs::metadata(p);
        if let Ok(m) = meta {
            if m.is_dir() {
                collect_dir(p, recursive, kind, &mut out, &mut skipped);
            } else if is_supported_input(Path::new(p), kind) {
                out.push(p.clone());
            } else {
                skipped += 1;
            }
        } else if is_supported_input(Path::new(p), kind) {
            // 保留支持扩展名的失效路径，让后续错误仍能准确指出文件不存在。
            out.push(p.clone());
        } else {
            skipped += 1;
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|path| seen.insert(normalized_path_text(Path::new(path))));
    ExpandedInputs {
        files: out,
        skipped,
    }
}

fn collect_dir(
    dir: &str,
    recursive: bool,
    kind: InputMediaKind,
    out: &mut Vec<String>,
    skipped: &mut usize,
) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                if recursive {
                    collect_dir(&path.to_string_lossy(), recursive, kind, out, skipped);
                }
            } else if is_supported_input(&path, kind) {
                out.push(path.to_string_lossy().to_string());
            } else {
                *skipped += 1;
            }
        }
    }
}

/* ════════════ Alpha 工具命令（精确复刻） ════════════ */

fn still_image_format(image_format: &str) -> Result<(&'static str, &'static str), String> {
    match image_format.trim().to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Ok(("jpg", "mjpeg")),
        "png" => Ok(("png", "png")),
        "webp" => Ok(("webp", "libwebp")),
        "tif" | "tiff" => Ok(("tiff", "tiff")),
        "bmp" => Ok(("bmp", "bmp")),
        _ => Err("图片格式仅支持 JPEG、PNG、WebP、TIFF 和 BMP".into()),
    }
}

fn append_still_image_encoding_args(
    args: &mut Vec<String>,
    extension: &str,
    quality: i32,
    png_compression: i32,
) {
    let quality = quality.clamp(1, 100);
    match extension {
        "jpg" => {
            let qscale = 2 + ((100 - quality) * 29 / 99);
            args.extend(["-q:v".into(), qscale.to_string()]);
        }
        "webp" => args.extend(["-quality".into(), quality.to_string()]),
        "png" => args.extend([
            "-compression_level".into(),
            png_compression.clamp(0, 9).to_string(),
        ]),
        _ => {}
    }
}

fn screenshot_blocking(
    input: String,
    time_sec: f32,
    width: i32,
    height: i32,
    image_format: String,
    quality: i32,
    png_compression: i32,
    crop: Option<(i32, i32, i32, i32)>,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<String, String> {
    ensure_video_input(&input)?;
    if !time_sec.is_finite() || time_sec < 0.0 {
        return Err("截图时间必须是大于或等于 0 的有限数值".into());
    }
    if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        return Err("截图输出尺寸必须在 1 到 8192 像素之间".into());
    }
    let (extension, encoder) = still_image_format(&image_format)?;
    let suffix = format!("_screenshot_{time_sec:.2}s");
    let path = resolve_output_path(&input, output_options.as_ref(), &suffix, extension)?;
    let mut destination = MediaOutput::claim(path, output_options.as_ref())?;
    let output = destination.path.clone();
    let crop = sanitize_crop_for_input(&input, crop)?;
    let mut vf = Vec::new();
    if let Some((x, y, w, h)) = crop {
        if w > 0 && h > 0 {
            vf.push(format!("crop={w}:{h}:{x}:{y}"));
        }
    }
    vf.push(format!("scale={width}:{height}"));
    let mut args = vec![
        "-y".into(),
        "-ss".into(),
        time_sec.to_string(),
        "-i".into(),
        input.clone(),
        "-vframes".into(),
        "1".into(),
        "-vf".into(),
        vf.join(","),
        "-c:v".into(),
        encoder.into(),
    ];
    append_still_image_encoding_args(&mut args, extension, quality, png_compression);
    args.push(output.clone());
    emit_log(
        &window,
        &format!("截图: {} @ {:.3}s -> {}", input, time_sec, output.clone()),
    );
    run_with_progress(&args, 0.0, &window, "截图")?;
    destination.finish()?;
    emit_log(&window, &format!("输出位置: {output}"));
    Ok(output)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum GifCompression {
    Optimized,
    Compact,
    Aggressive,
}

impl GifCompression {
    fn parse(value: Option<&str>) -> Result<Self, String> {
        match value.unwrap_or("optimized") {
            "optimized" => Ok(Self::Optimized),
            "compact" => Ok(Self::Compact),
            "aggressive" => Ok(Self::Aggressive),
            // Keep presets created by the earlier FFmpeg-only implementation usable.
            "quality" => Ok(Self::Optimized),
            "smallest" => Ok(Self::Aggressive),
            value => Err(format!("不支持的 GIF 压缩方式: {value}")),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Optimized => "智能压缩",
            Self::Compact => "体积优先",
            Self::Aggressive => "极限压缩",
        }
    }

    fn gifski_quality(self) -> (u8, u8, u8) {
        match self {
            Self::Optimized => (70, 70, 70),
            Self::Compact => (60, 60, 60),
            Self::Aggressive => (50, 40, 50),
        }
    }
}

fn gif_palette_filter(video_filter: &str, fps: f32, compression: GifCompression) -> String {
    let (max_colors, stats_mode) = match compression {
        GifCompression::Optimized => (256, "full"),
        GifCompression::Compact => (192, "diff"),
        GifCompression::Aggressive => (128, "diff"),
    };
    format!(
        "{video_filter},fps={fps},palettegen=max_colors={max_colors}:reserve_transparent=1:stats_mode={stats_mode}"
    )
}

fn gif_render_filter(video_filter: &str, fps: f32, compression: GifCompression) -> String {
    let dither = match compression {
        GifCompression::Optimized => "sierra2_4a",
        GifCompression::Compact => "bayer:bayer_scale=3",
        GifCompression::Aggressive => "bayer:bayer_scale=5",
    };
    format!(
        "[0:v]{video_filter},fps={fps}[frames];[frames][1:v]paletteuse=dither={dither}:diff_mode=rectangle:alpha_threshold=128"
    )
}

struct GifskiProgress {
    window: tauri::Window,
    cancelled: Arc<AtomicBool>,
    frames_written: AtomicUsize,
    total_frames: usize,
    fps: f32,
}

impl gifski::progress::ProgressReporter for GifskiProgress {
    fn increase(&mut self) -> bool {
        let frame = self.frames_written.fetch_add(1, Ordering::Relaxed) + 1;
        let percent = (frame as f32 / self.total_frames.max(1) as f32 * 100.0).min(100.0);
        let _ = self.window.emit(
            "ffmpeg-progress",
            Progress {
                percent,
                file_percent: percent,
                file_index: 1,
                file_count: 1,
                fps: self.fps,
                detail: format!("Gifski 编码 | {frame}/{} 帧", self.total_frames),
                time_seconds: frame as f32 / self.fps,
                source_path: None,
            },
        );
        !self.cancelled.load(Ordering::Relaxed)
    }
}

fn export_gif_with_gifski(
    input: &str,
    output: &str,
    start: f32,
    duration: f32,
    fps: f32,
    width: i32,
    height: i32,
    video_filter: &str,
    compression: GifCompression,
    window: &tauri::Window,
) -> Result<(), String> {
    let key = window.label().to_string();
    let task_id = next_ffmpeg_task_id();
    let cancelled = Arc::new(AtomicBool::new(false));
    let active = Arc::new(Mutex::new(None));

    let (quality, lossy_quality, motion_quality) = compression.gifski_quality();
    let settings = gifski::Settings {
        width: None,
        height: None,
        quality,
        fast: false,
        repeat: gifski::Repeat::Infinite,
    };
    let (collector, mut writer) = gifski::new(settings).map_err(|error| error.to_string())?;
    #[allow(deprecated)]
    writer.set_lossy_quality(lossy_quality);
    #[allow(deprecated)]
    writer.set_motion_quality(motion_quality);

    let output_file =
        std::fs::File::create(output).map_err(|error| format!("无法创建 GIF 输出文件: {error}"))?;
    let total_frames = (duration * fps).ceil().max(1.0) as usize;
    let args = [
        "-nostdin".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-ss".to_string(),
        start.to_string(),
        "-t".to_string(),
        duration.to_string(),
        "-i".to_string(),
        input.to_string(),
        "-vf".to_string(),
        format!("{video_filter},fps={fps}"),
        "-an".to_string(),
        "-sn".to_string(),
        "-f".to_string(),
        "rawvideo".to_string(),
        "-pix_fmt".to_string(),
        "rgba".to_string(),
        "pipe:1".to_string(),
    ];
    MediaBatch::check(&key)?;
    let mut command = media_command("ffmpeg");
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("无法启动 ffmpeg 解码器: {error}"))?;
    let (stdout, stderr) = match (child.stdout.take(), child.stderr.take()) {
        (Some(stdout), Some(stderr)) => (stdout, stderr),
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("无法读取 ffmpeg 管道".into());
        }
    };
    *active.lock().map_err(|error| error.to_string())? = Some(child);
    if let Err(error) = register_active_ffmpeg(&key, task_id, active.clone()) {
        if let Some(mut child) = active
            .lock()
            .map_err(|lock_error| lock_error.to_string())?
            .take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        return Err(error);
    }
    gif_cancel_flags()
        .lock()
        .map_err(|error| error.to_string())?
        .insert(key.clone(), cancelled.clone());

    let writer_window = window.clone();
    if MediaBatch::check(&key).is_err() {
        cancelled.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = active.lock() {
            if let Some(child) = guard.as_mut() {
                let _ = child.kill();
            }
        }
    }
    let writer_cancelled = cancelled.clone();
    let writer_thread = match thread::Builder::new()
        .name("gifski-writer".into())
        .spawn(move || {
            let mut progress = GifskiProgress {
                window: writer_window,
                cancelled: writer_cancelled,
                frames_written: AtomicUsize::new(0),
                total_frames,
                fps,
            };
            writer
                .write(output_file, &mut progress)
                .map_err(|error| error.to_string())
        }) {
        Ok(thread) => thread,
        Err(error) => {
            if let Some(mut child) = active.lock().map_err(|error| error.to_string())?.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            remove_active_ffmpeg(&key, task_id)?;
            gif_cancel_flags()
                .lock()
                .map_err(|error| error.to_string())?
                .remove(&key);
            return Err(format!("无法启动 Gifski 编码线程: {error}"));
        }
    };

    let stderr_thread = thread::spawn(move || {
        BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
            .last()
            .unwrap_or_default()
    });
    let frame_size = width as usize * height as usize * 4;
    let mut reader = BufReader::new(stdout);
    let mut frame_index = 0usize;
    let mut collect_error = None;
    loop {
        let mut bytes = vec![0_u8; frame_size];
        match reader.read_exact(&mut bytes) {
            Ok(()) => {
                let pixels = bytes
                    .chunks_exact(4)
                    .map(|pixel| {
                        gifski::collector::RGBA8::new(pixel[0], pixel[1], pixel[2], pixel[3])
                    })
                    .collect();
                let frame = gifski::collector::ImgVec::new(pixels, width as usize, height as usize);
                if let Err(error) =
                    collector.add_frame_rgba(frame_index, frame, frame_index as f64 / fps as f64)
                {
                    collect_error = Some(error.to_string());
                    if let Some(process) = active
                        .lock()
                        .map_err(|lock_error| lock_error.to_string())?
                        .as_mut()
                    {
                        let _ = process.kill();
                    }
                    break;
                }
                frame_index += 1;
            }
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => {
                collect_error = Some(format!("读取 ffmpeg 帧失败: {error}"));
                if let Some(process) = active
                    .lock()
                    .map_err(|lock_error| lock_error.to_string())?
                    .as_mut()
                {
                    let _ = process.kill();
                }
                break;
            }
        }
    }
    drop(collector);

    let status = active
        .lock()
        .map_err(|error| error.to_string())?
        .take()
        .ok_or("GIF 任务已取消")?
        .wait()
        .map_err(|error| error.to_string());
    let stderr_last = stderr_thread.join().unwrap_or_default();
    let writer_join = writer_thread.join();
    remove_active_ffmpeg(&key, task_id)?;
    gif_cancel_flags()
        .lock()
        .map_err(|error| error.to_string())?
        .remove(&key);
    let writer_result = writer_join.map_err(|_| "Gifski 编码线程异常退出".to_string())?;

    if cancelled.load(Ordering::Relaxed) {
        return Err("任务已取消".into());
    }
    if let Some(error) = collect_error {
        return Err(format!("Gifski 接收帧失败: {error}"));
    }
    if !status?.success() {
        return Err(format!("ffmpeg 解码失败: {stderr_last}"));
    }
    if frame_index == 0 {
        return Err("没有解码到可用于 GIF 的视频帧".into());
    }
    writer_result.map_err(|error| format!("Gifski 编码失败: {error}"))
}

fn unique_gif_palette_path() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "shadowencoder-gif-palette-{}-{stamp}.png",
        std::process::id()
    ))
}

fn export_gif_blocking(
    input: String,
    start: f32,
    duration: f32,
    fps: f32,
    width: i32,
    height: i32,
    compression: GifCompression,
    crop: Option<(i32, i32, i32, i32)>,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<String, String> {
    ensure_video_input(&input)?;
    if !start.is_finite() || start < 0.0 {
        return Err("GIF 起始时间必须是大于或等于 0 的有限数值".into());
    }
    if !duration.is_finite() || duration <= 0.0 {
        return Err("GIF 时长必须是大于 0 的有限数值".into());
    }
    if !fps.is_finite() || !(1.0..=60.0).contains(&fps) {
        return Err("GIF 帧率必须在 1 到 60 之间".into());
    }
    if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        return Err("GIF 输出尺寸必须在 1 到 8192 像素之间".into());
    }
    let path = resolve_output_path(&input, output_options.as_ref(), "", "gif")?;
    let mut destination = MediaOutput::claim(path, output_options.as_ref())?;
    let output = destination.path.clone();
    let crop = sanitize_crop_for_input(&input, crop)?;
    let mut vf = Vec::new();
    if let Some((x, y, w, h)) = crop {
        if w > 0 && h > 0 {
            vf.push(format!("crop={w}:{h}:{x}:{y}"));
        }
    }
    vf.push(format!("scale={width}:{height}:flags=lanczos"));
    vf.push("format=rgba".into());
    let vf_s = vf.join(",");
    emit_log(
        &window,
        &format!(
            "导出 GIF (Gifski · {})：{} -> {}",
            compression.label(),
            input,
            output
        ),
    );
    let gifski_result = export_gif_with_gifski(
        &input,
        &output,
        start,
        duration,
        fps,
        width,
        height,
        &vf_s,
        compression,
        &window,
    );
    if gifski_result.is_ok() {
        destination.finish()?;
        emit_log(&window, &format!("输出位置: {output}"));
        return Ok(output);
    }
    let gifski_error = gifski_result.unwrap_err();
    if gifski_error == "任务已取消" || gifski_error == "GIF 任务已取消" {
        return Err(gifski_error);
    }
    emit_log(
        &window,
        &format!("[WARN] {gifski_error}，改用 FFmpeg 兼容模式"),
    );

    let palette = unique_gif_palette_path();
    let p = palette.to_string_lossy().to_string();
    let a1 = vec![
        "-y".into(),
        "-ss".into(),
        start.to_string(),
        "-t".into(),
        duration.to_string(),
        "-i".into(),
        input.clone(),
        "-vf".into(),
        gif_palette_filter(&vf_s, fps, compression),
        "-frames:v".into(),
        "1".into(),
        p.clone(),
    ];
    let a2 = vec![
        "-y".into(),
        "-ss".into(),
        start.to_string(),
        "-t".into(),
        duration.to_string(),
        "-i".into(),
        input.clone(),
        "-i".into(),
        p.clone(),
        "-filter_complex".into(),
        gif_render_filter(&vf_s, fps, compression),
        "-loop".into(),
        "0".into(),
        output.clone(),
    ];
    let result = (|| {
        run_with_progress(&a1, duration, &window, "GIF 调色板")?;
        run_with_progress(&a2, duration, &window, "导出 GIF")
    })();
    let _ = std::fs::remove_file(&p);
    result.map_err(|fallback_error| {
        format!("Gifski 失败: {gifski_error}; FFmpeg 回退也失败: {fallback_error}")
    })?;
    destination.finish()?;
    emit_log(&window, &format!("输出位置: {output}"));
    Ok(output)
}

fn export_webp_blocking(
    input: String,
    start: f32,
    duration: f32,
    fps: f32,
    width: i32,
    height: i32,
    quality: i32,
    crop: Option<(i32, i32, i32, i32)>,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<String, String> {
    ensure_video_input(&input)?;
    let path = resolve_output_path(&input, output_options.as_ref(), "", "webp")?;
    let mut destination = MediaOutput::claim(path, output_options.as_ref())?;
    let output = destination.path.clone();
    let dur = probe_duration(&input);
    let crop = sanitize_crop_for_input(&input, crop)?;
    let mut vf = Vec::new();
    if let Some((x, y, w, h)) = crop {
        if w > 0 && h > 0 {
            vf.push(format!("crop={w}:{h}:{x}:{y}"));
        }
    }
    vf.push(format!("scale={width}:{height}:flags=lanczos"));
    let args = vec![
        "-y".into(),
        "-ss".into(),
        start.to_string(),
        "-i".into(),
        input.clone(),
        "-t".into(),
        duration.to_string(),
        "-vf".into(),
        vf.join(","),
        "-c:v".into(),
        "libwebp".into(),
        "-quality".into(),
        quality.to_string(),
        "-preset".into(),
        "default".into(),
        "-an".into(),
        "-r".into(),
        fps.to_string(),
        "-fps_mode".into(),
        "cfr".into(),
        output.clone(),
    ];
    emit_log(&window, &format!("导出 WebP: {} -> {}", input, output));
    run_with_progress(&args, dur, &window, "导出 WebP")?;
    destination.finish()?;
    emit_log(&window, &format!("输出位置: {output}"));
    Ok(output)
}

fn export_image_sequence_blocking(
    input: String,
    start: f32,
    duration: f32,
    fps: f32,
    width: i32,
    height: i32,
    image_format: String,
    quality: i32,
    png_compression: i32,
    crop: Option<(i32, i32, i32, i32)>,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<String, String> {
    ensure_video_input(&input)?;
    if !start.is_finite() || start < 0.0 {
        return Err("序列帧起始时间必须是大于或等于 0 的有限数值".into());
    }
    if !duration.is_finite() || duration <= 0.0 {
        return Err("序列帧时长必须是大于 0 的有限数值".into());
    }
    if !fps.is_finite() || !(0.1..=120.0).contains(&fps) {
        return Err("序列帧帧率必须在 0.1 到 120 之间".into());
    }
    if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        return Err("序列帧输出尺寸必须在 1 到 8192 像素之间".into());
    }
    let (extension, encoder) = still_image_format(&image_format)
        .map_err(|_| "序列帧图片格式仅支持 JPEG、PNG、WebP、TIFF 和 BMP".to_string())?;
    let marker = resolve_output_path(&input, output_options.as_ref(), "_frames", extension)?;
    // 序列帧始终按素材落到独立目录；同名素材或重复导出自动追加序号。
    let _marker = OutputPathReservation::for_unique_output(
        &marker, output_options.as_ref().is_some_and(|o| o.unique_name),
    );
    let directory_base = marker.with_extension("");
    let output_directory = loop {
        let candidate = unique_output_directory(directory_base.clone())?;
        match std::fs::create_dir(&candidate) {
            Ok(()) => break candidate,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "无法创建序列帧输出目录 {}: {error}",
                    candidate.display()
                ))
            }
        }
    };
    let crop = sanitize_crop_for_input(&input, crop)?;
    let mut filters = Vec::new();
    if let Some((x, y, crop_width, crop_height)) = crop {
        filters.push(format!("crop={crop_width}:{crop_height}:{x}:{y}"));
    }
    filters.push(format!("scale={width}:{height}:flags=lanczos"));
    filters.push(format!("fps={fps}"));
    let output_pattern = output_directory.join(format!("frame_%06d.{extension}"));
    let mut args = vec![
        "-y".into(),
        "-ss".into(),
        start.to_string(),
        "-i".into(),
        input.clone(),
        "-t".into(),
        duration.to_string(),
        "-vf".into(),
        filters.join(","),
        "-an".into(),
        "-c:v".into(),
        encoder.into(),
    ];
    append_still_image_encoding_args(&mut args, extension, quality, png_compression);
    args.extend([
        "-start_number".into(),
        "1".into(),
        output_pattern.to_string_lossy().to_string(),
    ]);
    emit_log(
        &window,
        &format!("导出序列帧: {} -> {}", input, output_directory.display()),
    );
    run_with_progress(&args, duration, &window, "导出序列帧")?;
    let output = output_directory.to_string_lossy().to_string();
    emit_log(&window, &format!("输出位置: {output}"));
    Ok(output)
}

fn normalized_segment_profile(codec: &str, profile: &str) -> String {
    if !matches!(codec, "prores" | "prores_ks") {
        return profile.to_string();
    }
    match profile.to_ascii_lowercase().as_str() {
        "422proxy" | "proxy" => "proxy",
        "422lt" | "lt" => "lt",
        "422" | "standard" => "standard",
        "422hq" | "hq" => "hq",
        "4444" => "4444",
        "4444xq" => "4444xq",
        _ => profile,
    }
    .to_string()
}

fn segment_video_args(
    out_format: &str,
    video_codec: &str,
    video_profile: &str,
    pixel_format: &str,
    crf: i32,
    video_bitrate: i32,
) -> Vec<String> {
    let fallback = video_codec.is_empty() || video_codec == "copy";
    let codec = if fallback {
        if out_format.eq_ignore_ascii_case("mov") {
            "prores_ks"
        } else {
            "libx264"
        }
    } else if video_codec == "prores" {
        "prores_ks"
    } else {
        video_codec
    };
    let mut args = vec!["-c:v".into(), codec.into()];
    let profile = if fallback && codec == "prores_ks" {
        "4444".to_string()
    } else if fallback && codec == "libx264" {
        "main".to_string()
    } else {
        normalized_segment_profile(codec, video_profile)
    };
    if !profile.is_empty() {
        args.extend(["-profile:v".into(), profile]);
    }
    let pix_fmt = if !pixel_format.is_empty() {
        pixel_format
    } else if codec == "prores_ks" && fallback {
        "yuva444p10le"
    } else if codec == "libx264" {
        "yuv420p"
    } else {
        ""
    };
    if !pix_fmt.is_empty() {
        args.extend(["-pix_fmt".into(), pix_fmt.into()]);
    }
    if matches!(
        codec,
        "libx264" | "libx265" | "libvpx" | "libvpx-vp9" | "libaom-av1"
    ) && crf > 0
    {
        args.extend(["-crf".into(), crf.to_string()]);
    } else if video_bitrate > 0 {
        args.extend(["-b:v".into(), format!("{}k", video_bitrate)]);
    }
    args
}

fn segment_audio_args(out_format: &str, audio_codec: &str, audio_bitrate: i32) -> Vec<String> {
    let codec = if audio_codec.is_empty() {
        match out_format.to_ascii_lowercase().as_str() {
            "mp4" | "m4v" | "3gp" | "flv" => "aac",
            "webm" => "libopus",
            _ => "copy",
        }
    } else {
        audio_codec
    };
    let mut args = vec!["-c:a".into(), codec.into()];
    let supports_bitrate = matches!(
        codec,
        "aac" | "libopus" | "mp3" | "libmp3lame" | "ac3" | "eac3" | "libvorbis"
    );
    if supports_bitrate && audio_bitrate > 0 {
        args.extend(["-b:a".into(), format!("{}k", audio_bitrate)]);
    } else if matches!(codec, "aac" | "libopus") {
        args.extend(["-b:a".into(), "192k".into()]);
    }
    args
}

fn export_segment_blocking(
    input: String,
    start: f32,
    duration: f32,
    fps: f32,
    width: i32,
    height: i32,
    out_format: String,
    crop: Option<(i32, i32, i32, i32)>,
    video_codec: String,
    video_profile: String,
    pixel_format: String,
    crf: i32,
    video_bitrate: i32,
    audio_codec: String,
    audio_bitrate: i32,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<String, String> {
    ensure_video_input(&input)?;
    let path = resolve_output_path(&input, output_options.as_ref(), "_clip", &out_format)?;
    let mut destination = MediaOutput::claim(path, output_options.as_ref())?;
    let output = destination.path.clone();
    let dur = probe_duration(&input);
    let crop = sanitize_crop_for_input(&input, crop)?;
    let mut vf = Vec::new();
    if let Some((x, y, w, h)) = crop {
        if w > 0 && h > 0 {
            vf.push(format!("crop={w}:{h}:{x}:{y}"));
        }
    }
    if width > 0 && height > 0 {
        vf.push(format!("scale={width}:{height}"));
    }
    let mut args = vec![
        "-y".into(),
        "-ss".into(),
        start.to_string(),
        "-i".into(),
        input.clone(),
        "-t".into(),
        duration.to_string(),
    ];
    if !vf.is_empty() {
        args.push("-vf".into());
        args.push(vf.join(","));
    }
    args.extend(segment_video_args(
        &out_format,
        &video_codec,
        &video_profile,
        &pixel_format,
        crf,
        video_bitrate,
    ));
    args.extend(segment_audio_args(&out_format, &audio_codec, audio_bitrate));
    if fps > 0.0 {
        args.push("-r".into());
        args.push(fps.to_string());
    }
    args.push(output.clone());
    emit_log(&window, &format!("截取片段: {} -> {}", input, output));
    run_with_progress(&args, dur, &window, "截取片段")?;
    destination.finish()?;
    emit_log(&window, &format!("输出位置: {output}"));
    Ok(output)
}

/* ════════════ 原 ShadowEncoder 命令（功能等价版） ════════════ */

fn cleanup_passlog(prefix: &Path) {
    let Some(directory) = prefix.parent() else {
        return;
    };
    let Some(prefix_name) = prefix.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(prefix_name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn build_scale_filter(
    scale_mode: &str,
    scale_edge: i32,
    scale_w: i32,
    scale_h: i32,
    keep_res: bool,
) -> Option<String> {
    let mode = if scale_mode.is_empty() {
        if keep_res {
            "original"
        } else if scale_w > 0 && scale_h > 0 {
            "dimensions"
        } else {
            "original"
        }
    } else {
        scale_mode
    };
    match mode {
        "dimensions" if scale_w > 0 && scale_h > 0 => Some(format!("scale={scale_w}:{scale_h}")),
        "longEdge" if scale_edge > 0 => Some(format!(
            "scale=if(gte(iw\\,ih)\\,{scale_edge}\\,-2):if(gte(iw\\,ih)\\,-2\\,{scale_edge})"
        )),
        "shortEdge" if scale_edge > 0 => Some(format!(
            "scale=if(lte(iw\\,ih)\\,{scale_edge}\\,-2):if(lte(iw\\,ih)\\,-2\\,{scale_edge})"
        )),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn append_audio_args(
    args: &mut Vec<String>,
    audio_codec: &str,
    audio_profile: &str,
    audio_bitrate: i32,
    audio_sample_rate: i32,
    audio_channels: i32,
    loudnorm: bool,
) {
    args.push("-c:a".into());
    if audio_codec.is_empty() || audio_codec == "copy" {
        args.push("copy".into());
        return;
    }

    args.push(audio_codec.to_string());
    if audio_bitrate > 0 {
        args.extend(["-b:a".into(), format!("{audio_bitrate}k")]);
    }
    if audio_sample_rate > 0 {
        args.extend(["-ar".into(), audio_sample_rate.to_string()]);
    }
    if audio_channels > 0 {
        args.extend(["-ac".into(), audio_channels.to_string()]);
    }
    if audio_codec == "aac" && !audio_profile.is_empty() && audio_profile != "lc" {
        let profile = match audio_profile {
            "he" | "he-aac" => "aac_he",
            "he_v2" | "hev2-aac" => "aac_he_v2",
            _ => "aac_low",
        };
        args.extend(["-profile:a".into(), profile.into()]);
    }
    if loudnorm {
        args.extend(["-af".into(), "loudnorm=I=-9:TP=0:LRA=7".into()]);
    }
}

fn append_video_rate_control(
    args: &mut Vec<String>,
    codec: &str,
    rate_mode: &str,
    crf: i32,
    effective_bitrate: i32,
    maxrate: i32,
    bufsize: i32,
) {
    let bitrate_mode = matches!(rate_mode, "bitrate" | "filesize");
    let quality_mode = matches!(rate_mode, "" | "crf" | "capped");
    match codec {
        "libx264" | "libx265" | "libvpx" | "libvpx-vp9" | "libsvtav1" | "libaom-av1" => {
            if bitrate_mode {
                args.extend(["-b:v".into(), format!("{}k", effective_bitrate.max(1))]);
            } else if quality_mode {
                args.extend(["-crf".into(), crf.to_string()]);
                if matches!(codec, "libvpx" | "libvpx-vp9") {
                    args.extend(["-b:v".into(), "0".into()]);
                }
            }
        }
        "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" => {
            if bitrate_mode {
                args.extend(["-b:v".into(), format!("{}k", effective_bitrate.max(1))]);
            } else if quality_mode {
                args.extend(["-cq".into(), crf.to_string(), "-b:v".into(), "0".into()]);
            }
        }
        "h264_qsv" | "hevc_qsv" | "av1_qsv" => {
            if bitrate_mode {
                args.extend(["-b:v".into(), format!("{}k", effective_bitrate.max(1))]);
            } else if quality_mode {
                args.extend(["-global_quality".into(), crf.to_string()]);
            }
        }
        "h264_amf" | "hevc_amf" | "av1_amf" => {
            if bitrate_mode {
                args.extend(["-b:v".into(), format!("{}k", effective_bitrate.max(1))]);
            } else if quality_mode {
                args.extend([
                    "-qp_i".into(),
                    crf.to_string(),
                    "-qp_p".into(),
                    crf.to_string(),
                ]);
            }
        }
        "mpeg4" | "mpeg2video" => {
            args.extend(["-b:v".into(), format!("{}k", effective_bitrate.max(1))]);
        }
        // These codecs derive bitrate from their profile or are lossless.
        "prores" | "dnxhd" | "ffv1" => {}
        _ => {
            if bitrate_mode {
                args.extend(["-b:v".into(), format!("{}k", effective_bitrate.max(1))]);
            }
        }
    }
    if rate_mode == "capped" {
        if maxrate > 0 {
            args.extend(["-maxrate".into(), format!("{}k", maxrate)]);
        }
        if bufsize > 0 {
            args.extend(["-bufsize".into(), format!("{}k", bufsize)]);
        }
    }
}

fn append_video_profile(args: &mut Vec<String>, codec: &str, profile: &str) {
    if profile.is_empty() {
        return;
    }
    let mapped = match codec {
        "prores" => match profile {
            "proxy" => "0",
            "lt" => "1",
            "422" => "2",
            "422hq" => "3",
            "4444" => "4",
            "4444xq" => "5",
            _ => return,
        },
        "libx264" | "libx265" | "dnxhd" => profile,
        _ => return,
    };
    args.extend(["-profile:v".into(), mapped.into()]);
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TranscodeItemResult {
    source_path: String,
    status: String,
    output_path: Option<String>,
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TranscodeBatchResult {
    items: Vec<TranscodeItemResult>,
    output_paths: Vec<String>,
    completed: usize,
    failed: usize,
    canceled: bool,
}

fn transcode_blocking(
    paths: Vec<String>,
    video_codec: String,
    video_profile: String,
    crf: i32,
    speed_preset: String,
    tune: String,
    style: i32,
    video_level: String,
    pixel_format: String,
    container: String,
    scale_mode: String,
    scale_edge: i32,
    scale_w: i32,
    scale_h: i32,
    fps: f32,
    video_bitrate: i32,
    maxrate: i32,
    bufsize: i32,
    audio_codec: String,
    audio_profile: String,
    audio_bitrate: i32,
    audio_sample_rate: i32,
    audio_channels: i32,
    unsharp: f64,
    denoise: f64,
    deblock: f64,
    loudnorm: bool,
    audio_only: bool,
    no_audio: bool,
    keep_res: bool,
    rate_mode: String,
    target_file_size_mb: f64,
    two_pass: bool,
    output_options: Option<OutputOptions>,
    cancelled: Arc<AtomicBool>,
    preprocessing: Option<workflow_script::ScriptPlan>,
    window: tauri::Window,
) -> Result<TranscodeBatchResult, String> {
    if let Some(plan) = &preprocessing {
        if audio_only || video_codec == "copy" {
            return Err("自定义预处理必须连接视频编码预设，不能使用仅音频或视频流复制".into());
        }
        workflow_script::input_args(&paths, plan, "", false)?;
    }
    let input_kind = if audio_only {
        InputMediaKind::AudioVisual
    } else {
        InputMediaKind::Video
    };
    let expanded = expand_inputs(&paths, false, input_kind);
    if expanded.skipped > 0 {
        emit_log(
            &window,
            &format!("[SKIP] 已跳过 {} 个不支持的文件", expanded.skipped),
        );
    }
    let files = if preprocessing.is_some() {
        vec![paths[0].clone()]
    } else {
        expanded.files
    };
    emit_log(&window, &format!("开始转码，共 {} 个文件", files.len()));

    let vc = video_codec.as_str();
    let encoder = if vc == "prores" { "prores_ks" } else { vc };
    // Only x264/x265 expose the speed and tune controls used by this form.
    let supports_speed_tune = matches!(vc, "libx264" | "libx265");
    let supports_level = matches!(
        vc,
        "libx264"
            | "libx265"
            | "h264_nvenc"
            | "hevc_nvenc"
            | "h264_amf"
            | "hevc_amf"
            | "h264_qsv"
            | "hevc_qsv"
    );

    // -tune：显式 tune 优先；否则用 style（原“风格”语义）兜底
    let tune_value: Option<String> = if supports_speed_tune && !tune.is_empty() && tune != "none" {
        Some(tune.clone())
    } else {
        match style {
            1 => Some("film".to_string()),
            2 => Some("animation".to_string()),
            _ => None,
        }
    };

    let ext = if container.is_empty() {
        "mp4"
    } else {
        container.as_str()
    };
    let mut outputs = Vec::new();
    let mut items = Vec::with_capacity(files.len());
    let mut failed = 0usize;
    let mut batch_cancelled = false;

    'files: for (file_index, p) in files.iter().enumerate() {
        if cancelled.load(Ordering::Relaxed) {
            batch_cancelled = true;
            break;
        }
        emit_file_log(
            &window,
            "file_start",
            file_index + 1,
            files.len(),
            p,
            "normal",
            "正在读取媒体信息",
        );
        let context = ProgressContext {
            file_index,
            file_count: files.len(),
            ..ProgressContext::single()
        };
        emit_progress_value(&window, "正在读取媒体信息", Some(p), context, 0.0, 0.0, 0.0);
        let duration = match &preprocessing {
            Some(plan) => Ok(plan.duration),
            None => probe_duration_until(p, &cancelled),
        };
        if cancelled.load(Ordering::Relaxed) {
            batch_cancelled = true;
            break;
        }
        let prepared = duration.and_then(|dur| {
            emit_progress_value(&window, "正在准备输出文件", Some(p), context, 0.0, 0.0, 0.0);
            let path = resolve_output_path(p, output_options.as_ref(), "", ext)?;
            Ok((dur, MediaOutput::claim(path, output_options.as_ref())?))
        });
        let (dur, mut destination) = match prepared {
            Ok(value) => value,
            Err(error) => {
                failed += 1;
                emit_file_log(
                    &window,
                    "file_end",
                    file_index + 1,
                    files.len(),
                    p,
                    "fail",
                    &error,
                );
                items.push(TranscodeItemResult {
                    source_path: p.clone(),
                    status: "failed".into(),
                    output_path: None,
                    error: Some(error),
                });
                continue;
            }
        };
        let out = destination.path.clone();

        // ── 仅音频：显式移除视频轨，不再误用视频流复制 ──
        if audio_only {
            let mut c = vec!["-y".into(), "-i".into(), p.clone(), "-vn".into()];
            append_audio_args(
                &mut c,
                &audio_codec,
                &audio_profile,
                audio_bitrate,
                audio_sample_rate,
                audio_channels,
                loudnorm,
            );
            c.push(out.clone());
            emit_log(&window, &format!("仅输出音频: {}", p));
            if let Err(error) = run_with_progress_source(
                &c,
                dur,
                &window,
                "提取音频",
                Some(p),
                ProgressContext {
                    file_index,
                    file_count: files.len(),
                    phase_index: 0,
                    phase_count: 1,
                },
            ).and_then(|_| destination.finish()) {
                if cancelled.load(Ordering::Relaxed) {
                    batch_cancelled = true;
                    break 'files;
                }
                failed += 1;
                emit_file_log(
                    &window,
                    "file_end",
                    file_index + 1,
                    files.len(),
                    p,
                    "fail",
                    &error,
                );
                items.push(TranscodeItemResult {
                    source_path: p.clone(),
                    status: "failed".into(),
                    output_path: None,
                    error: Some(error),
                });
                continue;
            }
            emit_log(&window, &format!("输出位置: {out}"));
            outputs.push(out.clone());
            items.push(TranscodeItemResult {
                source_path: p.clone(),
                status: "completed".into(),
                output_path: Some(out),
                error: None,
            });
            emit_file_log(
                &window,
                "file_end",
                file_index + 1,
                files.len(),
                p,
                "pass",
                "处理完成",
            );
            continue;
        }

        // ── 视频流复制：只处理封装与音频轨 ──
        if vc == "copy" {
            let mut c = vec![
                "-y".into(),
                "-i".into(),
                p.clone(),
                "-c:v".into(),
                "copy".into(),
            ];
            if no_audio {
                c.push("-an".into());
            } else {
                append_audio_args(
                    &mut c,
                    &audio_codec,
                    &audio_profile,
                    audio_bitrate,
                    audio_sample_rate,
                    audio_channels,
                    loudnorm,
                );
            }
            c.push(out.clone());
            emit_log(&window, &format!("视频流复制，处理封装/音频: {}", p));
            if let Err(error) = run_with_progress_source(
                &c,
                dur,
                &window,
                "封装处理",
                Some(p),
                ProgressContext {
                    file_index,
                    file_count: files.len(),
                    phase_index: 0,
                    phase_count: 1,
                },
            ).and_then(|_| destination.finish()) {
                if cancelled.load(Ordering::Relaxed) {
                    batch_cancelled = true;
                    break 'files;
                }
                failed += 1;
                emit_file_log(
                    &window,
                    "file_end",
                    file_index + 1,
                    files.len(),
                    p,
                    "fail",
                    &error,
                );
                items.push(TranscodeItemResult {
                    source_path: p.clone(),
                    status: "failed".into(),
                    output_path: None,
                    error: Some(error),
                });
                continue;
            }
            emit_log(&window, &format!("输出位置: {out}"));
            outputs.push(out.clone());
            items.push(TranscodeItemResult {
                source_path: p.clone(),
                status: "completed".into(),
                output_path: Some(out),
                error: None,
            });
            emit_file_log(
                &window,
                "file_end",
                file_index + 1,
                files.len(),
                p,
                "pass",
                "处理完成",
            );
            continue;
        }

        // ── 视频质量参数（CRF / 固定码率 / 按目标文件体积）──
        // 码控模式：filesize > bitrate > crf（兼容旧调用：rate_mode 为空时按 video_bitrate>0 判）
        let is_filesize = rate_mode == "filesize" && target_file_size_mb > 0.0;
        let is_bitrate = rate_mode == "bitrate" || (rate_mode.is_empty() && video_bitrate > 0);
        let is_capped = rate_mode == "capped";
        // 按目标文件体积计算码率（每文件不同，需用 ffprobe 取时长）
        let eff_bitrate = if is_filesize {
            let target_bits = target_file_size_mb * 8_388_608.0; // MB → bits (1024*1024*8)
            if dur > 0.0 {
                let abr = if !no_audio
                    && audio_bitrate > 0
                    && !audio_codec.is_empty()
                    && audio_codec != "copy"
                {
                    audio_bitrate as f64
                } else {
                    0.0
                };
                let vbr = (target_bits / 1000.0 - abr * dur as f64) / dur as f64;
                (vbr.max(0.0).round() as i32).max(1)
            } else {
                video_bitrate
            }
        } else if is_bitrate {
            video_bitrate
        } else {
            0
        };
        let mut quality: Vec<String> = vec!["-c:v".into(), encoder.to_string()];
        append_video_profile(&mut quality, vc, &video_profile);
        if supports_level && !video_level.is_empty() {
            quality.push("-level:v".into());
            quality.push(video_level.clone());
        }
        if supports_speed_tune && !speed_preset.is_empty() {
            quality.push("-preset".into());
            quality.push(speed_preset.clone());
        }
        if let Some(t) = &tune_value {
            quality.push("-tune".into());
            quality.push(t.clone());
        }
        if !pixel_format.is_empty() {
            quality.push("-pix_fmt".into());
            quality.push(pixel_format.clone());
        }
        let effective_rate_mode = if is_filesize {
            "filesize"
        } else if is_bitrate {
            "bitrate"
        } else if is_capped {
            "capped"
        } else {
            "crf"
        };
        let default_bitrate = if matches!(vc, "mpeg4" | "mpeg2video") {
            eff_bitrate.max(2000)
        } else {
            eff_bitrate
        };
        append_video_rate_control(
            &mut quality,
            vc,
            effective_rate_mode,
            crf,
            default_bitrate,
            maxrate,
            bufsize,
        );

        // ── 视频滤镜链 ──
        let mut vf: Vec<String> = Vec::new();
        if let Some(scale) = build_scale_filter(&scale_mode, scale_edge, scale_w, scale_h, keep_res)
        {
            vf.push(scale);
        }
        if fps > 0.0 {
            vf.push(format!("fps={}", fps));
        }
        if unsharp > 0.0 {
            vf.push(format!("unsharp=5:5:{unsharp:.2}:5:5:0"));
        }
        if denoise > 0.0 {
            vf.push(format!("hqdn3d={denoise:.2}:{:.2}", denoise * 0.75));
        }
        if deblock > 0.0 {
            vf.push(format!(
                "deblock=filter=strong:block=8:alpha={deblock:.2}:beta={deblock:.2}:gamma={:.2}:delta={:.2}",
                deblock * 0.5,
                deblock * 0.5,
            ));
        }
        let vf_str = if vf.is_empty() {
            String::new()
        } else {
            vf.join(",")
        };

        // ── 音频参数 ──
        let mut output_args = if let Some(plan) = &preprocessing {
            workflow_script::input_args(&paths, plan, &vf_str, !no_audio)?
        } else { vec!["-y".into(), "-i".into(), p.clone()] };
        #[cfg(target_os = "macos")]
        let quality_start = output_args.len();
        output_args.extend(quality.iter().cloned());
        if preprocessing.is_none() && !vf_str.is_empty() {
            output_args.push("-vf".into());
            output_args.push(vf_str.clone());
        }
        if no_audio {
            output_args.push("-an".into());
        } else {
            append_audio_args(
                &mut output_args,
                &audio_codec,
                &audio_profile,
                audio_bitrate,
                audio_sample_rate,
                audio_channels,
                loudnorm,
            );
        }
        // The extension identifies the container, but is not a muxer name (mkv, ts, wmv).
        emit_log(&window, &format!("转码: {}", p));
        let use_two_pass = two_pass
            && (is_bitrate || is_filesize)
            && matches!(vc, "libx264" | "libx265" | "libvpx" | "libvpx-vp9");
        if use_two_pass {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let passlog = std::env::temp_dir().join(format!(
                "shadowencoder-pass-{}-{stamp}-{file_index}",
                std::process::id()
            ));
            let passlog_arg = passlog.to_string_lossy().to_string();
            let mut first_pass = if let Some(plan) = &preprocessing {
                workflow_script::input_args(&paths, plan, &vf_str, false)?
            } else {
                vec!["-y".into(), "-i".into(), p.clone()]
            };
            first_pass.extend(quality.iter().cloned());
            if preprocessing.is_none() && !vf_str.is_empty() {
                first_pass.extend(["-vf".into(), vf_str.clone()]);
            }
            first_pass.extend([
                "-an".into(),
                "-pass".into(),
                "1".into(),
                "-passlogfile".into(),
                passlog_arg.clone(),
                "-f".into(),
                "null".into(),
                null_device().into(),
            ]);
            output_args.extend([
                "-pass".into(),
                "2".into(),
                "-passlogfile".into(),
                passlog_arg,
                out.clone(),
            ]);
            let result = (|| {
                run_with_progress_source(
                    &first_pass,
                    dur,
                    &window,
                    "转码 Pass1",
                    Some(p),
                    ProgressContext {
                        file_index,
                        file_count: files.len(),
                        phase_index: 0,
                        phase_count: 2,
                    },
                )?;
                run_with_progress_source(
                    &output_args,
                    dur,
                    &window,
                    "转码 Pass2",
                    Some(p),
                    ProgressContext {
                        file_index,
                        file_count: files.len(),
                        phase_index: 1,
                        phase_count: 2,
                    },
                )
            })();
            cleanup_passlog(&passlog);
            let result = result.and_then(|_| destination.finish());
            if let Err(error) = result {
                if cancelled.load(Ordering::Relaxed) {
                    batch_cancelled = true;
                    break 'files;
                }
                failed += 1;
                emit_file_log(
                    &window,
                    "file_end",
                    file_index + 1,
                    files.len(),
                    p,
                    "fail",
                    &error,
                );
                items.push(TranscodeItemResult {
                    source_path: p.clone(),
                    status: "failed".into(),
                    output_path: None,
                    error: Some(error),
                });
                continue;
            }
        } else {
            output_args.push(out.clone());
            let run = |args: &[String]| run_with_progress_source(
                args, dur, &window, "转码", Some(p),
                ProgressContext { file_index, file_count: files.len(), phase_index: 0, phase_count: 1 },
            );
            #[cfg(target_os = "macos")]
            let result = if std::env::var_os("SHADOWENCODER_VIDEOTOOLBOX").as_deref()
                == Some(std::ffi::OsStr::new("1"))
                && is_bitrate && !two_pass && !audio_only && preprocessing.is_none()
                && (video_profile.is_empty()
                    || matches!((vc, video_profile.as_str()), ("libx264", "high") | ("libx265", "main")))
                && video_level.is_empty() && tune_value.is_none()
                && matches!(pixel_format.as_str(), "" | "yuv420p")
            {
                if let Some(hw) = macos::hardware_encoder(vc) {
                    let mut args = output_args.clone();
                    args.splice(quality_start..quality_start + quality.len(), [
                        "-c:v".into(), hw.into(), "-allow_sw".into(), "0".into(),
                        "-pix_fmt".into(), "yuv420p".into(),
                        "-b:v".into(), format!("{}k", eff_bitrate.max(1)),
                    ]);
                    if !video_profile.is_empty() {
                        args.splice(quality_start + 2..quality_start + 2,
                            ["-profile:v".into(), video_profile.clone()]);
                    }
                    let result = run(&args);
                    if result.is_err() && !cancelled.load(Ordering::Relaxed) {
                        emit_log(&window, "VideoToolbox 编码失败，重试软件编码");
                        run(&output_args)
                    } else { result }
                } else {
                    emit_log(&window, "VideoToolbox 不可用，使用软件编码");
                    run(&output_args)
                }
            } else { run(&output_args) };
            #[cfg(not(target_os = "macos"))]
            let result = run(&output_args);
            if let Err(error) = result.and_then(|_| destination.finish()) {
                if cancelled.load(Ordering::Relaxed) {
                    batch_cancelled = true;
                    break 'files;
                }
                failed += 1;
                emit_file_log(
                    &window,
                    "file_end",
                    file_index + 1,
                    files.len(),
                    p,
                    "fail",
                    &error,
                );
                items.push(TranscodeItemResult {
                    source_path: p.clone(),
                    status: "failed".into(),
                    output_path: None,
                    error: Some(error),
                });
                continue;
            }
        }
        emit_log(&window, &format!("输出位置: {out}"));
        outputs.push(out.clone());
        items.push(TranscodeItemResult {
            source_path: p.clone(),
            status: "completed".into(),
            output_path: Some(out),
            error: None,
        });
        emit_file_log(
            &window,
            "file_end",
            file_index + 1,
            files.len(),
            p,
            "pass",
            "转码完成",
        );
    }
    let completed = outputs.len();
    if batch_cancelled {
        items.extend(files.iter().skip(items.len()).map(|path| TranscodeItemResult {
            source_path: path.clone(),
            status: "canceled".into(),
            output_path: None,
            error: None,
        }));
        emit_log(
            &window,
            &format!("[CANCEL] 转码已停止 · 成功 {completed} · 失败 {failed}"),
        );
    } else if failed > 0 {
        emit_log(
            &window,
            &format!("[WARN] 转码完成 · 成功 {completed} · 失败 {failed}"),
        );
    } else {
        emit_log(&window, "[PASS] 全部转码完成");
    }
    Ok(TranscodeBatchResult {
        items,
        output_paths: outputs,
        completed,
        failed,
        canceled: batch_cancelled,
    })
}

fn mix_blocking(
    paths: Vec<String>,
    loudnorm_i: f32,
    loudnorm_tp: f32,
    loudnorm_lra: f32,
    compand_threshold: f32,
    compand_gain: f32,
    loudnorm_on: bool,
    compand_on: bool,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<Vec<String>, String> {
    let expanded = expand_inputs(&paths, false, InputMediaKind::AudioVisual);
    if expanded.skipped > 0 {
        emit_log(
            &window,
            &format!("[SKIP] 已跳过 {} 个不支持的文件", expanded.skipped),
        );
    }
    let files = expanded.files;
    emit_log(&window, &format!("开始混音，共 {} 个文件", files.len()));
    let mut outputs = Vec::new();
    for (file_index, p) in files.iter().enumerate() {
        MediaBatch::check(window.label())?;
        emit_file_log(
            &window,
            "file_start",
            file_index + 1,
            files.len(),
            p,
            "normal",
            "等待混音",
        );
        let dur = probe_duration(p);
        let path = resolve_output_path(p, output_options.as_ref(), "_mix", "mp4")?;
        let mut destination = MediaOutput::claim(path, output_options.as_ref())?;
        let out = destination.path.clone();
        // 按开关逐项拼接音频滤镜链；关闭的项不进入实际命令
        let mut filters: Vec<String> = Vec::new();
        if compand_on {
            // 压缩阈值作为转移曲线拐点：input=阈值 时 output=阈值+18（与原固定曲线 -27/-9 一致）
            let th = compand_threshold.clamp(-70.0, -5.0);
            filters.push(format!(
                "compand=attacks=0.3:decays=0.8:points=-80/-80|-45/-15|{th}/{thp}|0/-7|20/-7:soft-knee=6:gain={gain}:volume=-90:delay=0.2",
                th = th, thp = th + 18.0, gain = compand_gain,
            ));
        }
        if loudnorm_on {
            filters.push(format!(
                "loudnorm=I={i}:TP={tp}:LRA={lra}",
                i = loudnorm_i,
                tp = loudnorm_tp,
                lra = loudnorm_lra
            ));
        }
        let af = filters.join(",");
        let mut args: Vec<String> = vec![
            "-y".into(),
            "-i".into(),
            p.clone(),
            "-c:v".into(),
            "copy".into(),
        ];
        if !af.is_empty() {
            args.push("-af".into());
            args.push(af);
        }
        args.push("-c:a".into());
        args.push("aac".into());
        args.push("-b:a".into());
        args.push("320k".into());
        args.push(out.clone());
        emit_log(&window, &format!("混音: {}", p));
        run_with_progress_source(
            &args,
            dur,
            &window,
            "混音",
            Some(p),
            ProgressContext {
                file_index,
                file_count: files.len(),
                phase_index: 0,
                phase_count: 1,
            },
        )?;
        emit_log(&window, &format!("输出位置: {out}"));
        destination.finish()?;
        outputs.push(out);
        emit_file_log(
            &window,
            "file_end",
            file_index + 1,
            files.len(),
            p,
            "pass",
            "混音完成",
        );
    }
    emit_log(&window, "[PASS] 全部混音完成");
    Ok(outputs)
}

#[derive(Serialize)]
struct CheckSummary {
    pass: i32,
    pass_with_warnings: i32,
    fail: i32,
}

fn expected_video_codec_name(encoder: &str) -> Option<&str> {
    let encoder = encoder.trim();
    match encoder {
        "" | "copy" => None,
        "libx264" | "h264_nvenc" | "h264_amf" | "h264_qsv" => Some("h264"),
        "libx265" | "hevc_nvenc" | "hevc_amf" | "hevc_qsv" => Some("hevc"),
        "libsvtav1" | "libaom-av1" | "av1_nvenc" | "av1_amf" | "av1_qsv" => Some("av1"),
        "libvpx" => Some("vp8"),
        "libvpx-vp9" => Some("vp9"),
        "prores" | "prores_ks" => Some("prores"),
        _ => Some(encoder),
    }
}

fn video_codec_label(codec: &str) -> &str {
    match codec {
        "h264" => "H.264",
        "hevc" => "H.265/HEVC",
        "av1" => "AV1",
        "vp8" => "VP8",
        "vp9" => "VP9",
        "mpeg4" => "MPEG-4 Part 2",
        "mpeg2video" => "MPEG-2",
        "prores" => "ProRes",
        "dnxhd" => "DNxHR",
        "ffv1" => "FFV1",
        "mjpeg" => "MJPEG",
        _ => codec,
    }
}

#[derive(Default)]
struct BlackFrames {
    seen_picture: bool,
    pending: usize,
    internal: usize,
}

impl BlackFrames {
    fn observe(&mut self, line: &str) {
        let Some(percentage) = line.split_ascii_whitespace()
            .find_map(|part| part.strip_prefix("pblack:")?.parse::<u8>().ok())
        else { return };
        if percentage < 99 {
            self.seen_picture = true;
            self.internal += self.pending;
            self.pending = 0;
        } else if self.seen_picture {
            self.pending += 1;
        }
    }
}

fn black_frame_args(path: &str) -> Vec<String> {
    ["-nostdin", "-v", "info", "-i", path, "-map", "0:v:0",
     "-vf", "blackframe=amount=0:threshold=32", "-f", "null", null_device()]
        .into_iter().map(str::to_owned).collect()
}

fn check_blocking(
    paths: Vec<String>,
    fps_tolerance: f32,
    recursive: bool,
    black_detect: bool,
    expected_width: i32,
    expected_height: i32,
    expected_fps: f32,
    expected_codec: String,
    window: tauri::Window,
) -> Result<CheckSummary, String> {
    let mut sum = CheckSummary {
        pass: 0,
        pass_with_warnings: 0,
        fail: 0,
    };
    let expected_codec_name = expected_video_codec_name(&expected_codec);
    let expanded = expand_inputs(&paths, recursive, InputMediaKind::Video);
    if expanded.skipped > 0 {
        emit_log(
            &window,
            &format!("[SKIP] 已跳过 {} 个不支持的文件", expanded.skipped),
        );
    }
    let files = expanded.files;
    emit_log(&window, &format!("开始检测，共 {} 个文件", files.len()));
    let standard_fps: [f32; 8] = [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0];
    for (file_index, p) in files.iter().enumerate() {
        MediaBatch::check(window.label())?;
        let progress_context = ProgressContext {
            file_index,
            file_count: files.len(),
            phase_index: 0,
            phase_count: 1,
        };
        emit_progress_value(
            &window,
            "检测素材",
            Some(p),
            progress_context,
            0.0,
            0.0,
            0.0,
        );
        emit_file_log(
            &window,
            "file_start",
            file_index + 1,
            files.len(),
            p,
            "normal",
            "等待检测",
        );
        let out = media_command("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=width,height,r_frame_rate,codec_type,bit_rate,codec_name,pix_fmt",
                "-show_entries",
                "format=duration",
                "-of",
                "json",
                p,
            ])
            .output()
            .map_err(|e| e.to_string())?;
        MediaBatch::check(window.label())?;
        let v: Value = if out.status.success() {
            serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
        } else {
            emit_log(&window, &format!("[FAIL] ffprobe: {}", String::from_utf8_lossy(&out.stderr).trim()));
            Value::Null
        };
        emit_log(&window, &format!("检查目标: {}", p));
        let streams = v["streams"].as_array().cloned().unwrap_or_default();
        let video = streams.iter().find(|s| s["codec_type"] == "video");
        let audio = streams.iter().any(|s| s["codec_type"] == "audio");
        if video.is_none() {
            emit_log(&window, &format!("[FAIL] 无视频流: {}", p));
            sum.fail += 1;
            emit_file_log(
                &window,
                "file_end",
                file_index + 1,
                files.len(),
                p,
                "fail",
                "检测失败",
            );
            emit_progress_value(
                &window,
                "检测素材",
                Some(p),
                progress_context,
                100.0,
                0.0,
                0.0,
            );
            continue;
        }
        let vid = video.unwrap();
        let width = vid["width"].as_i64().unwrap_or(0);
        let height = vid["height"].as_i64().unwrap_or(0);
        let codec = vid["codec_name"].as_str().unwrap_or("").to_string();
        let fr = vid["r_frame_rate"]
            .as_str()
            .unwrap_or("0/1")
            .split('/')
            .collect::<Vec<&str>>();
        let fps = if fr.len() == 2 {
            let a = fr[0].parse::<f32>().unwrap_or(0.0);
            let b = fr[1].parse::<f32>().unwrap_or(1.0);
            if b > 0.0 {
                a / b
            } else {
                0.0
            }
        } else {
            0.0
        };
        let mut warns: Vec<String> = Vec::new();
        if width <= 0 || height <= 0 {
            emit_log(
                &window,
                &format!("[FAIL] 分辨率异常 {}x{}: {}", width, height, p),
            );
            sum.fail += 1;
            emit_file_log(
                &window,
                "file_end",
                file_index + 1,
                files.len(),
                p,
                "fail",
                "检测失败",
            );
            emit_progress_value(
                &window,
                "检测素材",
                Some(p),
                progress_context,
                100.0,
                0.0,
                0.0,
            );
            continue;
        }
        if width % 2 != 0 || height % 2 != 0 {
            warns.push(format!("分辨率为奇数 {}x{}", width, height));
        }
        if !audio {
            warns.push("缺少音轨".into());
        }
        // 编码规范对照：与所选编码预设逐项比对
        if expected_width > 0 && expected_height > 0 {
            if width != expected_width as i64 || height != expected_height as i64 {
                warns.push(format!(
                    "分辨率不符 期望 {}x{} 实际 {}x{}",
                    expected_width, expected_height, width, height
                ));
            }
        }
        if expected_fps > 0.0 && fps > 0.0 {
            if (expected_fps - fps).abs() > fps_tolerance.max(0.01) {
                warns.push(format!("帧率不符 期望 {:.3} 实际 {:.3}", expected_fps, fps));
            }
        }
        if let Some(expected_codec_name) = expected_codec_name {
            if !codec.eq_ignore_ascii_case(expected_codec_name) {
                warns.push(format!(
                    "编码格式不符 期望 {} 实际 {}",
                    video_codec_label(expected_codec_name),
                    video_codec_label(&codec)
                ));
            }
        }
        // 标准帧率偏离（仅在未指定期望帧率时检查）
        if expected_fps <= 0.0 {
            let nearest = standard_fps
                .iter()
                .copied()
                .min_by(|a, b| (a - fps).abs().partial_cmp(&(b - fps).abs()).unwrap())
                .unwrap_or(fps);
            if (nearest - fps).abs() > fps_tolerance.max(0.01) {
                warns.push(format!("帧率 {:.3} 偏离标准 {:.3}", fps, nearest));
            }
        }
        if black_detect {
            let mut frames = BlackFrames::default();
            let duration = v["format"]["duration"].as_str()
                .and_then(|text| text.parse().ok()).unwrap_or_default();
            let result = run_media(
                &black_frame_args(p), duration, &window, "黑帧检测", Some(p),
                progress_context, |line| frames.observe(line),
            );
            MediaBatch::check(window.label())?;
            if let Err(error) = result {
                warns.push(format!("黑帧检测失败: {error}"));
            } else if frames.internal > 0 {
                warns.push(format!("检测到 {} 个中间黑帧", frames.internal));
            }
        }
        if warns.is_empty() {
            emit_log(
                &window,
                &format!("[PASS] 通过: {} ({}x{} {:.3}fps)", p, width, height, fps),
            );
            sum.pass += 1;
            emit_file_log(
                &window,
                "file_end",
                file_index + 1,
                files.len(),
                p,
                "pass",
                "检测通过",
            );
        } else {
            emit_log(
                &window,
                &format!(
                    "[PASS_WITH_WARNINGS] {} ({}x{} {:.3}fps) 警告: {}",
                    p,
                    width,
                    height,
                    fps,
                    warns.join("; ")
                ),
            );
            sum.pass_with_warnings += 1;
            emit_file_log(
                &window,
                "file_end",
                file_index + 1,
                files.len(),
                p,
                "warn",
                "检测完成，有警告",
            );
        }
        emit_progress_value(
            &window,
            "检测素材",
            Some(p),
            progress_context,
            100.0,
            0.0,
            0.0,
        );
    }
    let _ = fps_tolerance;
    Ok(sum)
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DitBackupRequest {
    source_paths: Vec<String>,
    #[serde(default)]
    extensions: Vec<String>,
    min_size_bytes: Option<u64>,
    #[serde(default)]
    media_only: bool,
    #[serde(default = "default_true")]
    recursive: bool,
    operation: String,
    destinations: Vec<String>,
    #[serde(default)]
    verify_md5: bool,
    #[serde(default)]
    rename_template: String,
    #[serde(default)]
    directory_name_template: String,
    #[serde(default)]
    flatten_subdirectories: bool,
    #[serde(default)]
    conflict_strategy: String,
    #[serde(default)]
    conflict_rename_template: String,
    #[serde(default)]
    conflict_subdirectory: String,
    #[serde(default = "default_true")]
    reuse_identical: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DitBackupFileResult {
    source_path: String,
    output_paths: Vec<String>,
    success: bool,
    error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DitBackupSummary {
    total_files: usize,
    completed_files: usize,
    failed_files: usize,
    skipped_files: usize,
    cancelled: bool,
    results: Vec<DitBackupFileResult>,
}

fn normalized_path_text(path: &Path) -> String {
    #[cfg(windows)]
    return path.to_string_lossy().replace('/', "\\").to_lowercase();
    #[cfg(not(windows))]
    return path.to_string_lossy().into_owned();
}

fn path_is_within(path: &Path, parent: &Path) -> bool {
    #[cfg(windows)]
    return Path::new(&normalized_path_text(path)).starts_with(normalized_path_text(parent));
    #[cfg(not(windows))]
    return path.starts_with(parent);
}

#[cfg(all(test, unix))]
#[test]
fn posix_backslash_is_not_a_path_separator() {
    let parent = Path::new("/tmp/本地 媒体");
    assert!(path_is_within(&parent.join("clip.mov"), parent));
    assert!(!path_is_within(Path::new("/tmp/本地 媒体\\clip.mov"), parent));
}

fn canonicalize_destination_candidate(path: &Path) -> Result<PathBuf, String> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| format!("无法读取当前目录: {error}"))?
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    let existing = normalized
        .ancestors()
        .find(|candidate| candidate.exists())
        .ok_or_else(|| format!("目标目录没有可访问的父目录: {}", path.display()))?;
    let suffix = normalized
        .strip_prefix(existing)
        .map_err(|error| format!("无法解析目标目录 {}: {error}", path.display()))?;
    let mut canonical = std::fs::canonicalize(existing)
        .map_err(|error| format!("无法访问目标目录父级 {}: {error}", existing.display()))?;
    canonical.push(suffix);
    Ok(canonical)
}

fn normalized_extensions(values: &[String]) -> std::collections::HashSet<String> {
    values
        .iter()
        .flat_map(|value| value.split([',', ';', ' ', '\n', '\r']))
        .map(|value| value.trim().trim_start_matches('.').to_lowercase())
        .filter(|value| !value.is_empty())
        .collect()
}

fn is_dit_media_extension(extension: &str) -> bool {
    matches!(
        extension,
        "3g2"
            | "3gp"
            | "aif"
            | "aiff"
            | "aac"
            | "ac3"
            | "alac"
            | "amr"
            | "ape"
            | "ari"
            | "arw"
            | "avif"
            | "asf"
            | "avi"
            | "bmp"
            | "braw"
            | "caf"
            | "cin"
            | "cr2"
            | "cr3"
            | "crm"
            | "dng"
            | "dpx"
            | "dts"
            | "eac3"
            | "exr"
            | "flac"
            | "flv"
            | "gif"
            | "heic"
            | "heif"
            | "ico"
            | "jpeg"
            | "jpg"
            | "m2ts"
            | "m4a"
            | "m4v"
            | "mka"
            | "mkv"
            | "mov"
            | "mp2"
            | "mp3"
            | "mp4"
            | "mpeg"
            | "mpg"
            | "mts"
            | "mxf"
            | "nef"
            | "ogg"
            | "ogv"
            | "opus"
            | "orf"
            | "pcm"
            | "png"
            | "r3d"
            | "raf"
            | "raw"
            | "rm"
            | "rmvb"
            | "rw2"
            | "tga"
            | "tif"
            | "tiff"
            | "ts"
            | "vob"
            | "wav"
            | "webm"
            | "webp"
            | "wma"
            | "wmv"
    )
}

#[derive(Clone)]
struct DitSourceFile {
    path: PathBuf,
    relative_path: PathBuf,
    source_root_name: Option<String>,
    source_root_index: usize,
}

fn dit_file_matches(
    path: &Path,
    metadata: &std::fs::Metadata,
    extensions: &std::collections::HashSet<String>,
    min_size: Option<u64>,
    media_only: bool,
) -> bool {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_lowercase();
    (!media_only || is_dit_media_extension(&extension))
        && (extensions.is_empty() || extensions.contains(&extension))
        && !min_size.is_some_and(|minimum| metadata.len() < minimum)
}

fn collect_dit_files(
    root: &Path,
    recursive: bool,
    extensions: &std::collections::HashSet<String>,
    min_size: Option<u64>,
    media_only: bool,
) -> Result<(Vec<DitSourceFile>, usize), String> {
    let mut pending = vec![root.to_path_buf()];
    let mut files = Vec::new();
    let mut skipped = 0usize;
    while let Some(directory) = pending.pop() {
        let entries = std::fs::read_dir(&directory)
            .map_err(|error| format!("无法读取目录 {}: {error}", directory.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                skipped += 1;
                continue;
            };
            if metadata.file_type().is_symlink() {
                skipped += 1;
                continue;
            }
            if metadata.is_dir() {
                if recursive {
                    pending.push(path);
                }
                continue;
            }
            if !metadata.is_file() {
                skipped += 1;
                continue;
            }
            if !dit_file_matches(&path, &metadata, extensions, min_size, media_only) {
                skipped += 1;
                continue;
            }
            let relative_path = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            files.push(DitSourceFile {
                path,
                relative_path,
                source_root_name: None,
                source_root_index: 0,
            });
        }
    }
    files.sort_by(|a, b| normalized_path_text(&a.path).cmp(&normalized_path_text(&b.path)));
    Ok((files, skipped))
}

fn render_dit_filename(path: &Path, template: &str, index: usize) -> Result<String, String> {
    let original = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| format!("无法解析文件名: {}", path.display()))?;
    if template.trim().is_empty() {
        return Ok(original.to_string());
    }
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    let rendered = template
        .replace("{name}", stem)
        .replace("{index}", &format!("{index:04}"))
        .replace("{ext}", extension);
    let mut rendered = sanitize_filename_component(&rendered);
    if rendered.is_empty() || Path::new(&rendered).components().count() != 1 {
        return Err("文件重命名模板不能生成目录路径或空文件名".into());
    }
    let mut value = PathBuf::from(rendered);
    value.set_extension(extension);
    rendered = value.to_string_lossy().to_string();
    Ok(rendered)
}

fn render_dit_directory_name(
    original_name: &str,
    template: &str,
    source_index: usize,
) -> Result<String, String> {
    if template.trim().is_empty() {
        return Ok(original_name.to_string());
    }
    let rendered = template
        .replace("{name}", original_name)
        .replace("{index}", &format!("{source_index:04}"));
    let rendered = sanitize_filename_component(&rendered);
    if rendered.is_empty() || Path::new(&rendered).components().count() != 1 {
        return Err("备份目录名称模板不能生成目录路径或空名称".into());
    }
    Ok(rendered)
}

fn dit_source_root_name(path: &Path) -> Result<String, String> {
    if let Some(name) = path.file_name().and_then(|value| value.to_str()) {
        if !name.is_empty() {
            return Ok(name.to_string());
        }
    }
    let fallback = path
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .trim_end_matches(':')
        .rsplit(['\\', '/'])
        .next()
        .map(sanitize_filename_component)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("无法解析素材目录名称: {}", path.display()))?;
    Ok(fallback)
}

fn dit_relative_parent(
    source_file: &DitSourceFile,
    directory_name_template: &str,
    flatten_subdirectories: bool,
) -> Result<PathBuf, String> {
    let Some(source_root_name) = source_file.source_root_name.as_deref() else {
        return Ok(PathBuf::new());
    };
    let mut relative_parent = PathBuf::from(render_dit_directory_name(
        source_root_name,
        directory_name_template,
        source_file.source_root_index,
    )?);
    if !flatten_subdirectories {
        if let Some(parent) = source_file.relative_path.parent() {
            relative_parent.push(parent);
        }
    }
    Ok(relative_parent)
}

fn dit_file_md5(path: &Path, cancelled: &AtomicBool) -> Result<[u8; 16], String> {
    let mut file = std::fs::File::open(path)
        .map_err(|error| format!("无法读取文件以计算 MD5 {}: {error}", path.display()))?;
    let mut hasher = Md5::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err("任务已取消".into());
        }
        let count = file
            .read(&mut buffer)
            .map_err(|error| format!("计算 MD5 时读取失败 {}: {error}", path.display()))?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    let digest = hasher.finalize();
    let mut result = [0u8; 16];
    result.copy_from_slice(&digest);
    Ok(result)
}

enum DitTargetResolution {
    Copy(PathBuf),
    Reuse(PathBuf),
}

enum DitCandidateState {
    Available,
    Identical,
    Conflict,
}

fn apply_dit_reuse_policy(state: DitCandidateState, reuse_identical: bool) -> DitCandidateState {
    if !reuse_identical && matches!(state, DitCandidateState::Identical) {
        DitCandidateState::Conflict
    } else {
        state
    }
}

fn inspect_dit_candidate(
    source: &Path,
    candidate: &Path,
    claimed_targets: &std::collections::HashSet<String>,
    cancelled: &AtomicBool,
    source_digest: &mut Option<[u8; 16]>,
) -> Result<DitCandidateState, String> {
    if normalized_path_text(source) == normalized_path_text(candidate) {
        return Err(format!("备份目标不能覆盖源文件: {}", source.display()));
    }
    let key = normalized_path_text(candidate);
    if !candidate.exists() {
        return Ok(if claimed_targets.contains(&key) {
            DitCandidateState::Conflict
        } else {
            DitCandidateState::Available
        });
    }
    if !candidate.is_file() {
        return Ok(DitCandidateState::Conflict);
    }
    let expected = match source_digest {
        Some(value) => *value,
        None => {
            let value = dit_file_md5(source, cancelled)?;
            *source_digest = Some(value);
            value
        }
    };
    let existing = dit_file_md5(candidate, cancelled)?;
    Ok(if existing == expected {
        DitCandidateState::Identical
    } else {
        DitCandidateState::Conflict
    })
}

fn render_dit_conflict_filename(
    path: &Path,
    template: &str,
    number: usize,
) -> Result<String, String> {
    let active_template = if template.trim().is_empty() {
        "{name}_{index}"
    } else {
        template.trim()
    };
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("backup");
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    let uses_index = active_template.contains("{index}");
    let mut rendered = active_template
        .replace("{name}", stem)
        .replace("{index}", &number.to_string())
        .replace("{ext}", extension);
    rendered = sanitize_filename_component(&rendered);
    if rendered.is_empty() || Path::new(&rendered).components().count() != 1 {
        return Err("冲突重命名模板不能生成目录路径或空文件名".into());
    }
    if !uses_index {
        let mut value = PathBuf::from(&rendered);
        let rendered_stem = value
            .file_stem()
            .and_then(|part| part.to_str())
            .unwrap_or("backup");
        let rendered_extension = value
            .extension()
            .and_then(|part| part.to_str())
            .unwrap_or("");
        value.set_file_name(if rendered_extension.is_empty() {
            format!("{rendered_stem}_{number}")
        } else {
            format!("{rendered_stem}_{number}.{rendered_extension}")
        });
        rendered = value.to_string_lossy().to_string();
    }
    let mut value = PathBuf::from(rendered);
    value.set_extension(extension);
    rendered = value.to_string_lossy().to_string();
    Ok(rendered)
}

fn resolve_dit_target(
    source: &Path,
    backup_root: &Path,
    relative_parent: &Path,
    filename: &str,
    conflict_strategy: &str,
    conflict_rename_template: &str,
    conflict_subdirectory: Option<&str>,
    reuse_identical: bool,
    claimed_targets: &mut std::collections::HashSet<String>,
    cancelled: &AtomicBool,
    source_digest: &mut Option<[u8; 16]>,
) -> Result<DitTargetResolution, String> {
    let base_target = backup_root.join(relative_parent).join(filename);
    let finish = |target: PathBuf,
                  state: DitCandidateState,
                  claimed: &mut std::collections::HashSet<String>| {
        claimed.insert(normalized_path_text(&target));
        match state {
            DitCandidateState::Available => DitTargetResolution::Copy(target),
            DitCandidateState::Identical => DitTargetResolution::Reuse(target),
            DitCandidateState::Conflict => unreachable!(),
        }
    };
    let base_state = apply_dit_reuse_policy(
        inspect_dit_candidate(
            source,
            &base_target,
            claimed_targets,
            cancelled,
            source_digest,
        )?,
        reuse_identical,
    );
    if !matches!(base_state, DitCandidateState::Conflict) {
        return Ok(finish(base_target, base_state, claimed_targets));
    }

    let conflict_base = if conflict_strategy == "subdirectory" {
        backup_root
            .join(conflict_subdirectory.ok_or_else(|| "冲突子目录名称无效".to_string())?)
            .join(relative_parent)
            .join(filename)
    } else {
        base_target
    };
    if conflict_strategy == "subdirectory" {
        let state = apply_dit_reuse_policy(
            inspect_dit_candidate(
                source,
                &conflict_base,
                claimed_targets,
                cancelled,
                source_digest,
            )?,
            reuse_identical,
        );
        if !matches!(state, DitCandidateState::Conflict) {
            return Ok(finish(conflict_base, state, claimed_targets));
        }
    }
    for number in 2usize.. {
        let candidate = conflict_base.with_file_name(render_dit_conflict_filename(
            &conflict_base,
            conflict_rename_template,
            number,
        )?);
        let state = apply_dit_reuse_policy(
            inspect_dit_candidate(
                source,
                &candidate,
                claimed_targets,
                cancelled,
                source_digest,
            )?,
            reuse_identical,
        );
        if !matches!(state, DitCandidateState::Conflict) {
            return Ok(finish(candidate, state, claimed_targets));
        }
    }
    unreachable!()
}

fn copy_dit_file_core<F>(
    source: &Path,
    target: &Path,
    verify_md5: bool,
    cancelled: &AtomicBool,
    context: ProgressContext,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(f32),
{
    if cancelled.load(Ordering::Relaxed) {
        return Err("任务已取消".into());
    }
    if target.exists() {
        return Err(format!(
            "目标在准备复制后被其他操作占用: {}",
            target.display()
        ));
    }
    let parent = target
        .parent()
        .ok_or_else(|| "目标路径缺少父目录".to_string())?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("无法创建目录 {}: {error}", parent.display()))?;
    let source_before = std::fs::metadata(source)
        .map_err(|error| format!("无法读取源文件属性 {}: {error}", source.display()))?;
    let temp_sequence = DIT_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temp_name = format!(
        ".{}.shadowencoder-part-{}-{}-{}-{}",
        target
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("backup"),
        std::process::id(),
        context.file_index,
        context.phase_index,
        temp_sequence,
    );
    let temp = parent.join(temp_name);
    let result = (|| {
        let mut input = std::fs::File::open(source)
            .map_err(|error| format!("无法打开源文件 {}: {error}", source.display()))?;
        let mut output = std::fs::File::create(&temp)
            .map_err(|error| format!("无法创建临时文件 {}: {error}", temp.display()))?;
        let mut buffer = vec![0u8; 1024 * 1024];
        let mut copied = 0u64;
        let total = source_before.len();
        let mut source_hash = Md5::new();
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Err("任务已取消".into());
            }
            let count = input
                .read(&mut buffer)
                .map_err(|error| format!("读取源文件失败: {error}"))?;
            if count == 0 {
                break;
            }
            output
                .write_all(&buffer[..count])
                .map_err(|error| format!("写入备份失败: {error}"))?;
            if verify_md5 {
                source_hash.update(&buffer[..count]);
            }
            copied += count as u64;
            let percent = if total > 0 {
                copied as f32 / total as f32 * 100.0
            } else {
                0.0
            };
            on_progress(percent);
        }
        output
            .flush()
            .map_err(|error| format!("刷新备份文件失败: {error}"))?;
        let source_after = std::fs::metadata(source)
            .map_err(|error| format!("无法重新读取源文件属性: {error}"))?;
        if source_after.len() != source_before.len()
            || source_after.modified().ok() != source_before.modified().ok()
        {
            return Err("复制期间源文件发生变化，已放弃本次备份".into());
        }
        if verify_md5 {
            let expected = source_hash.finalize();
            let mut verifier = Md5::new();
            let mut verify_file = std::fs::File::open(&temp)
                .map_err(|error| format!("无法读取备份以执行 MD5 校验: {error}"))?;
            loop {
                if cancelled.load(Ordering::Relaxed) {
                    return Err("任务已取消".into());
                }
                let count = verify_file
                    .read(&mut buffer)
                    .map_err(|error| format!("校验备份读取失败: {error}"))?;
                if count == 0 {
                    break;
                }
                verifier.update(&buffer[..count]);
            }
            if verifier.finalize()[..] != expected[..] {
                return Err("MD5 校验失败，源文件与备份不一致".into());
            }
        }
        std::fs::rename(&temp, target)
            .map_err(|error| format!("无法提交备份文件 {}: {error}", target.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

fn copy_dit_file(
    source: &Path,
    target: &Path,
    verify_md5: bool,
    cancelled: &AtomicBool,
    window: &tauri::Window,
    context: ProgressContext,
) -> Result<(), String> {
    copy_dit_file_core(source, target, verify_md5, cancelled, context, |percent| {
        emit_progress_value(
            window,
            "DIT 备份",
            source.to_str(),
            context,
            percent,
            0.0,
            0.0,
        );
    })
}

fn dit_backup_blocking(
    request: DitBackupRequest,
    window: tauri::Window,
    cancelled: Arc<AtomicBool>,
) -> Result<DitBackupSummary, String> {
    if request.source_paths.is_empty() {
        return Err("请先在素材列表中添加文件或目录".into());
    }
    if request.destinations.is_empty() {
        return Err("请至少添加一个备份目标目录".into());
    }
    if request.operation != "copy" && request.operation != "move" {
        return Err("DIT 备份操作只能是 copy 或 move".into());
    }
    if request.conflict_strategy != "rename" && request.conflict_strategy != "subdirectory" {
        return Err("冲突处理方式只能是 rename 或 subdirectory".into());
    }
    let conflict_subdirectory = if request.conflict_strategy == "subdirectory" {
        let value = sanitize_filename_component(&request.conflict_subdirectory);
        if value.is_empty() {
            return Err("冲突子目录名称无效".into());
        }
        Some(value)
    } else {
        None
    };
    let extensions = normalized_extensions(&request.extensions);
    let mut source_directories = Vec::new();
    let mut files = Vec::new();
    let mut skipped_files = 0usize;
    for (source_index, raw) in request.source_paths.iter().enumerate() {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let raw_path = PathBuf::from(raw);
        let raw_metadata = std::fs::symlink_metadata(&raw_path)
            .map_err(|error| format!("无法访问素材 {raw}: {error}"))?;
        if raw_metadata.file_type().is_symlink() {
            skipped_files += 1;
            continue;
        }
        let source = std::fs::canonicalize(&raw_path)
            .map_err(|error| format!("无法解析素材路径 {raw}: {error}"))?;
        let metadata = std::fs::metadata(&source)
            .map_err(|error| format!("无法读取素材属性 {raw}: {error}"))?;
        if metadata.is_dir() {
            source_directories.push(source.clone());
            let (mut collected, skipped) = collect_dit_files(
                &source,
                request.recursive,
                &extensions,
                request.min_size_bytes,
                request.media_only,
            )?;
            let source_root_name = dit_source_root_name(&source)?;
            for file in &mut collected {
                file.source_root_name = Some(source_root_name.clone());
                file.source_root_index = source_index + 1;
            }
            files.append(&mut collected);
            skipped_files += skipped;
        } else if metadata.is_file() {
            if dit_file_matches(
                &source,
                &metadata,
                &extensions,
                request.min_size_bytes,
                request.media_only,
            ) {
                let relative_path = source
                    .file_name()
                    .map(PathBuf::from)
                    .ok_or_else(|| format!("无法解析素材文件名: {}", source.display()))?;
                files.push(DitSourceFile {
                    path: source,
                    relative_path,
                    source_root_name: None,
                    source_root_index: source_index + 1,
                });
            } else {
                skipped_files += 1;
            }
        } else {
            skipped_files += 1;
        }
    }
    if files.is_empty() && skipped_files == 0 {
        return Err("素材列表中没有可备份的文件".into());
    }
    let mut seen_sources = std::collections::HashSet::new();
    files.retain(|file| seen_sources.insert(normalized_path_text(&file.path)));
    files.sort_by(|a, b| normalized_path_text(&a.path).cmp(&normalized_path_text(&b.path)));

    let mut destinations = Vec::new();
    let mut destination_keys = std::collections::HashSet::new();
    for raw in &request.destinations {
        if raw.trim().is_empty() {
            continue;
        }
        let root = PathBuf::from(raw.trim());
        let candidate = canonicalize_destination_candidate(&root)?;
        if source_directories
            .iter()
            .any(|source| path_is_within(&candidate, source))
        {
            return Err(format!(
                "目标目录不能位于任一素材目录内部: {}",
                candidate.display()
            ));
        }
        std::fs::create_dir_all(&candidate)
            .map_err(|error| format!("无法创建目标目录 {}: {error}", candidate.display()))?;
        let canonical = std::fs::canonicalize(&candidate)
            .map_err(|error| format!("无法访问目标目录 {}: {error}", candidate.display()))?;
        if source_directories
            .iter()
            .any(|source| path_is_within(&canonical, source))
        {
            return Err(format!(
                "目标目录不能位于任一素材目录内部: {}",
                canonical.display()
            ));
        }
        let key = normalized_path_text(&canonical);
        if destination_keys.insert(key) {
            destinations.push(canonical);
        }
    }
    if destinations.is_empty() {
        return Err("没有可用的备份目标目录".into());
    }
    let total_files = files.len();
    emit_log(
        &window,
        &format!(
            "DIT 备份开始，共 {total_files} 个文件，{} 个目标",
            destinations.len()
        ),
    );
    let mut summary = DitBackupSummary {
        total_files,
        completed_files: 0,
        failed_files: 0,
        skipped_files,
        cancelled: false,
        results: Vec::with_capacity(total_files),
    };
    let mut claimed_targets = std::collections::HashSet::new();
    for (file_index, source_file) in files.iter().enumerate() {
        if cancelled.load(Ordering::Relaxed) {
            summary.cancelled = true;
            break;
        }
        let file = &source_file.path;
        let source_text = file.to_string_lossy().to_string();
        emit_file_log(
            &window,
            "file_start",
            file_index + 1,
            total_files,
            &source_text,
            "normal",
            "等待备份",
        );
        let relative_parent = dit_relative_parent(
            source_file,
            &request.directory_name_template,
            request.flatten_subdirectories,
        )?;
        let filename = render_dit_filename(file, &request.rename_template, file_index + 1)?;
        let mut output_paths = Vec::new();
        let mut error = None;
        let mut source_digest = None;
        for (destination_index, destination) in destinations.iter().enumerate() {
            let resolution = match resolve_dit_target(
                file,
                destination,
                &relative_parent,
                &filename,
                &request.conflict_strategy,
                &request.conflict_rename_template,
                conflict_subdirectory.as_deref(),
                request.reuse_identical,
                &mut claimed_targets,
                &cancelled,
                &mut source_digest,
            ) {
                Ok(value) => value,
                Err(message) => {
                    error = Some(message);
                    break;
                }
            };
            let (target, reuse_existing) = match resolution {
                DitTargetResolution::Copy(path) => (path, false),
                DitTargetResolution::Reuse(path) => (path, true),
            };
            emit_log(
                &window,
                &format!(
                    "目标 {}/{}: {}{}",
                    destination_index + 1,
                    destinations.len(),
                    target.display(),
                    if reuse_existing {
                        "（MD5 一致，复用已有文件）"
                    } else {
                        ""
                    }
                ),
            );
            let result = if reuse_existing {
                Ok(())
            } else {
                copy_dit_file(
                    file,
                    &target,
                    request.verify_md5,
                    &cancelled,
                    &window,
                    ProgressContext {
                        file_index,
                        file_count: total_files.max(1),
                        phase_index: destination_index,
                        phase_count: destinations.len(),
                    },
                )
            };
            match result {
                Ok(()) => output_paths.push(target.to_string_lossy().to_string()),
                Err(message) => {
                    error = Some(message);
                    break;
                }
            }
        }
        if cancelled.load(Ordering::Relaxed) {
            summary.cancelled = true;
        }
        if error.is_none() && !summary.cancelled && request.operation == "move" {
            if let Err(remove_error) = std::fs::remove_file(file) {
                error = Some(format!("备份已完成，但无法删除源文件: {remove_error}"));
            }
        }
        let success = error.is_none() && !summary.cancelled;
        if success {
            summary.completed_files += 1;
            emit_file_log(
                &window,
                "file_end",
                file_index + 1,
                total_files,
                &source_text,
                "pass",
                if request.verify_md5 {
                    "备份及 MD5 校验完成"
                } else {
                    "备份完成"
                },
            );
        } else {
            summary.failed_files += 1;
            let message = error.clone().unwrap_or_else(|| "任务已取消".to_string());
            emit_log(&window, &format!("[FAIL] {message}"));
            emit_file_log(
                &window,
                "file_end",
                file_index + 1,
                total_files,
                &source_text,
                if summary.cancelled { "warn" } else { "fail" },
                if summary.cancelled {
                    "备份已取消"
                } else {
                    "备份失败"
                },
            );
        }
        summary.results.push(DitBackupFileResult {
            source_path: source_text,
            output_paths,
            success,
            error,
        });
        if summary.cancelled {
            break;
        }
    }
    if summary.cancelled {
        emit_log(&window, "[CANCEL] DIT 备份已取消");
    } else {
        emit_log(
            &window,
            &format!(
                "[PASS] DIT 备份结束：完成 {}，失败 {}，过滤/跳过 {}",
                summary.completed_files, summary.failed_files, summary.skipped_files
            ),
        );
    }
    Ok(summary)
}

#[tauri::command]
async fn dit_backup(
    request: DitBackupRequest,
    window: tauri::Window,
) -> Result<DitBackupSummary, String> {
    let key = window.label().to_string();
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let mut flags = dit_cancel_flags()
            .lock()
            .map_err(|error| error.to_string())?;
        if flags.contains_key(&key) {
            return Err("已有 DIT 备份任务正在运行".into());
        }
        flags.insert(key.clone(), cancelled.clone());
    }
    let result = run_blocking(move || dit_backup_blocking(request, window, cancelled)).await;
    dit_cancel_flags()
        .lock()
        .map_err(|error| error.to_string())?
        .remove(&key);
    result
}

/* ════════════ 元数据 / 选择 / 预览 / 更新 ════════════ */

fn get_video_info_blocking(path: String) -> Result<Value, String> {
    let output = media_command("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            &path,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let mut info: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    if let Some(video) = info["streams"]
        .as_array()
        .and_then(|streams| streams.iter().find(|s| s["codec_type"] == "video"))
    {
        let has_alpha = alpha::has_alpha(video);
        info["has_alpha"] = Value::Bool(has_alpha);
    }
    Ok(info)
}

/// 前端文件/文件夹选择：rfd 现代系统对话框（与 OpenFileDialog 同风格，支持多选）
/// 多文件时以换行拼接返回；目录返回单路径。
fn pick_path_blocking(kind: String) -> Result<Option<String>, String> {
    if matches!(kind.as_str(), "onnx" | "json") {
        return Ok(rfd::FileDialog::new().set_title("导入质量评测文件")
            .add_filter("评测文件", &[kind.as_str()]).pick_file()
            .map(|p| p.to_string_lossy().into_owned()));
    }
    if kind == "dir" {
        let folder = rfd::FileDialog::new().set_title("选择文件夹").pick_folder();
        Ok(folder.map(|p| {
            let mut s = p.to_string_lossy().to_string();
            if !s.ends_with('\\') && !s.ends_with('/') {
                s.push('\\');
            }
            s
        }))
    } else {
        let files = rfd::FileDialog::new()
            .set_title("选择文件")
            .add_filter(
                "媒体文件",
                &[
                    "mp4", "mov", "mkv", "avi", "webm", "m4v", "flv", "wmv", "ts", "m2ts", "png",
                    "jpg", "jpeg", "gif", "webp", "bmp",
                ],
            )
            .add_filter("所有文件", &["*"])
            .pick_files();
        Ok(files.map(|list| {
            list.iter()
                .map(|p| p.to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("\n")
        }))
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MediaBrowserEntry {
    name: String,
    path: String,
    is_directory: bool,
    size_bytes: Option<u64>,
    modified_time_ms: Option<u64>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MediaBrowserRoot {
    path: String,
    label: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MediaBrowserListing {
    current_path: String,
    parent_path: Option<String>,
    roots: Vec<MediaBrowserRoot>,
    entries: Vec<MediaBrowserEntry>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MediaTreeEntry {
    name: String,
    path: String,
    parent_path: String,
    is_directory: bool,
    depth: usize,
    size_bytes: Option<u64>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MediaTreeListing {
    root_path: String,
    root_is_directory: bool,
    root_size_bytes: Option<u64>,
    entries: Vec<MediaTreeEntry>,
    errors: Vec<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StorageVolume {
    id: String,
    root_path: String,
    label: String,
    serial: Option<u32>,
    drive_type: String,
    total_bytes: Option<u64>,
    available_bytes: Option<u64>,
}

#[cfg(target_os = "windows")]
fn wide_path(path: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::iter::once;
    use std::os::windows::ffi::OsStrExt;

    OsStr::new(path).encode_wide().chain(once(0)).collect()
}

#[cfg(target_os = "windows")]
fn storage_volume_for_root(root: &str) -> StorageVolume {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW,
    };
    use windows_sys::Win32::System::WindowsProgramming::{
        DRIVE_CDROM, DRIVE_FIXED, DRIVE_NO_ROOT_DIR, DRIVE_RAMDISK, DRIVE_REMOTE, DRIVE_REMOVABLE,
    };

    let root_wide = wide_path(root);
    let mut volume_name = vec![0u16; 261];
    let mut serial = 0u32;
    let volume_found = unsafe {
        GetVolumeInformationW(
            root_wide.as_ptr(),
            volume_name.as_mut_ptr(),
            volume_name.len() as u32,
            &mut serial,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        ) != 0
    };
    let label = if volume_found {
        let length = volume_name
            .iter()
            .position(|character| *character == 0)
            .unwrap_or(volume_name.len());
        String::from_utf16_lossy(&volume_name[..length])
            .trim()
            .to_string()
    } else {
        String::new()
    };
    let drive_type = match unsafe { GetDriveTypeW(root_wide.as_ptr()) } {
        DRIVE_REMOVABLE => "removable",
        DRIVE_FIXED => "fixed",
        DRIVE_REMOTE => "network",
        DRIVE_CDROM => "optical",
        DRIVE_RAMDISK => "ramdisk",
        DRIVE_NO_ROOT_DIR => "unavailable",
        _ => "unknown",
    }
    .to_string();
    let mut available = 0u64;
    let mut total = 0u64;
    let capacity_found = unsafe {
        GetDiskFreeSpaceExW(
            root_wide.as_ptr(),
            &mut available,
            &mut total,
            std::ptr::null_mut(),
        ) != 0
    };
    let serial = volume_found.then_some(serial);
    StorageVolume {
        id: serial
            .map(|value| format!("{value:08X}"))
            .unwrap_or_else(|| root.to_lowercase()),
        root_path: root.to_string(),
        label,
        serial,
        drive_type,
        total_bytes: capacity_found.then_some(total),
        available_bytes: capacity_found.then_some(available),
    }
}

#[cfg(target_os = "windows")]
fn storage_volume_for_path(path: String) -> Result<StorageVolume, String> {
    use windows_sys::Win32::Storage::FileSystem::GetVolumePathNameW;

    let requested = PathBuf::from(path.trim());
    if requested.as_os_str().is_empty() {
        return Err("存储路径不能为空".to_string());
    }
    let mut existing = requested.as_path();
    while !existing.exists() {
        existing = existing
            .parent()
            .ok_or_else(|| format!("无法找到存储路径的可访问父目录: {}", requested.display()))?;
    }
    let existing_text = existing.to_string_lossy().to_string();
    let existing_wide = wide_path(&existing_text);
    let mut root = vec![0u16; 32768];
    let found = unsafe {
        GetVolumePathNameW(existing_wide.as_ptr(), root.as_mut_ptr(), root.len() as u32) != 0
    };
    if !found {
        return Err(format!("无法读取路径所在卷: {}", requested.display()));
    }
    let length = root
        .iter()
        .position(|character| *character == 0)
        .unwrap_or(root.len());
    Ok(storage_volume_for_root(&String::from_utf16_lossy(
        &root[..length],
    )))
}

#[cfg(target_os = "windows")]
fn storage_volumes() -> Vec<StorageVolume> {
    (b'A'..=b'Z')
        .map(|letter| format!("{}:\\", letter as char))
        .filter(|path| Path::new(path).exists())
        .map(|path| storage_volume_for_root(&path))
        .collect()
}

#[cfg(not(target_os = "windows"))]
fn storage_volume_for_path(_path: String) -> Result<StorageVolume, String> {
    Ok(StorageVolume {
        id: "/".to_string(),
        root_path: "/".to_string(),
        label: "/".to_string(),
        serial: None,
        drive_type: "fixed".to_string(),
        total_bytes: None,
        available_bytes: None,
    })
}

#[cfg(not(target_os = "windows"))]
fn storage_volumes() -> Vec<StorageVolume> {
    vec![storage_volume_for_path("/".to_string()).expect("root volume")]
}

#[cfg(target_os = "windows")]
fn media_browser_root_label(path: &str) -> String {
    use std::ffi::OsStr;
    use std::iter::once;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;

    let root_path = OsStr::new(path)
        .encode_wide()
        .chain(once(0))
        .collect::<Vec<_>>();
    let mut volume_name = vec![0u16; 261];
    let found = unsafe {
        GetVolumeInformationW(
            root_path.as_ptr(),
            volume_name.as_mut_ptr(),
            volume_name.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        ) != 0
    };
    let drive = path.trim_end_matches(&['\\', '/'][..]);
    let name = if found {
        let length = volume_name
            .iter()
            .position(|character| *character == 0)
            .unwrap_or(volume_name.len());
        String::from_utf16_lossy(&volume_name[..length])
            .trim()
            .to_string()
    } else {
        String::new()
    };

    if name.is_empty() {
        format!("本地磁盘 ({drive})")
    } else {
        format!("{name} ({drive})")
    }
}

fn media_browser_roots() -> Vec<MediaBrowserRoot> {
    #[cfg(target_os = "windows")]
    {
        (b'A'..=b'Z')
            .map(|letter| format!("{}:\\", letter as char))
            .filter(|path| Path::new(path).exists())
            .map(|path| MediaBrowserRoot {
                label: media_browser_root_label(&path),
                path,
            })
            .collect()
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![MediaBrowserRoot {
            path: "/".to_string(),
            label: "/".to_string(),
        }]
    }
}

fn default_media_browser_path() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn list_media_directory_blocking(path: Option<String>) -> Result<MediaBrowserListing, String> {
    let requested = path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_media_browser_path);
    let mut directory = if requested.is_file() {
        requested
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "所选文件没有可浏览的父目录".to_string())?
    } else {
        requested
    };
    if !directory.is_absolute() {
        directory = std::env::current_dir()
            .map_err(|error| format!("无法读取当前目录: {error}"))?
            .join(directory);
    }
    if !directory.is_dir() {
        return Err(format!("目录不存在或无法访问: {}", directory.display()));
    }

    let mut entries = Vec::new();
    for entry in std::fs::read_dir(&directory)
        .map_err(|error| format!("无法读取目录 {}: {error}", directory.display()))?
    {
        let Ok(entry) = entry else {
            continue;
        };
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let is_directory = file_type.is_dir();
        let metadata = entry.metadata().ok();
        let size_bytes = if is_directory {
            None
        } else {
            metadata.as_ref().map(|metadata| metadata.len())
        };
        let modified_time_ms = metadata
            .as_ref()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
            .and_then(|duration| u64::try_from(duration.as_millis()).ok());
        entries.push(MediaBrowserEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            path: entry.path().to_string_lossy().to_string(),
            is_directory,
            size_bytes,
            modified_time_ms,
        });
    }
    entries.sort_by(|left, right| {
        right
            .is_directory
            .cmp(&left.is_directory)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });

    Ok(MediaBrowserListing {
        current_path: directory.to_string_lossy().to_string(),
        parent_path: directory
            .parent()
            .map(|parent| parent.to_string_lossy().to_string()),
        roots: media_browser_roots(),
        entries,
    })
}

#[cfg(target_os = "windows")]
fn media_tree_is_link(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    metadata.file_type().is_symlink()
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(target_os = "windows"))]
fn media_tree_is_link(metadata: &std::fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

const MAX_MEDIA_TREE_ENTRIES: usize = 100_000;

fn collect_media_tree_entries(
    directory: &Path,
    depth: usize,
    entries: &mut Vec<MediaTreeEntry>,
    errors: &mut Vec<String>,
) -> Result<(), String> {
    let directory_entries = match std::fs::read_dir(directory) {
        Ok(value) => value,
        Err(error) => {
            errors.push(format!("无法读取目录 {}: {error}", directory.display()));
            return Ok(());
        }
    };

    let mut children = Vec::new();
    for entry in directory_entries {
        let entry = match entry {
            Ok(value) => value,
            Err(error) => {
                errors.push(format!(
                    "无法读取 {} 中的项目: {error}",
                    directory.display()
                ));
                continue;
            }
        };
        let path = entry.path();
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(value) => value,
            Err(error) => {
                errors.push(format!("无法读取素材属性 {}: {error}", path.display()));
                continue;
            }
        };
        if media_tree_is_link(&metadata) {
            continue;
        }
        children.push((
            entry.file_name().to_string_lossy().to_string(),
            path,
            metadata.is_dir(),
            metadata.is_file().then_some(metadata.len()),
        ));
    }

    children.sort_by(|left, right| {
        right
            .2
            .cmp(&left.2)
            .then_with(|| left.0.to_lowercase().cmp(&right.0.to_lowercase()))
            .then_with(|| left.0.cmp(&right.0))
            .then_with(|| left.1.cmp(&right.1))
    });

    let parent_path = directory.to_string_lossy().to_string();
    for (name, path, is_directory, size_bytes) in children {
        if entries.len() >= MAX_MEDIA_TREE_ENTRIES {
            return Err(format!(
                "目录中的项目超过 {MAX_MEDIA_TREE_ENTRIES} 个，请缩小素材范围"
            ));
        }
        entries.push(MediaTreeEntry {
            name,
            path: path.to_string_lossy().to_string(),
            parent_path: parent_path.clone(),
            is_directory,
            depth,
            size_bytes,
        });
        if is_directory {
            collect_media_tree_entries(&path, depth + 1, entries, errors)?;
        }
    }
    Ok(())
}

fn list_media_tree_blocking(path: String) -> Result<MediaTreeListing, String> {
    let requested = PathBuf::from(path.trim());
    if requested.as_os_str().is_empty() {
        return Err("目录路径不能为空".to_string());
    }
    let root = if requested.is_absolute() {
        requested
    } else {
        std::env::current_dir()
            .map_err(|error| format!("无法读取当前目录: {error}"))?
            .join(requested)
    };
    let metadata = std::fs::symlink_metadata(&root)
        .map_err(|error| format!("无法访问素材 {}: {error}", root.display()))?;
    if media_tree_is_link(&metadata) {
        return Err(format!(
            "为避免循环读取，不展开链接目录: {}",
            root.display()
        ));
    }

    let root_is_directory = metadata.is_dir();
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    if root_is_directory {
        collect_media_tree_entries(&root, 1, &mut entries, &mut errors)?;
    }
    Ok(MediaTreeListing {
        root_path: root.to_string_lossy().to_string(),
        root_is_directory,
        root_size_bytes: metadata.is_file().then_some(metadata.len()),
        entries,
        errors,
    })
}

/// 读取媒体文件原始字节，供前端用 Blob URL 在 <video> 中预览（Tauri 无资产协议时的最佳方案）
fn read_media_file_blocking(path: String) -> Result<Vec<u8>, String> {
    // Only the last-resort Blob preview reads an entire file. Bound even a growing file.
    const LIMIT: u64 = 64 * 1024 * 1024;
    let file = std::fs::File::open(&path).map_err(|e| format!("无法访问文件: {e}"))?;
    let too_large = "文件超过 64 MiB，无法使用内存预览";
    if file.metadata().map_err(|e| e.to_string())?.len() > LIMIT {
        return Err(too_large.into());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err(too_large.into());
    }
    Ok(bytes)
}

fn preview_frame_blocking(path: String, time_sec: f32, max_width: i32) -> Result<Vec<u8>, String> {
    let width = max_width.clamp(160, 1280);
    let output = media_command("ffmpeg")
        .args([
            "-v",
            "error",
            "-ss",
            &time_sec.max(0.0).to_string(),
            "-i",
            &path,
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-threads",
            "1",
            "-vf",
            &format!("scale={width}:-2:force_original_aspect_ratio=decrease"),
            "-q:v",
            "7",
            "-f",
            "image2pipe",
            "-vcodec",
            "mjpeg",
            "pipe:1",
        ])
        .output()
        .map_err(|error| format!("无法启动预览帧提取: {error}"))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            "无法提取预览帧".into()
        } else {
            message
        });
    }
    if output.stdout.is_empty() {
        return Err("预览帧为空".into());
    }
    Ok(output.stdout)
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    if !std::fs::metadata(&path)
        .map_err(|error| format!("无法访问文件: {error}"))?
        .is_file()
    {
        return Err("只能使用系统默认应用打开文件".into());
    }
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("explorer");
        command.arg(&path);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("/usr/bin/open");
        command.arg("--").arg(&path);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(&path);
        command
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法使用系统默认应用打开文件: {error}"))
}

const PROJECT_GITHUB_URL: &str = "https://github.com/AngleNaris/shadowencoder";
const PROJECT_GITHUB_URL_NORMALIZED: &str = "https://github.com/anglenaris/shadowencoder";
fn is_allowed_project_url(url: &str) -> bool {
    let normalized = url.to_ascii_lowercase();
    normalized == PROJECT_GITHUB_URL_NORMALIZED
        || normalized == format!("{PROJECT_GITHUB_URL_NORMALIZED}/")
        || normalized.starts_with(&format!("{PROJECT_GITHUB_URL_NORMALIZED}/releases/"))
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !is_allowed_project_url(&url) {
        return Err("只能打开 ShadowEncoder 官方 GitHub 仓库或 Release 地址".into());
    }
    if url.to_ascii_lowercase().contains("/releases") {
        if let Ok(mgr) = std::env::var("SHADOW_MANAGER_EXE") {
            let mgr_path = PathBuf::from(mgr.trim());
            if mgr_path.is_file() {
                return Command::new(mgr_path)
                    .args(["--product", "shadowencoder"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map(|_| ())
                    .map_err(|error| format!("无法唤起 THE SHADOW Manager: {error}"));
            }
        }
    }
    #[cfg(target_os = "windows")]
    let mut command = media_command("explorer");
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/bin/open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = Command::new("xdg-open");
    command
        .arg(&url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法使用系统浏览器打开地址: {error}"))
}

#[tauri::command]
fn open_output_directory(path: String) -> Result<(), String> {
    let input = PathBuf::from(&path);
    let metadata =
        std::fs::metadata(&input).map_err(|error| format!("无法访问输出位置: {error}"))?;
    let directory = if metadata.is_dir() {
        input
    } else {
        input
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "无法确定输出目录".to_string())?
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("explorer");
        command.arg(&directory);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("/usr/bin/open");
        command.arg("--").arg(&directory);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(&directory);
        command
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开输出目录: {error}"))
}

#[tauri::command]
async fn compose_alpha(
    input: String,
    fps: Option<f32>,
    output_options: Option<OutputOptions>,
    layout: Option<alpha::Layout>,
    format: Option<String>,
    preset: Option<alpha::Preset>,
    window: tauri::Window,
) -> Result<String, String> {
    let _batch = MediaBatch::start(window.label())?;
    run_blocking(move || {
        alpha::compose(input, fps, output_options, layout, format, preset, &window)
    })
    .await
}

#[tauri::command]
async fn screenshot(
    input: String,
    time_sec: f32,
    width: i32,
    height: i32,
    image_format: String,
    quality: i32,
    png_compression: i32,
    crop: Option<(i32, i32, i32, i32)>,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<String, String> {
    let _batch = MediaBatch::start(window.label())?;
    run_blocking(move || {
        screenshot_blocking(
            input,
            time_sec,
            width,
            height,
            image_format,
            quality,
            png_compression,
            crop,
            output_options,
            window,
        )
    })
    .await
}

#[tauri::command]
async fn export_gif(
    input: String,
    start: f32,
    duration: f32,
    fps: f32,
    width: i32,
    height: i32,
    compression: Option<String>,
    crop: Option<(i32, i32, i32, i32)>,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<String, String> {
    let compression = GifCompression::parse(compression.as_deref())?;
    let _batch = MediaBatch::start(window.label())?;
    run_blocking(move || {
        export_gif_blocking(
            input,
            start,
            duration,
            fps,
            width,
            height,
            compression,
            crop,
            output_options,
            window,
        )
    })
    .await
}

#[tauri::command]
async fn export_webp(
    input: String,
    start: f32,
    duration: f32,
    fps: f32,
    width: i32,
    height: i32,
    quality: i32,
    crop: Option<(i32, i32, i32, i32)>,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<String, String> {
    let _batch = MediaBatch::start(window.label())?;
    run_blocking(move || {
        export_webp_blocking(
            input,
            start,
            duration,
            fps,
            width,
            height,
            quality,
            crop,
            output_options,
            window,
        )
    })
    .await
}

#[tauri::command]
async fn export_image_sequence(
    input: String,
    start: f32,
    duration: f32,
    fps: f32,
    width: i32,
    height: i32,
    image_format: String,
    quality: i32,
    png_compression: i32,
    crop: Option<(i32, i32, i32, i32)>,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<String, String> {
    let _batch = MediaBatch::start(window.label())?;
    run_blocking(move || {
        export_image_sequence_blocking(
            input,
            start,
            duration,
            fps,
            width,
            height,
            image_format,
            quality,
            png_compression,
            crop,
            output_options,
            window,
        )
    })
    .await
}

#[tauri::command]
async fn export_segment(
    input: String,
    start: f32,
    duration: f32,
    fps: f32,
    width: i32,
    height: i32,
    out_format: String,
    crop: Option<(i32, i32, i32, i32)>,
    video_codec: String,
    video_profile: String,
    pixel_format: String,
    crf: i32,
    video_bitrate: i32,
    audio_codec: String,
    audio_bitrate: i32,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<String, String> {
    let _batch = MediaBatch::start(window.label())?;
    run_blocking(move || {
        export_segment_blocking(
            input,
            start,
            duration,
            fps,
            width,
            height,
            out_format,
            crop,
            video_codec,
            video_profile,
            pixel_format,
            crf,
            video_bitrate,
            audio_codec,
            audio_bitrate,
            output_options,
            window,
        )
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn transcode(
    paths: Vec<String>,
    video_codec: String,
    video_profile: String,
    crf: i32,
    speed_preset: String,
    tune: String,
    style: i32,
    video_level: String,
    pixel_format: String,
    container: String,
    scale_mode: String,
    scale_edge: i32,
    scale_w: i32,
    scale_h: i32,
    fps: f32,
    video_bitrate: i32,
    maxrate: i32,
    bufsize: i32,
    audio_codec: String,
    audio_profile: String,
    audio_bitrate: i32,
    audio_sample_rate: i32,
    audio_channels: i32,
    unsharp: f64,
    denoise: f64,
    deblock: f64,
    loudnorm: bool,
    audio_only: bool,
    no_audio: bool,
    keep_res: bool,
    rate_mode: String,
    target_file_size_mb: f64,
    two_pass: bool,
    output_options: Option<OutputOptions>,
    preprocessing: Option<workflow_script::ScriptPlan>,
    window: tauri::Window,
) -> Result<TranscodeBatchResult, String> {
    let batch = MediaBatch::start(window.label())?;
    let cancelled = batch.cancelled.clone();
    run_blocking(move || {
        let _batch = batch;
        transcode_blocking(
            paths,
            video_codec,
            video_profile,
            crf,
            speed_preset,
            tune,
            style,
            video_level,
            pixel_format,
            container,
            scale_mode,
            scale_edge,
            scale_w,
            scale_h,
            fps,
            video_bitrate,
            maxrate,
            bufsize,
            audio_codec,
            audio_profile,
            audio_bitrate,
            audio_sample_rate,
            audio_channels,
            unsharp,
            denoise,
            deblock,
            loudnorm,
            audio_only,
            no_audio,
            keep_res,
            rate_mode,
            target_file_size_mb,
            two_pass,
            output_options,
            cancelled,
            preprocessing,
            window,
        )
    })
    .await
}

#[tauri::command]
async fn mix(
    paths: Vec<String>,
    loudnorm_i: f32,
    loudnorm_tp: f32,
    loudnorm_lra: f32,
    compand_threshold: f32,
    compand_gain: f32,
    loudnorm_on: bool,
    compand_on: bool,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<Vec<String>, String> {
    let _batch = MediaBatch::start(window.label())?;
    run_blocking(move || {
        mix_blocking(
            paths,
            loudnorm_i,
            loudnorm_tp,
            loudnorm_lra,
            compand_threshold,
            compand_gain,
            loudnorm_on,
            compand_on,
            output_options,
            window,
        )
    })
    .await
}

#[tauri::command]
async fn check(
    paths: Vec<String>,
    fps_tolerance: f32,
    recursive: bool,
    black_detect: bool,
    expected_width: i32,
    expected_height: i32,
    expected_fps: f32,
    expected_codec: String,
    window: tauri::Window,
) -> Result<CheckSummary, String> {
    let _batch = MediaBatch::start(window.label())?;
    run_blocking(move || {
        check_blocking(
            paths,
            fps_tolerance,
            recursive,
            black_detect,
            expected_width,
            expected_height,
            expected_fps,
            expected_codec,
            window,
        )
    })
    .await
}

#[tauri::command]
async fn get_video_info(path: String) -> Result<Value, String> {
    run_blocking(move || get_video_info_blocking(path)).await
}

#[tauri::command]
async fn pick_path(kind: String) -> Result<Option<String>, String> {
    run_blocking(move || pick_path_blocking(kind)).await
}

#[tauri::command]
async fn list_media_directory(path: Option<String>) -> Result<MediaBrowserListing, String> {
    run_blocking(move || list_media_directory_blocking(path)).await
}

#[tauri::command]
async fn list_media_tree(path: String) -> Result<MediaTreeListing, String> {
    run_blocking(move || list_media_tree_blocking(path)).await
}

#[derive(Serialize)]
struct PathProbe {
    exists: bool,
    is_directory: bool,
}

fn probe_path_blocking(path: &str) -> PathProbe {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => PathProbe {
            exists: true,
            is_directory: metadata.is_dir(),
        },
        Err(_) => PathProbe {
            exists: false,
            is_directory: false,
        },
    }
}

/** 轻量探测路径是否存在及其目录类型（拖放路径归一化用，不递归扫描）。 */
#[tauri::command]
async fn probe_path(path: String) -> Result<PathProbe, String> {
    run_blocking(move || Ok(probe_path_blocking(&path))).await
}

/// 预设导出：rfd 保存对话框选择位置后写入 JSON 文件；用户取消返回 null。
/// （WebView2 会拦截 HTML5 `<a download>`，保存文件必须走原生对话框。）
fn export_presets_blocking(type_: String, data: String) -> Result<Option<String>, String> {
    let path = rfd::FileDialog::new()
        .set_title("导出预设")
        .set_file_name(format!("{type_}-presets.json"))
        .add_filter("JSON", &["json"])
        .save_file();
    let Some(path) = path else {
        return Ok(None);
    };
    std::fs::write(&path, data).map_err(|e| format!("写入预设文件失败: {e}"))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

#[tauri::command]
async fn export_presets(type_: String, data: String) -> Result<Option<String>, String> {
    run_blocking(move || export_presets_blocking(type_, data)).await
}

fn write_workflow_log_blocking(
    directory: String,
    name: String,
    content: String,
) -> Result<String, String> {
    let directory = PathBuf::from(directory.trim());
    if directory.as_os_str().is_empty() {
        return Err("日志输出目录不能为空".into());
    }
    std::fs::create_dir_all(&directory).map_err(|error| format!("创建日志目录失败: {error}"))?;
    let safe_name = sanitize_filename_component(&name);
    let file_name = if safe_name.is_empty() {
        "workflow.log".to_string()
    } else {
        safe_name
    };
    let target = unique_output_path(directory.join(file_name))?;
    let _reservation = OutputPathReservation::for_unique_output(&target, true);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = directory.join(format!(
        ".shadowencoder-log-{}-{stamp}.tmp",
        std::process::id()
    ));
    let mut file =
        std::fs::File::create(&temporary).map_err(|error| format!("创建日志文件失败: {error}"))?;
    file.write_all(content.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|error| {
            let _ = std::fs::remove_file(&temporary);
            format!("写入日志文件失败: {error}")
        })?;
    std::fs::rename(&temporary, &target).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!("提交日志文件失败: {error}")
    })?;
    Ok(target.to_string_lossy().to_string())
}

#[tauri::command]
async fn write_workflow_log(
    directory: String,
    name: String,
    content: String,
) -> Result<String, String> {
    run_blocking(move || write_workflow_log_blocking(directory, name, content)).await
}

#[tauri::command]
async fn list_storage_volumes() -> Result<Vec<StorageVolume>, String> {
    run_blocking(|| Ok(storage_volumes())).await
}

#[tauri::command]
async fn get_storage_volume(path: String) -> Result<StorageVolume, String> {
    run_blocking(move || storage_volume_for_path(path)).await
}

#[tauri::command]
async fn read_media_file(path: String) -> Result<tauri::ipc::Response, String> {
    run_blocking(move || read_media_file_blocking(path)).await.map(tauri::ipc::Response::new)
}

#[tauri::command]
async fn preview_frame(path: String, time_sec: f32, max_width: i32) -> Result<Vec<u8>, String> {
    run_blocking(move || preview_frame_blocking(path, time_sec, max_width)).await
}

fn parse_release_version(tag: &str) -> Result<semver::Version, String> {
    let trimmed = tag.trim();
    let normalized = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    semver::Version::parse(normalized)
        .map_err(|error| format!("Manager 目录版本号无效 ({tag}): {error}"))
}

fn update_check_blocking() -> Result<Value, String> {
    let release = manager_cli(&["catalog", "refresh"])
        .and_then(|_| manager_cli(&["product", "show", "shadowencoder"]))?;
    let product = &release["data"]["product"];
    let latest = parse_release_version(product["version"].as_str().ok_or("Manager 目录缺少版本号")?)?;
    let current = parse_release_version(env!("CARGO_PKG_VERSION"))?;
    Ok(serde_json::json!({
        "current_version": current.to_string(),
        "latest_version": latest.to_string(),
        "update_available": latest > current,
        "notes": product["releaseNotes"].as_str().unwrap_or(""),
        "release_url": format!("{PROJECT_GITHUB_URL}/releases/latest"),
    }))
}

fn manager_cli(args: &[&str]) -> Result<Value, String> {
    let path = PathBuf::from(std::env::var_os("SHADOW_MANAGER_EXE")
        .ok_or("请从 THE SHADOW Manager 启动应用")?)
        .with_file_name(if cfg!(windows) { "shadow-manager.exe" } else { "shadow-manager" });
    if !path.is_absolute() { return Err("Manager 路径无效".into()); }
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let result = cmd.args(args).output().map_err(|e| format!("无法调用 Manager：{e}"))?;
    if !result.status.success() {
        return Err(format!("Manager 操作失败：{}", String::from_utf8_lossy(&result.stderr)));
    }
    serde_json::from_slice(&result.stdout).map_err(|e| format!("Manager 返回格式错误：{e}"))
}

#[tauri::command]
async fn update_check() -> Result<Value, String> {
    run_blocking(update_check_blocking).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcode_startup_reports_frames_until_timestamps_arrive() {
        let lines = ["frame=0", "out_time=N/A", "frame= 7", "out_time_us=N/A", "frame=20"];
        let frames: Vec<_> = lines.iter().filter_map(|s| initial_frame_count(s, 0.0)).collect();
        assert_eq!(frames, [7, 20]);
        assert_eq!(initial_frame_count("frame=30", 0.5), None);
        let context = ProgressContext { file_index: 1, file_count: 15, ..ProgressContext::single() };
        assert!((context.aggregate(0.0) - 100.0 / 15.0).abs() < 0.001);
    }

    #[test]
    fn transcode_startup_stops_blocked_probe() {
        // 只重启这一项测试作为等待中的子进程，不访问素材或启动媒体工具。
        if std::env::var_os("SHADOW_TEST_WAIT_FOR_PROBE").is_some() {
            thread::sleep(Duration::from_secs(5));
            return;
        }
        for (stopped, message) in [(true, "已取消"), (false, "超时")] {
            let child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::transcode_startup_stops_blocked_probe"])
                .env("SHADOW_TEST_WAIT_FOR_PROBE", "1")
                .stdout(Stdio::null())
                .spawn().unwrap();
            let result = wait_for_duration(child, &AtomicBool::new(stopped), Duration::from_millis(60));
            assert!(result.unwrap_err().contains(message));
        }
    }

    #[test]
    fn reads_fps_from_ffmpeg_stats_line() {
        let line = "frame=  125 fps= 24.8 q=23.0 size=128KiB time=00:00:05.00 speed=1x";
        let progress = parse_progress(line, 10.0).unwrap();
        assert_eq!(progress.fps, 24.8);
        assert_eq!(progress.percent, 50.0);
    }

    #[test]
    fn ffmpeg_negative_timestamp_applies_to_the_whole_duration() {
        assert_eq!(parse_time_to_secs("-00:01:02.50"), Some(-62.5));
    }

    #[test]
    fn scale_filter_supports_dimensions_and_orientation_aware_edges() {
        assert_eq!(
            build_scale_filter("dimensions", 0, 1920, 1080, false).as_deref(),
            Some("scale=1920:1080")
        );
        assert_eq!(
            build_scale_filter("longEdge", 1000, 0, 0, false).as_deref(),
            Some("scale=if(gte(iw\\,ih)\\,1000\\,-2):if(gte(iw\\,ih)\\,-2\\,1000)")
        );
        assert_eq!(
            build_scale_filter("shortEdge", 1000, 0, 0, false).as_deref(),
            Some("scale=if(lte(iw\\,ih)\\,1000\\,-2):if(lte(iw\\,ih)\\,-2\\,1000)")
        );
        assert_eq!(build_scale_filter("original", 0, 0, 0, true), None);
    }

    #[test]
    fn still_image_encoding_args_apply_quality_and_png_compression() {
        assert_eq!(still_image_format("jpeg").unwrap(), ("jpg", "mjpeg"));
        assert_eq!(still_image_format("PNG").unwrap(), ("png", "png"));
        assert!(still_image_format("gif").is_err());

        let mut jpeg = Vec::new();
        append_still_image_encoding_args(&mut jpeg, "jpg", 100, 6);
        assert_eq!(jpeg, vec!["-q:v", "2"]);

        let mut webp = Vec::new();
        append_still_image_encoding_args(&mut webp, "webp", 82, 6);
        assert_eq!(webp, vec!["-quality", "82"]);

        let mut png = Vec::new();
        append_still_image_encoding_args(&mut png, "png", 90, 12);
        assert_eq!(png, vec!["-compression_level", "9"]);
    }

    #[test]
    fn release_versions_accept_v_prefix_and_compare_semantically() {
        assert_eq!(
            parse_release_version("v2.2.0").unwrap().to_string(),
            "2.2.0"
        );
        assert!(parse_release_version("2.10.0").unwrap() > parse_release_version("2.9.9").unwrap());
        assert!(parse_release_version("latest").is_err());
    }

    #[test]
    fn browser_url_is_restricted_to_project_releases() {
        assert!(is_allowed_project_url(PROJECT_GITHUB_URL));
        assert!(is_allowed_project_url(
            "https://github.com/AngleNaris/ShadowEncoder/releases/tag/v2.2.0"
        ));
        assert!(!is_allowed_project_url("https://github.com/other/project"));
        assert!(!is_allowed_project_url(
            "https://github.com/AngleNaris/shadowencoder.evil.example/releases/tag/v2.2.0"
        ));
    }

    #[test]
    fn audio_arguments_keep_copy_filter_free_and_encode_loudness_when_requested() {
        let mut copied = Vec::new();
        append_audio_args(&mut copied, "copy", "", 0, 0, 0, true);
        assert_eq!(copied, vec!["-c:a", "copy"]);

        let mut encoded = Vec::new();
        append_audio_args(&mut encoded, "aac", "he-aac", 192, 48_000, 2, true);
        assert!(encoded
            .windows(2)
            .any(|pair| pair == ["-profile:a", "aac_he"]));
        assert!(encoded
            .windows(2)
            .any(|pair| pair == ["-af", "loudnorm=I=-9:TP=0:LRA=7"]));
    }

    fn dit_test_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "shadowencoder-dit-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ))
    }

    fn test_output_options(mode: &str, directory: &Path, name_template: &str) -> OutputOptions {
        OutputOptions {
            mode: mode.to_string(),
            name_template: name_template.to_string(),
            subdirectory: String::new(),
            directory: directory.to_string_lossy().to_string(),
            preset_name: String::new(),
            resolution: String::new(),
            fps_label: String::new(),
            codec_label: String::new(),
            bitrate_label: String::new(),
            unique_name: false,
        }
    }

    #[test]
    fn fixed_rename_uses_the_selected_directory_and_filename_template() {
        let root = dit_test_root("fixed-rename-output");
        let output_root = root.join("exports");
        let input = root.join("source clip.mov");
        let options = test_output_options("fixedRename", &output_root, "{name}_review{suffix}");

        let output =
            resolve_output_path(&input.to_string_lossy(), Some(&options), "_se", "mp4").unwrap();

        assert_eq!(output, output_root.join("sourceclip_review_se.mp4"));
        let mut options = test_output_options("subdirRename", &output_root, "{name}.review");
        options.subdirectory = "nested/exports".into();
        assert_eq!(
            resolve_output_path(&input.to_string_lossy(), Some(&options), "", "mp4").unwrap(),
            root.join("nested/exports/sourceclip.review.mp4")
        );
        options.subdirectory = "../outside".into();
        assert!(resolve_output_path(&input.to_string_lossy(), Some(&options), "", "mp4").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn output_names_preserve_dots_and_encode_labels_in_both_modes() {
        let root = dit_test_root("encode-labels");
        let input = root.join("clip.v2.mov");
        let mut options =
            test_output_options("source", &root, "{name}_{res}_{fps}_{codec}_{bitrate}");
        options.resolution = "1920x1080".into();
        options.fps_label = "25fps".into();
        options.codec_label = "H264".into();
        options.bitrate_label = "CRF23".into();
        let expected = root.join("clip.v2_1920x1080_25fps_H264_CRF23.mp4");
        assert_eq!(
            resolve_output_path(&input.to_string_lossy(), Some(&options), "", "mp4").unwrap(),
            expected
        );
        options.mode = "rename".into();
        assert_eq!(
            resolve_output_path(&input.to_string_lossy(), Some(&options), "", "mp4").unwrap(),
            expected
        );
        options.name_template = "{name}.{ext}".into();
        assert_eq!(
            resolve_output_path(&input.to_string_lossy(), Some(&options), "", "mp4").unwrap(),
            root.join("clip.v2.mp4")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn media_outputs_avoid_collisions_and_only_remove_own_partial_files() {
        let dir = dit_test_root("media-output");
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("movie.mp4");
        std::fs::write(&target, b"original").unwrap();
        let mut first = MediaOutput::claim(target.clone(), None).unwrap();
        assert_eq!(Path::new(&first.path), dir.join("movie_2.mp4"));
        let mut second = MediaOutput::claim(target.clone(), None).unwrap();
        assert_ne!(first.path, second.path);
        assert!(second.finish().is_err());
        std::fs::write(&second.path, b"partial").unwrap();
        let abandoned = second.path.clone();
        drop(second);
        assert!(!Path::new(&abandoned).exists());
        assert!(!reserved_output_paths().lock().unwrap().contains(&output_reservation_key(Path::new(&abandoned))));
        std::fs::write(&first.path, b"complete").unwrap();
        first.finish().unwrap();
        drop(first);
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        assert_eq!(std::fs::read(dir.join("movie_2.mp4")).unwrap(), b"complete");
        let options = test_output_options("source", &dir, "");
        let mut reserved = options;
        reserved.unique_name = true;
        let raced = unique_output_path(dir.join("race.gif")).unwrap();
        std::fs::write(&raced, b"external").unwrap();
        assert!(MediaOutput::claim(raced.clone(), Some(&reserved)).is_err());
        assert_eq!(std::fs::read(raced).unwrap(), b"external");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn media_batch_stop_survives_parallel_branches_and_expires_on_last_exit() {
        let key = "parallel-test";
        let a = MediaBatch::start(key).unwrap();
        let b = MediaBatch::start(key).unwrap();
        assert!(MediaBatch::cancel(key).unwrap());
        assert!(a.cancelled.load(Ordering::Relaxed));
        drop(a);
        assert!(MediaBatch::check(key).is_err());
        assert!(MediaBatch::start(key).is_err());
        assert!(b.cancelled.load(Ordering::Relaxed));
        drop(b);
        assert!(!MediaBatch::cancel(key).unwrap());
        let next = MediaBatch::start(key).unwrap();
        assert!(!next.cancelled.load(Ordering::Relaxed));
    }

    #[test]
    fn media_tool_versions_reject_legacy_wrappers_and_wrong_programs() {
        assert_eq!(parse_media_major("ffmpeg version N-55702-g920046a", "ffmpeg"), None);
        assert_eq!(parse_media_major("ffmpeg version 9.0", "ffprobe"), None);
        assert_eq!(parse_media_major("ffprobe version 8.1-essentials_build", "ffprobe"), Some(8));
        assert_eq!(parse_media_major("ffmpeg version 9.0", "ffmpeg"), Some(9));
    }

    #[test]
    fn media_preview_reads_exact_bytes_and_rejects_large_fallbacks() {
        let path = dit_test_root("blob");
        std::fs::write(&path, [0, 128, 255]).unwrap();
        let name = path.to_string_lossy().to_string();
        assert_eq!(read_media_file_blocking(name.clone()).unwrap(), [0, 128, 255]);
        std::fs::File::create(&path).unwrap().set_len(64 * 1024 * 1024 + 1).unwrap();
        assert!(read_media_file_blocking(name).unwrap_err().contains("64 MiB"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn black_frames_ignore_leading_and_trailing_runs() {
        let mut frames = BlackFrames::default();
        for value in [100, 98, 99, 100, 0, 100] {
            frames.observe(&format!("frame:0 pblack:{value} pts:0"));
        }
        assert_eq!(frames.internal, 2);
    }

    #[cfg(windows)]
    #[test]
    fn media_tools_mux_probe_detect_and_stop_real_processes() {
        for name in ["ffmpeg", "ffprobe"] {
            let path = resolve_media_program(name);
            assert!(path.is_absolute() && media_tool_major(&path, name).unwrap() == 9);
        }
        let dir = dit_test_root("mux");
        std::fs::create_dir_all(&dir).unwrap();
        for extension in ["mkv", "ts"] {
            let mut file = MediaOutput::claim(dir.join(format!("sample.{extension}")), None).unwrap();
            let output = media_command("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i",
                    "color=white:s=64x48:r=5:d=1", "-vf", "drawbox=color=black:t=fill:enable=eq(n\\,2)",
                    "-c:v", "libx264", &file.path]).output().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            file.finish().unwrap();
            let probe = media_command("ffprobe")
                .args(["-v", "error", "-show_entries", "format=format_name", &file.path])
                .output().unwrap();
            let expected = if extension == "ts" { "mpegts" } else { "matroska" };
            assert!(String::from_utf8_lossy(&probe.stdout).contains(expected));
            let scan = media_command("ffmpeg").args(black_frame_args(&file.path)).output().unwrap();
            let mut frames = BlackFrames::default();
            for line in String::from_utf8_lossy(&scan.stderr).lines() {
                frames.observe(line);
            }
            assert_eq!(frames.internal, 1);
        }
        std::fs::remove_dir_all(dir).unwrap();

        let key = "stop-process-test";
        let child = media_command("ffmpeg")
            .args(["-nostdin", "-re", "-f", "lavfi", "-i", "color=d=5", "-f", "null", "-"])
            .stderr(Stdio::null()).spawn().unwrap();
        let active = Arc::new(Mutex::new(Some(child)));
        register_active_ffmpeg(key, 1, active.clone()).unwrap();
        assert_eq!(stop_active_ffmpeg("different-window").unwrap(), 0);
        assert_eq!(stop_active_ffmpeg(key).unwrap(), 1);
        let status = active.lock().unwrap().take().unwrap().wait().unwrap();
        assert!(!status.success());
        remove_active_ffmpeg(key, 1).unwrap();
        assert_eq!(stop_active_ffmpeg(key).unwrap(), 0);
    }

    #[test]
    fn transcode_without_a_preset_uses_a_unique_plain_filename() {
        let root = dit_test_root("transcode-plain-output");
        std::fs::create_dir_all(&root).unwrap();
        let input = root.join("sourceclip.mp4");
        std::fs::write(&input, b"source").unwrap();
        let mut options = test_output_options("source", &root, "");
        options.unique_name = true;

        let output =
            resolve_output_path(&input.to_string_lossy(), Some(&options), "", "mp4").unwrap();

        assert_eq!(output, root.join("sourceclip_2.mp4"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sequence_directories_never_reuse_an_existing_material_folder() {
        let root = dit_test_root("sequence-directory");
        let first = root.join("clip.v1_frames");
        std::fs::create_dir_all(&first).unwrap();

        assert_eq!(
            unique_output_directory(first).unwrap(),
            root.join("clip.v1_frames_2")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn dit_temp_files(path: &Path) -> Vec<PathBuf> {
        if !path.exists() {
            return Vec::new();
        }
        std::fs::read_dir(path)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|entry| {
                entry
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.contains(".shadowencoder-part-"))
            })
            .collect()
    }

    #[test]
    fn dit_copy_core_copies_and_verifies_real_file() {
        let root = dit_test_root("copy-core");
        let source = root.join("source.mov");
        let target = root.join("backup").join("source.mov");
        std::fs::create_dir_all(&root).unwrap();
        let content = vec![0x5au8; 2 * 1024 * 1024 + 37];
        std::fs::write(&source, &content).unwrap();
        let cancelled = AtomicBool::new(false);
        let mut progress = Vec::new();

        copy_dit_file_core(
            &source,
            &target,
            true,
            &cancelled,
            ProgressContext::single(),
            |percent| progress.push(percent),
        )
        .unwrap();

        assert_eq!(std::fs::read(&target).unwrap(), content);
        assert!(!progress.is_empty());
        assert!(progress.windows(2).all(|values| values[0] <= values[1]));
        assert!((progress.last().copied().unwrap_or_default() - 100.0).abs() < f32::EPSILON);
        assert!(dit_temp_files(target.parent().unwrap()).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dit_copy_core_cancellation_removes_partial_file() {
        let root = dit_test_root("copy-cancel");
        let source = root.join("source.mov");
        let target = root.join("backup").join("source.mov");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&source, vec![0x3cu8; 3 * 1024 * 1024]).unwrap();
        let cancelled = AtomicBool::new(false);

        let error = copy_dit_file_core(
            &source,
            &target,
            true,
            &cancelled,
            ProgressContext::single(),
            |_| cancelled.store(true, Ordering::Relaxed),
        )
        .unwrap_err();

        assert_eq!(error, "任务已取消");
        assert!(!target.exists());
        assert!(dit_temp_files(target.parent().unwrap()).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dit_copy_core_refuses_to_overwrite_existing_target() {
        let root = dit_test_root("copy-existing");
        let source = root.join("source.mov");
        let target = root.join("backup").join("source.mov");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&source, b"new-content").unwrap();
        std::fs::write(&target, b"existing-content").unwrap();
        let cancelled = AtomicBool::new(false);

        let error = copy_dit_file_core(
            &source,
            &target,
            false,
            &cancelled,
            ProgressContext::single(),
            |_| {},
        )
        .unwrap_err();

        assert!(error.starts_with("目标在准备复制后被其他操作占用:"));
        assert_eq!(std::fs::read(&target).unwrap(), b"existing-content");
        assert!(dit_temp_files(target.parent().unwrap()).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dit_filters_media_extensions_and_minimum_size() {
        let root = dit_test_root("filters");
        std::fs::create_dir_all(&root).unwrap();
        let movie = root.join("CLIP.MOV");
        let note = root.join("notes.txt");
        std::fs::write(&movie, b"media").unwrap();
        std::fs::write(&note, b"notes").unwrap();
        let movie_metadata = std::fs::metadata(&movie).unwrap();
        let note_metadata = std::fs::metadata(&note).unwrap();
        let no_extensions = std::collections::HashSet::new();
        let mov_only = normalized_extensions(&[".MOV".to_string()]);

        assert!(dit_file_matches(
            &movie,
            &movie_metadata,
            &no_extensions,
            None,
            true
        ));
        assert!(!dit_file_matches(
            &note,
            &note_metadata,
            &no_extensions,
            None,
            true
        ));
        assert!(dit_file_matches(
            &movie,
            &movie_metadata,
            &mov_only,
            None,
            false
        ));
        assert!(!dit_file_matches(
            &note,
            &note_metadata,
            &mov_only,
            None,
            false
        ));
        assert!(!dit_file_matches(
            &movie,
            &movie_metadata,
            &no_extensions,
            Some(6),
            false
        ));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn media_queues_skip_unsupported_files_before_counting() {
        let root = dit_test_root("media-queue-filter");
        std::fs::create_dir_all(&root).unwrap();
        let movie = root.join("clip.MOV");
        let audio = root.join("sound.WAV");
        let log = root.join("camera.log");
        let xml = root.join("metadata.xml");
        std::fs::write(&movie, b"movie").unwrap();
        std::fs::write(&audio, b"audio").unwrap();
        std::fs::write(&log, b"log").unwrap();
        std::fs::write(&xml, b"xml").unwrap();

        let transcode = expand_inputs(
            &[root.to_string_lossy().to_string()],
            false,
            InputMediaKind::AudioVisual,
        );
        assert_eq!(transcode.files.len(), 2);
        assert!(transcode
            .files
            .contains(&movie.to_string_lossy().to_string()));
        assert!(transcode
            .files
            .contains(&audio.to_string_lossy().to_string()));
        assert_eq!(transcode.skipped, 2);

        let video = expand_inputs(
            &[
                movie.to_string_lossy().to_string(),
                audio.to_string_lossy().to_string(),
                log.to_string_lossy().to_string(),
                xml.to_string_lossy().to_string(),
            ],
            false,
            InputMediaKind::Video,
        );
        assert_eq!(video.files, vec![movie.to_string_lossy().to_string()]);
        assert_eq!(video.skipped, 3);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dit_filename_template_preserves_source_extension() {
        let source = Path::new("clip.mov");
        assert_eq!(
            render_dit_filename(source, "{name}_{index}", 7).unwrap(),
            "clip_0007.mov"
        );
        assert_eq!(
            render_dit_filename(source, "A001_{name}.{ext}", 1).unwrap(),
            "A001_clip.mov"
        );
        assert_eq!(
            render_dit_filename(source, "{name}.mp4", 1).unwrap(),
            "clip.mov"
        );
        assert_eq!(render_dit_filename(source, "", 1).unwrap(), "clip.mov");
    }

    #[test]
    fn dit_directory_root_is_preserved_and_nested_structure_can_flatten() {
        let source = DitSourceFile {
            path: PathBuf::from("CARD_A/DCIM/100MEDIA/clip.mov"),
            relative_path: PathBuf::from("DCIM/100MEDIA/clip.mov"),
            source_root_name: Some("CARD_A".to_string()),
            source_root_index: 3,
        };

        assert_eq!(
            dit_relative_parent(&source, "", false).unwrap(),
            PathBuf::from("CARD_A/DCIM/100MEDIA")
        );
        assert_eq!(
            dit_relative_parent(&source, "", true).unwrap(),
            PathBuf::from("CARD_A")
        );
        assert_eq!(
            dit_relative_parent(&source, "ROLL_{name}_{index}", false).unwrap(),
            PathBuf::from("ROLL_CARD_A_0003/DCIM/100MEDIA")
        );
    }

    #[test]
    fn dit_conflict_template_has_configurable_and_automatic_indices() {
        let source = Path::new("clip.mov");
        assert_eq!(
            render_dit_conflict_filename(source, "{name}_duplicate_{index}.{ext}", 2).unwrap(),
            "clip_duplicate_2.mov"
        );
        assert_eq!(
            render_dit_conflict_filename(source, "{name}.{ext}", 3).unwrap(),
            "clip_3.mov"
        );
        assert_eq!(
            render_dit_conflict_filename(source, "{name}_{index}.mp4", 3).unwrap(),
            "clip_3.mov"
        );
        assert_eq!(
            render_dit_conflict_filename(source, "", 4).unwrap(),
            "clip_4.mov"
        );
    }

    #[test]
    fn dit_conflicts_reuse_identical_files_and_route_different_files() {
        let root = dit_test_root("conflicts");
        let destination = root.join("backup");
        std::fs::create_dir_all(&destination).unwrap();
        let source = root.join("clip.mov");
        std::fs::write(&source, b"source-content").unwrap();
        let base = destination.join("clip.mov");
        std::fs::write(&base, b"different-content").unwrap();
        let cancelled = AtomicBool::new(false);

        let mut claimed = std::collections::HashSet::new();
        let mut source_digest = None;
        match resolve_dit_target(
            &source,
            &destination,
            Path::new(""),
            "clip.mov",
            "rename",
            "{name}_{index}.{ext}",
            None,
            true,
            &mut claimed,
            &cancelled,
            &mut source_digest,
        )
        .unwrap()
        {
            DitTargetResolution::Copy(path) => assert_eq!(path, destination.join("clip_2.mov")),
            DitTargetResolution::Reuse(_) => panic!("不同内容不应复用已有文件"),
        }

        let identical_destination = root.join("identical");
        std::fs::create_dir_all(&identical_destination).unwrap();
        let identical = identical_destination.join("clip.mov");
        std::fs::write(&identical, b"source-content").unwrap();
        let mut claimed = std::collections::HashSet::new();
        let mut source_digest = None;
        match resolve_dit_target(
            &source,
            &identical_destination,
            Path::new(""),
            "clip.mov",
            "rename",
            "{name}_{index}.{ext}",
            None,
            true,
            &mut claimed,
            &cancelled,
            &mut source_digest,
        )
        .unwrap()
        {
            DitTargetResolution::Reuse(path) => assert_eq!(path, identical),
            DitTargetResolution::Copy(_) => panic!("相同内容应复用已有文件"),
        }

        let conflict_destination = root.join("subdirectory");
        let conflict_folder = conflict_destination.join("Conflicts");
        std::fs::create_dir_all(&conflict_folder).unwrap();
        std::fs::write(conflict_destination.join("clip.mov"), b"first-conflict").unwrap();
        std::fs::write(conflict_folder.join("clip.mov"), b"second-conflict").unwrap();
        let mut claimed = std::collections::HashSet::new();
        let mut source_digest = None;
        match resolve_dit_target(
            &source,
            &conflict_destination,
            Path::new(""),
            "clip.mov",
            "subdirectory",
            "{name}_{index}.{ext}",
            Some("Conflicts"),
            true,
            &mut claimed,
            &cancelled,
            &mut source_digest,
        )
        .unwrap()
        {
            DitTargetResolution::Copy(path) => {
                assert_eq!(path, conflict_folder.join("clip_2.mov"));
            }
            DitTargetResolution::Reuse(_) => panic!("不同内容不应复用冲突目录中的文件"),
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn media_tree_lists_nested_files_and_empty_directories() {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "shadowencoder-media-tree-{}-{suffix}",
            std::process::id()
        ));
        let shots = root.join("shots");
        let empty = root.join("empty");
        std::fs::create_dir_all(&shots).expect("create nested directory");
        std::fs::create_dir_all(&empty).expect("create empty directory");
        std::fs::write(root.join("keep.wav"), b"audio").expect("write root file");
        std::fs::write(shots.join("a.mov"), b"video").expect("write nested file");

        let listing = list_media_tree_blocking(root.to_string_lossy().to_string())
            .expect("list temporary media tree");
        assert!(listing.root_is_directory);
        assert!(listing.errors.is_empty());
        assert!(listing.entries.iter().any(|entry| {
            entry.path == empty.to_string_lossy() && entry.is_directory && entry.depth == 1
        }));
        assert!(listing.entries.iter().any(|entry| {
            entry.path == shots.join("a.mov").to_string_lossy()
                && !entry.is_directory
                && entry.parent_path == shots.to_string_lossy()
                && entry.depth == 2
        }));

        std::fs::remove_dir_all(root).expect("remove temporary media tree");
    }

    #[test]
    fn crop_is_clamped_to_input_dimensions() {
        assert_eq!(
            clamp_crop_to_dimensions(Some((108, 32, 1172, 1590)), (1280, 720)),
            Some((108, 32, 1172, 688))
        );
        assert_eq!(
            clamp_crop_to_dimensions(Some((-20, 700, 400, 100)), (1280, 720)),
            Some((0, 700, 400, 20))
        );
    }

    #[test]
    fn probe_dimensions_follow_display_rotation() {
        let probe = serde_json::json!({
            "streams": [{
                "codec_type": "video",
                "width": 1280,
                "height": 720,
                "side_data_list": [{ "rotation": -90 }]
            }]
        });
        assert_eq!(display_dimensions_from_probe(&probe), Some((720, 1280)));
    }

    #[test]
    fn check_codec_comparison_uses_stream_format_instead_of_encoder_implementation() {
        assert_eq!(expected_video_codec_name("libx264"), Some("h264"));
        assert_eq!(expected_video_codec_name("h264_nvenc"), Some("h264"));
        assert_eq!(expected_video_codec_name("libx265"), Some("hevc"));
        assert_eq!(expected_video_codec_name("hevc_qsv"), Some("hevc"));
        assert_eq!(expected_video_codec_name("libsvtav1"), Some("av1"));
        assert_eq!(expected_video_codec_name("libvpx-vp9"), Some("vp9"));
        assert_eq!(expected_video_codec_name("prores"), Some("prores"));
        assert_eq!(expected_video_codec_name("copy"), None);
        assert_eq!(video_codec_label("h264"), "H.264");
        assert_ne!(expected_video_codec_name("hevc_nvenc"), Some("h264"));
    }

    #[test]
    fn segment_mp4_uses_compatible_h264_and_aac_defaults() {
        assert_eq!(
            segment_video_args("mp4", "", "", "", 0, 0),
            vec![
                "-c:v",
                "libx264",
                "-profile:v",
                "main",
                "-pix_fmt",
                "yuv420p"
            ]
        );
        assert_eq!(
            segment_audio_args("mp4", "", 0),
            vec!["-c:a", "aac", "-b:a", "192k"]
        );
    }

    #[test]
    fn segment_prores_preset_is_normalized_without_crf() {
        assert_eq!(
            segment_video_args("mov", "prores", "422hq", "yuv422p10le", 23, 0),
            vec![
                "-c:v",
                "prores_ks",
                "-profile:v",
                "hq",
                "-pix_fmt",
                "yuv422p10le"
            ]
        );
        assert_eq!(
            segment_audio_args("mov", "pcm_s16le", 192),
            vec!["-c:a", "pcm_s16le"]
        );
    }

    #[test]
    fn encoder_rate_control_uses_codec_specific_quality_flags() {
        let mut nvenc = Vec::new();
        append_video_rate_control(&mut nvenc, "hevc_nvenc", "crf", 21, 0, 0, 0);
        assert_eq!(nvenc, ["-cq", "21", "-b:v", "0"]);
        assert!(!nvenc.iter().any(|value| value == "2000k"));

        let mut qsv = Vec::new();
        append_video_rate_control(&mut qsv, "hevc_qsv", "crf", 24, 0, 0, 0);
        assert_eq!(qsv, ["-global_quality", "24"]);

        let mut prores = Vec::new();
        append_video_rate_control(&mut prores, "prores", "crf", 23, 0, 0, 0);
        assert!(prores.is_empty());
        append_video_profile(&mut prores, "prores", "4444");
        assert_eq!(prores, ["-profile:v", "4"]);
    }

    #[test]
    fn ffmpeg_error_summary_prefers_the_actionable_diagnostic() {
        let lines = VecDeque::from([
            "[mp4 @ 0001] Could not find tag for codec pcm_s24le".to_string(),
            "Error initializing the output stream".to_string(),
            "Conversion failed!".to_string(),
        ]);
        let summary = summarize_ffmpeg_stderr(&lines);
        assert!(summary.contains("pcm_s24le"));
        assert!(summary.contains("Error initializing"));
        assert!(!summary.contains("Conversion failed!"));
    }

    #[test]
    fn gif_palette_pass_outputs_only_the_palette() {
        assert_eq!(
            gif_palette_filter("scale=480:270:flags=lanczos,format=rgba", 15.0, GifCompression::Optimized),
            "scale=480:270:flags=lanczos,format=rgba,fps=15,palettegen=max_colors=256:reserve_transparent=1:stats_mode=full"
        );
    }

    #[test]
    fn gif_render_pass_consumes_the_palette_input() {
        assert_eq!(
            gif_render_filter("scale=480:270:flags=lanczos,format=rgba", 15.0, GifCompression::Optimized),
            "[0:v]scale=480:270:flags=lanczos,format=rgba,fps=15[frames];[frames][1:v]paletteuse=dither=sierra2_4a:diff_mode=rectangle:alpha_threshold=128"
        );
    }

    #[test]
    fn gif_compression_modes_change_palette_and_dither() {
        assert!(
            gif_palette_filter("format=rgba", 12.0, GifCompression::Compact)
                .contains("max_colors=192:reserve_transparent=1:stats_mode=diff")
        );
        assert!(
            gif_render_filter("format=rgba", 12.0, GifCompression::Compact)
                .contains("dither=bayer:bayer_scale=3:diff_mode=rectangle:alpha_threshold=128")
        );
        assert!(
            gif_palette_filter("format=rgba", 12.0, GifCompression::Aggressive)
                .contains("max_colors=128:reserve_transparent=1:stats_mode=diff")
        );
        assert!(
            gif_render_filter("format=rgba", 12.0, GifCompression::Aggressive)
                .contains("dither=bayer:bayer_scale=5:diff_mode=rectangle:alpha_threshold=128")
        );
    }

    #[test]
    fn gifski_compression_modes_use_distinct_quality_budgets() {
        assert_eq!(GifCompression::Optimized.gifski_quality(), (70, 70, 70));
        assert_eq!(GifCompression::Compact.gifski_quality(), (60, 60, 60));
        assert_eq!(GifCompression::Aggressive.gifski_quality(), (50, 40, 50));
    }

    #[test]
    fn gif_compression_rejects_unknown_values() {
        assert_eq!(GifCompression::parse(None), Ok(GifCompression::Optimized));
        assert_eq!(
            GifCompression::parse(Some("quality")),
            Ok(GifCompression::Optimized)
        );
        assert_eq!(
            GifCompression::parse(Some("smallest")),
            Ok(GifCompression::Aggressive)
        );
        assert!(GifCompression::parse(Some("unknown")).is_err());
    }

    #[test]
    fn gifski_encodes_transparent_rgba_frames() {
        let path = std::env::temp_dir().join(format!(
            "shadowencoder-gifski-alpha-test-{}.gif",
            std::process::id()
        ));
        let settings = gifski::Settings {
            width: None,
            height: None,
            quality: 60,
            fast: false,
            repeat: gifski::Repeat::Infinite,
        };
        let (collector, mut writer) = gifski::new(settings).expect("create gifski pipeline");
        #[allow(deprecated)]
        writer.set_lossy_quality(60);
        let output = std::fs::File::create(&path).expect("create temporary GIF");
        let writer_thread = thread::spawn(move || {
            writer
                .write(output, &mut gifski::progress::NoProgress {})
                .expect("encode GIF")
        });
        for index in 0..2 {
            let mut pixels = vec![gifski::collector::RGBA8::new(0, 0, 0, 0); 16];
            pixels[index] = gifski::collector::RGBA8::new(255, 32, 64, 255);
            collector
                .add_frame_rgba(
                    index,
                    gifski::collector::ImgVec::new(pixels, 4, 4),
                    index as f64 / 10.0,
                )
                .expect("submit transparent frame");
        }
        drop(collector);
        writer_thread.join().expect("join gifski writer");

        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::Indexed);
        let mut decoder = options
            .read_info(std::fs::File::open(&path).expect("open encoded GIF"))
            .expect("decode GIF header");
        let frame = decoder
            .read_next_frame()
            .expect("decode first GIF frame")
            .expect("GIF contains a frame");
        assert!(frame.transparent.is_some());
        std::fs::remove_file(path).expect("remove temporary GIF");
    }
}

#[tauri::command]
fn agent_request(
    app: tauri::AppHandle,
    service: tauri::State<'_, shadowencoder_agent_core::AgentService>,
    request: shadowencoder_agent_protocol::AgentRequest,
) -> shadowencoder_agent_protocol::AgentResponse {
    let actor = request.actor.clone();
    let response = service.handle(request);
    if let Some(receipt) = &response.receipt {
        let event = shadowencoder_agent_protocol::AgentStateChanged {
            actor,
            receipt: receipt.clone(),
        };
        if let Err(error) = app.emit(shadowencoder_agent_protocol::AGENT_EVENT_NAME, event) {
            eprintln!("[shadowencoder-agent] GUI 事件发送失败: {error}");
        }
    }
    response
}

#[cfg(not(target_os = "macos"))]
fn probe_media_tool_major_9(name: &str) -> bool {
    media_tool_major(&resolve_media_program(name), name) == Some(9)
}

fn media_tool_major(candidate: &Path, name: &str) -> Option<u32> {
    if !candidate.is_file() {
        return None;
    }
    let mut cmd = Command::new(candidate);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let output = cmd.arg("-version").stdin(Stdio::null()).output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_media_major(&String::from_utf8_lossy(&output.stdout), name)
}

fn parse_media_major(text: &str, name: &str) -> Option<u32> {
    text.lines().next()?.strip_prefix(&format!("{name} version "))?
        .split('.').next()?.parse().ok()
}

#[cfg(target_os = "windows")]
fn probe_libmpv_loadable(dir: &Path) -> bool {
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

    let dll = dir.join("libmpv-2.dll");
    if !dll.is_file() {
        return false;
    }
    let wide: Vec<u16> = dll
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = LoadLibraryW(wide.as_ptr());
        if handle.is_null() {
            return false;
        }
        FreeLibrary(handle);
        true
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn probe_libmpv_loadable(_dir: &Path) -> bool {
    true
}

fn resolve_shadow_standard_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    let appdata = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
    #[cfg(not(target_os = "macos"))]
    let appdata = PathBuf::from(std::env::var_os("APPDATA")?);
    Some(appdata.join("THE SHADOW").join("ShadowEncoder"))
}

fn handle_shadow_probe_cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let is_version = args.iter().any(|a| a == "--shadow-version");
    let is_self_test = args.iter().any(|a| a == "--shadow-self-test");
    if !is_version && !is_self_test {
        return None;
    }

    let version = env!("CARGO_PKG_VERSION");
    if is_version && !is_self_test {
        let payload = serde_json::json!({
            "schemaVersion": 1,
            "productId": "shadowencoder",
            "version": version,
            "ok": true,
            "checks": [
                { "id": "version", "ok": true }
            ]
        });
        println!("{payload}");
        return Some(0);
    }

    #[cfg(target_os = "macos")]
    return Some(macos::self_test(version));

    #[cfg(not(target_os = "macos"))]
    {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));

        let custom_protocol_ok = cfg!(feature = "custom-protocol");
        let ffmpeg_ok = probe_media_tool_major_9("ffmpeg");
        let ffprobe_ok = probe_media_tool_major_9("ffprobe");
        let cli_ok = exe_dir.join("shadowencoder-cli.exe").is_file();
        let libmpv_ok = probe_libmpv_loadable(&exe_dir);
        let data_dir_ok = resolve_shadow_standard_data_dir()
            .map(|d| std::fs::create_dir_all(&d).is_ok())
            .unwrap_or(false);

        let all_ok = custom_protocol_ok && ffmpeg_ok && ffprobe_ok && cli_ok && libmpv_ok && data_dir_ok;
        let payload = serde_json::json!({
            "schemaVersion": 1,
            "productId": "shadowencoder",
            "version": version,
            "ok": all_ok,
            "checks": [
                { "id": "custom-protocol", "ok": custom_protocol_ok },
                { "id": "ffmpeg", "ok": ffmpeg_ok },
                { "id": "ffprobe", "ok": ffprobe_ok },
                { "id": "cli", "ok": cli_ok },
                { "id": "libmpv", "ok": libmpv_ok },
                { "id": "data-dir", "ok": data_dir_ok }
            ]
        });
        println!("{payload}");
        Some(if all_ok { 0 } else { 1 })
    }
}

fn main() {
    if let Some(code) = handle_shadow_probe_cli() {
        std::process::exit(code);
    }

    #[cfg(all(windows, not(debug_assertions)))]
    if std::env::var("SHADOW_MANAGED_PRODUCT_ID").as_deref() != Ok("shadowencoder") || media_pair().is_none() {
        rfd::MessageDialog::new().set_title("ShadowEncoder")
            .set_description("请在 THE SHADOW Manager 的运行环境中安装或修复 FFmpeg 9，再从 Manager 启动 ShadowEncoder。")
            .show();
        std::process::exit(1);
    }
    let builder = tauri::Builder::default();
    #[cfg(not(target_os = "macos"))]
    let builder = builder.manage(mpv_player::MpvState::default());
    builder
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let _ = cancel_window_tasks(window.clone());
            }
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            macos::set_dock_icon()?;
            #[cfg(windows)]
            let legacy = PathBuf::from(std::env::var_os("APPDATA")
                .ok_or_else(|| std::io::Error::other("缺少 APPDATA"))?).join("com.shadowencoder.app");
            #[cfg(not(windows))]
            let legacy = app.path().app_data_dir()?;
            let dir = if cfg!(debug_assertions) {
                legacy.with_file_name("com.shadowencoder.app.dev")
            } else {
                resolve_shadow_standard_data_dir().unwrap_or_else(|| legacy.clone())
            };
            let db = "shadowencoder-agent.sqlite3";
            let agent_service = shadowencoder_agent_core::AgentService::open(dir.join(db))
                .map_err(std::io::Error::other)?;
            if !cfg!(debug_assertions) && dir != legacy {
                agent_service.import_legacy(&legacy.join(db), &dir.join("backups"))
                    .map_err(std::io::Error::other)?;
            }
            app.manage(agent_service.clone());
            agent_ipc::start(agent_service, app.handle().clone()).map_err(std::io::Error::other)?;

            #[cfg(target_os = "windows")]
            {
                let window = app
                    .get_webview_window("main")
                    .ok_or_else(|| std::io::Error::other("找不到主窗口，无法安装 GPU 播放表面"))?;
                app.state::<mpv_player::MpvState>()
                    .install_gpu_surface(window)
                    .map_err(std::io::Error::other)?;
            }
            #[cfg(target_os = "linux")]
            if let Some(window) = app.get_webview_window("main") {
                if let Err(error) = app
                    .state::<mpv_player::MpvState>()
                    .install_gpu_surface(window)
                {
                    eprintln!("[shadowencoder-mpv] GPU surface unavailable: {error}");
                }
            }
            #[cfg(all(debug_assertions, any(target_os = "linux", target_os = "windows")))]
            if let Ok(path) = std::env::var("SHADOWENCODER_MPV_GPU_SMOKE_FILE") {
                app.state::<mpv_player::MpvState>().run_gpu_smoke(path);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            #[cfg(windows)]
            ai::manager::model_status,
            #[cfg(windows)]
            ai::manager::model_change_dir,
            #[cfg(windows)]
            ai::manager::model_action,
            #[cfg(windows)]
            #[cfg(windows)]
            upscale::upscale_status,
            #[cfg(windows)]
            upscale::upscale_run,
            compose_alpha,
            alpha::decompose_alpha,
            alpha::alpha_capabilities,
            #[cfg(windows)]
            matting::matting_status,
            #[cfg(windows)]
            matting::matting_models,
            #[cfg(windows)]
            matting::matting_download,
            #[cfg(windows)]
            matting::matting_preview_frame,
            #[cfg(windows)]
            matting::matting_run,
            screenshot,
            export_gif,
            export_webp,
            export_image_sequence,
            export_segment,
            transcode,
            mix,
            check,
            quality::scan_quality,
            #[cfg(windows)]
            quality::quality_component,
            dit_backup,
            get_video_info,
            pick_path,
            list_media_directory,
            list_media_tree,
            probe_path,
            export_presets,
            write_workflow_log,
            list_storage_volumes,
            get_storage_volume,
            read_media_file,
            preview_frame,
            open_path,
            open_url,
            open_output_directory,
            update_check,
            cancel_ffmpeg,
            agent_request,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_init,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_destroy,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_load,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_play,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_pause,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_toggle,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_seek,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_step,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_set_volume,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_status,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_frame,
            #[cfg(not(target_os = "macos"))]
            mpv_player::player_set_surface,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
