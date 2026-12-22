use super::{cuda, media::msg, models, root, runtime, Active, Result};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
};
use tauri::Emitter;

#[tauri::command]
pub async fn model_status(window: tauri::Window) -> Result<Value> {
    let dir = root(&window)?;
    crate::run_blocking(move || {
        let state = runtime::available();
        let gpu = runtime::gpu_name();
        let mut entries = models::all()
            .map(|m| {
                let mut value = json!(m.entry(&dir));
                value["present"] = json!(dir.join(m.file).is_file());
                value
            })
            .collect::<Vec<_>>();
        entries.splice(1..1, cuda::entries(&dir));
        Ok(json!({
            "models": entries, "dir": dir, "gpu": gpu, "runtime": runtime::runtime_path(),
            "directml": matches!(state, Ok(true)) && gpu.is_some(), "error": state.err()
        }))
    })
    .await
}

#[tauri::command]
pub fn model_change_dir(window: tauri::Window, path: Option<PathBuf>) -> Result<()> {
    let _active = Active::start(&window)?;
    let base = super::model_base()?;
    fs::create_dir_all(&base).map_err(msg)?;
    let config = base.join("model-dir.txt");
    if let Some(dir) = path {
        if !dir.is_absolute() || !dir.is_dir() {
            return Err("请选择已有的本地目录".into());
        }
        fs::write(config, dir.to_str().ok_or("目录名无效")?).map_err(msg)?;
    } else {
        fs::write(config, base.join("matting-models").to_string_lossy().as_bytes()).map_err(msg)?
    }
    Ok(())
}

fn progress(window: &tauri::Window, model: &str, n: u64, total: u64) {
    let _ = window.emit(
        "model-progress",
        json!({
            "operation": "download", "model": model, "phase": "download",
            "completed": n, "total": total, "percent": 100.0 * n as f64 / total as f64
        }),
    );
}
#[tauri::command]
pub async fn model_action(window: tauri::Window, model: String, action: String) -> Result<()> {
    let active = Active::start(&window)?;
    let dir = root(&window)?;
    crate::run_blocking(move || {
        if let Some(bundle) = cuda::get(&model) {
            return bundle.action(&dir, &action, &active.job, |n, total| {
                progress(&window, &model, n, total)
            });
        }
        let m = models::lookup(&model)?;
        let check = || active.job.check();
        match action.as_str() {
            "download" => {
                models::download(&dir, m, &active.job, |n, total| {
                    progress(&window, m.id, n, total)
                })?;
            }
            "verify" => {
                m.verify(&dir, check)?;
            }
            "remove" => {
                let path = dir.join(m.file);
                fs::remove_file(&path).map_err(msg)?;
                let seal = models::seal(&path);
                if m.sha256.is_none() && seal.is_file() {
                    fs::remove_file(seal).map_err(msg)?
                }
            }
            _ => return Err("未知模型操作".into()),
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn runtime_install(window: tauri::Window, runtime_id: Option<String>) -> Result<()> {
    let active = Active::start(&window)?;
    crate::run_blocking(move || {
        let _active = active;
        let id = runtime_id.as_deref().unwrap_or("onnx-dml");
        let installed = match id {
            "onnx-dml" => runtime::runtime_path().is_some(),
            cuda::RUNTIME_ID => crate::runtime_entry(id).is_some_and(|v| v["source"] == "managed" && v["version"] == "1.0.0"),
            _ => return Err("不支持的运行环境".into()),
        };
        let action = if installed { "repair" } else { "install" };
        crate::manager_cli(&["runtime", action, id]).map_err(|error| {
            if id == cuda::RUNTIME_ID {
                format!("请更新 Manager 并刷新官方目录，确认已提供 encoder-cuda 1.0.0。{error}")
            } else { error }
        })?;
        Ok(())
    }).await
}
