//! Native, local-only Windows matting.
mod engine;
mod models;
mod nut;
mod video;

use crate::{alpha, OutputOptions};
use ort::session::RunOptions;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use tauri::{Emitter, Manager};

type Result<T> = std::result::Result<T, String>;
type ChildHandle = Arc<Mutex<Child>>;

struct Job {
    stop: AtomicBool,
    opts: Mutex<Option<Arc<RunOptions>>>,
    children: Mutex<Vec<Weak<Mutex<Child>>>>,
}
impl Job {
    fn new() -> Self {
        Self {
            stop: AtomicBool::new(false),
            opts: Mutex::new(None),
            children: Mutex::new(Vec::new()),
        }
    }
    fn run_options(&self) -> Result<Arc<RunOptions>> {
        let mut opts = self.opts.lock().map_err(|e| e.to_string())?;
        self.check()?;
        if opts.is_none() {
            engine::init()?;
            *opts = Some(Arc::new(RunOptions::new().map_err(|e| e.to_string())?));
        }
        Ok(opts.as_ref().unwrap().clone())
    }
    fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Acquire) {
            Err("抠图任务已取消".into())
        } else {
            Ok(())
        }
    }
    fn track(&self, child: &ChildHandle) -> Result<()> {
        let mut handles = self.children.lock().map_err(|e| e.to_string())?;
        self.check()?;
        handles.retain(|h| h.strong_count() > 0);
        handles.push(Arc::downgrade(child));
        Ok(())
    }
    fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(opts) = self.opts.lock() {
            if let Some(opts) = opts.as_ref() {
                let _ = opts.terminate();
            }
        }
        if let Ok(handles) = self.children.lock() {
            for child in handles.iter().filter_map(Weak::upgrade) {
                if let Ok(mut child) = child.lock() {
                    let _ = child.kill();
                }
            }
        }
    }
}

static ACTIVE: OnceLock<Mutex<HashMap<String, Arc<Job>>>> = OnceLock::new();
fn active() -> &'static Mutex<HashMap<String, Arc<Job>>> {
    ACTIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

struct Active {
    key: String,
    job: Arc<Job>,
}
impl Active {
    fn start(window: &tauri::Window) -> Result<Self> {
        let mut tasks = active().lock().map_err(|e| e.to_string())?;
        if !tasks.is_empty() {
            return Err("已有抠图或下载任务运行中".into());
        }
        let key = window.label().to_string();
        let job = Arc::new(Job::new());
        tasks.insert(key.clone(), job.clone());
        Ok(Self { key, job })
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        if let Ok(mut tasks) = active().lock() {
            tasks.remove(&self.key);
        }
    }
}

pub(super) fn cancel_for(window: &str) -> bool {
    let job = active()
        .lock()
        .ok()
        .and_then(|tasks| tasks.get(window).cloned());
    if let Some(job) = job {
        job.cancel();
        true
    } else {
        false
    }
}

fn root(window: &tauri::Window) -> Result<PathBuf> {
    match std::env::var_os("SHADOW_MATTING_MODEL_DIR") {
        Some(value) => {
            let root = PathBuf::from(value);
            if !root.is_absolute() {
                return Err("SHADOW_MATTING_MODEL_DIR 必须是绝对路径".into());
            }
            Ok(root)
        }
        None => Ok(window
            .path()
            .app_local_data_dir()
            .map_err(|e| e.to_string())?
            .join("matting-models")),
    }
}

fn supported() -> Value {
    json!({"input":{"image":["png","jpg","jpeg","webp","bmp","tif","tiff"],
        "video":["mp4","mov","mkv","webm","m4v","avi","mxf","mts","m2ts","ts"]},
        "output":{"image":["png"],"video":alpha::alpha_capabilities()},
        "videoModes":["transparent","split","stack"],
        "layouts":["rgb_top","alpha_top","rgb_left","alpha_left"]})
}

#[tauri::command]
pub(super) async fn matting_models(window: tauri::Window) -> Result<Vec<models::Entry>> {
    let path = root(&window)?;
    crate::run_blocking(move || {
        Ok(models::MODELS
            .iter()
            .map(|model| model.entry(&path))
            .collect())
    })
    .await
}

#[tauri::command]
pub(super) async fn matting_status(window: tauri::Window) -> Result<Value> {
    let path = root(&window)?;
    crate::run_blocking(move || {
        let availability=engine::available();
        let directml=matches!(availability,Ok(true));
        let reason=match availability {
            Ok(true) => None,
            Ok(false) => Some("当前推理运行时未启用 DirectML 加速，将使用 CPU 模式".into()),
            Err(reason) => Some(reason),
        };
        Ok(json!({"directmlAvailable": directml, "gpu":engine::gpu_name(), "adapters":engine::adapters(), "cpuFallback":engine::runtime_path().is_some(),
            "runtimePath":engine::runtime_path(), "reason":reason,"modelDir":path,
            "models":models::MODELS.iter().map(|m|m.entry(&path)).collect::<Vec<_>>(), "formats":supported()}))
    }).await
}

fn emit(
    window: &tauri::Window,
    model: &str,
    phase: &str,
    source: Option<&str>,
    index: u64,
    count: Option<u64>,
    percent: Option<f32>,
) {
    let _ = window.emit(
        "matting-progress",
        json!({"model":model,"phase":phase,"sourcePath":source,
        "completed":index,"total":count,"percent":percent}),
    );
}

#[tauri::command]
pub(super) async fn matting_download(
    model: String,
    window: tauri::Window,
) -> Result<models::Entry> {
    let path = root(&window)?;
    let m = models::get(&model)?;
    crate::run_blocking(move || {
        let active = Active::start(&window)?;
        models::download(
            &path,
            m,
            || active.job.check(),
            |n, total| {
                emit(
                    &window,
                    m.id,
                    "download",
                    None,
                    n,
                    Some(total),
                    Some((100.0 * n as f64 / total as f64) as f32),
                );
            },
        )
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct PreviewOptions {
    #[serde(flatten)]
    params: engine::Params,
    mask: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Preview {
    rgba_png: String,
    mask_png: Option<String>,
    width: usize,
    height: usize,
    time_sec: f64,
    metrics: engine::Metrics,
}

fn preview(
    job: &Job,
    root: &Path,
    input: &str,
    time: f64,
    model: models::Model,
    options: PreviewOptions,
) -> Result<Preview> {
    use base64::Engine as _;
    if !time.is_finite() || time < 0.0 {
        return Err("预览时间必须为非负有限数值".into());
    }
    let src = video::probe(job, input)?;
    let scratch = alpha::Scratch::new(&std::env::temp_dir(), "matting-preview")?;
    let mut engine =
        engine::Engine::new(root, model, options.params, scratch.0.join("ort"), || {
            job.check()
        })?;
    let mut frame = video::one_frame(job, input, time, &src)?;
    let run = job.run_options()?;
    video::infer_frame(&mut engine, job, &run, &mut frame, &src, &mut Vec::new())?;
    let (width, height) = src.display_dimensions();
    let png = video::png(job, &frame, &src, false)?;
    let mask = if options.mask {
        Some(video::png(job, &frame, &src, true)?)
    } else {
        None
    };
    let web = |bytes| {
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        )
    };
    Ok(Preview {
        rgba_png: web(png),
        mask_png: mask.map(web),
        width,
        height,
        time_sec: time,
        metrics: engine.metrics(),
    })
}

#[tauri::command]
pub(super) async fn matting_preview_frame(
    input: String,
    time_sec: Option<f64>,
    model: String,
    options: Option<PreviewOptions>,
    window: tauri::Window,
) -> Result<Preview> {
    let path = root(&window)?;
    let m = models::get(&model)?;
    crate::run_blocking(move || {
        let active = Active::start(&window)?;
        let result = preview(
            &active.job,
            &path,
            &input,
            time_sec.unwrap_or(0.0),
            m,
            options.unwrap_or_default(),
        )?;
        emit(
            &window,
            m.id,
            "complete",
            Some(&input),
            1,
            Some(1),
            Some(100.0),
        );
        Ok(result)
    })
    .await
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Transparent,
    Split,
    Stack,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct RunRequest {
    #[serde(flatten)]
    params: engine::Params,
    mode: Mode,
    mask: bool,
    format: Option<String>,
    preset: Option<alpha::Preset>,
    // Same fields as Wave 1B. The outer mode selects split/stack.
    alpha_options: Option<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Item {
    source_path: String,
    outputs: Vec<String>,
    error: Option<String>,
    metrics: Option<engine::Metrics>,
    elapsed_ms: f64,
}

#[tauri::command]
pub(super) async fn matting_run(
    inputs: Vec<String>,
    model: String,
    options: Option<RunRequest>,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<Vec<Item>> {
    let path = root(&window)?;
    let m = models::get(&model)?;
    crate::run_blocking(move || {
        let active = Active::start(&window)?;
        let options = options.unwrap_or_default();
        let mut result = Vec::new();
        for input in inputs {
            active.job.check()?;
            let started = std::time::Instant::now();
            let mut item = Item {
                source_path: input.clone(),
                outputs: Vec::new(),
                error: None,
                metrics: None,
                elapsed_ms: 0.0,
            };
            match video::run(
                &active.job,
                &path,
                &input,
                m,
                &options,
                output_options.as_ref(),
                |n, total| {
                    let percent = total
                        .filter(|t| *t > 0)
                        .map(|t| (100.0 * n as f64 / t as f64).min(99.0) as f32);
                    emit(&window, m.id, "inference", Some(&input), n, total, percent);
                },
            ) {
                Ok((outputs, metrics)) => {
                    emit(
                        &window,
                        m.id,
                        "complete",
                        Some(&input),
                        metrics.frames,
                        Some(metrics.frames),
                        Some(100.0),
                    );
                    item.outputs = outputs;
                    item.metrics = Some(metrics);
                }
                Err(e) => {
                    active.job.check()?;
                    item.error = Some(e);
                }
            }
            item.elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            result.push(item);
        }
        Ok(result)
    })
    .await
}
