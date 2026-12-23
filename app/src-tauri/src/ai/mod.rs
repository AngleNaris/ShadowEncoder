pub mod cuda;
mod hardware;
pub mod kandinsky;
pub mod manager;
pub mod media;
pub mod models;
mod nut;
pub mod runtime;
use ort::session::RunOptions;

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};


pub(crate) type Result<T> = std::result::Result<T, String>;
pub(crate) type ChildHandle = Arc<Mutex<Child>>;

pub(crate) struct Job {
    stop: AtomicBool,
    opts: Mutex<Option<Arc<RunOptions>>>,
    pub(crate) children: Mutex<Vec<Weak<Mutex<Child>>>>,
}
impl Job {
    pub(crate) fn new() -> Self {
        Self {
            stop: AtomicBool::new(false),
            opts: Mutex::new(None),
            children: Mutex::new(Vec::new()),
        }
    }
    pub(crate) fn run_options(&self) -> Result<Arc<RunOptions>> {
        let mut opts = self.opts.lock().map_err(|e| e.to_string())?;
        self.check()?;
        if opts.is_none() {
            runtime::init()?;
            *opts = Some(Arc::new(RunOptions::new().map_err(|e| e.to_string())?));
        }
        Ok(opts.as_ref().unwrap().clone())
    }
    pub(crate) fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Acquire) {
            Err("任务已取消".into())
        } else {
            Ok(())
        }
    }
    pub(crate) fn track(&self, child: &ChildHandle) -> Result<()> {
        let mut handles = self.children.lock().map_err(|e| e.to_string())?;
        self.check()?;
        handles.retain(|h| h.strong_count() > 0);
        handles.push(Arc::downgrade(child));
        Ok(())
    }
    pub(crate) fn cancel(&self) {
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

pub(crate) struct Active {
    key: String,
    pub(crate) job: Arc<Job>,
}
impl Active {
    pub(crate) fn start(window: &tauri::Window) -> Result<Self> {
        let mut tasks = active().lock().map_err(|e| e.to_string())?;
        if !tasks.is_empty() {
            return Err("已有 AI 任务在运行".into());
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

pub(crate) fn model_base() -> Result<PathBuf> {
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("缺少 LOCALAPPDATA")?);
    let dir = if cfg!(debug_assertions) {
        root.join("com.shadowencoder.app.dev")
    } else {
        root.join("THE SHADOW/ShadowEncoder")
    };
    // Keep existing models in place. Only copy the directory preference on first use.
    if !cfg!(debug_assertions) && !dir.join("model-dir.txt").exists() {
        let legacy = root.join("com.shadowencoder.app");
        let config = legacy.join("model-dir.txt");
        let preference = if config.is_file() {
            Some(std::fs::read_to_string(config).map_err(|e| e.to_string())?)
        } else if legacy.join("matting-models").is_dir() {
            Some(legacy.join("matting-models").to_string_lossy().into_owned())
        } else { None };
        if let Some(path) = preference {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            std::fs::write(dir.join("model-dir.txt"), path).map_err(|e| e.to_string())?;
        }
    }
    Ok(dir)
}

pub(crate) fn root(_window: &tauri::Window) -> Result<PathBuf> {
    let base = model_base()?;
    let config = base.join("model-dir.txt");
    let dir = if config.is_file() {
        PathBuf::from(std::fs::read_to_string(config).map_err(|e| e.to_string())?)
    } else {
        std::env::var_os("SHADOW_MATTING_MODEL_DIR").map(PathBuf::from)
            .unwrap_or_else(|| base.join("matting-models"))
    };
    if !dir.is_absolute() { return Err("模型目录必须是绝对路径".into()); }
    Ok(dir)
}
