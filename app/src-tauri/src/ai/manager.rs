use super::{cuda, media::msg, models, root, runtime, Active, Result};
use serde_json::{json, Value};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use tauri::{Emitter, Manager};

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
    let base = window.path().app_local_data_dir().map_err(msg)?;
    fs::create_dir_all(&base).map_err(msg)?;
    let config = base.join("model-dir.txt");
    if let Some(dir) = path {
        if !dir.is_absolute() || !dir.is_dir() {
            return Err("请选择已有的本地目录".into());
        }
        fs::write(config, dir.to_str().ok_or("目录名无效")?).map_err(msg)?;
    } else if config.exists() {
        fs::remove_file(config).map_err(msg)?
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

// Only unpack named DLLs from the two pinned Microsoft NuGet packages.
const ORT: u64 = 12459258;
const DML: u64 = 202292617;
fn unpack(dir: &Path, package: &Path, folder: &str, files: &[&str]) -> Result<()> {
    let tar = PathBuf::from(std::env::var_os("SystemRoot").ok_or("缺少系统目录")?)
        .join("System32/tar.exe");
    let output = Command::new(tar)
        .creation_flags(0x08000000)
        .arg("-xf")
        .arg(package)
        .arg("-C")
        .arg(dir)
        .args(files.iter().map(|f| format!("{folder}/{f}")))
        .output()
        .map_err(msg)?;
    if !output.status.success() {
        return Err(format!(
            "解压失败：{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    for file in files {
        fs::rename(dir.join(folder).join(file), dir.join(file)).map_err(msg)?;
    }
    Ok(())
}
#[tauri::command]
pub async fn runtime_install(window: tauri::Window) -> Result<()> {
    let active = Active::start(&window)?;
    let base = runtime::base().ok_or("无法定位运行时目录")?;
    crate::run_blocking(move || {
        install(&base, &active.job, |n| {
            progress(&window, "runtime", n, ORT + DML)
        })
    })
    .await
}
fn install(base: &Path, job: &super::Job, report: impl Fn(u64)) -> Result<()> {
    fs::create_dir_all(base).map_err(msg)?;
    let scratch = crate::alpha::Scratch::new(&base, "runtime-install")?;
    let dir = &scratch.0;
    for (name, bytes, digest, folder, files, offset) in [
        (
            "microsoft.ml.onnxruntime.directml/1.24.3/microsoft.ml.onnxruntime.directml.1.24.3",
            ORT,
            "0d42ecd9a672f8621d238c0edfc243b1087a10fa90d5071399e451311350996b",
            "runtimes/win-x64/native",
            &["onnxruntime.dll", "onnxruntime_providers_shared.dll"][..],
            0,
        ),
        (
            "microsoft.ai.directml/1.15.4/microsoft.ai.directml.1.15.4",
            DML,
            "4e7cb7ddce8cf837a7a75dc029209b520ca0101470fcdf275c1f49736a3615b9",
            "bin/x64-win",
            &["DirectML.dll"][..],
            ORT,
        ),
    ] {
        let archive = dir.join("package.zip");
        models::fetch(
            &fs::File::create(&archive).map_err(msg)?,
            "推理环境",
            &format!("https://api.nuget.org/v3-flatcontainer/{name}.nupkg"),
            bytes,
            Some(digest),
            job,
            |n, _| report(offset + n),
        )?;
        unpack(dir, &archive, folder, files)?;
    }
    job.check()?;
    let marker = base.join("ai-runtime.txt");
    let slot = if fs::read_to_string(&marker).ok().as_deref() == Some("ai-runtime-a") {
        "ai-runtime-b"
    } else {
        "ai-runtime-a"
    };
    let target = base.join(slot);
    fs::create_dir_all(&target).map_err(msg)?;
    for name in [
        "DirectML.dll",
        "onnxruntime_providers_shared.dll",
        "onnxruntime.dll",
    ] {
        fs::rename(dir.join(name), target.join(name)).map_err(msg)?;
    }
    fs::write(marker, slot).map_err(msg)
}

#[cfg(test)]
#[test]
#[ignore = "downloads Microsoft runtime packages to a temporary directory"]
fn install_isolated_runtime() -> Result<()> {
    let temp = crate::alpha::Scratch::new(&std::env::temp_dir(), "ai-install")?;
    install(&temp.0, &super::Job::new(), |_| {})?;
    let slot = fs::read_to_string(temp.0.join("ai-runtime.txt")).map_err(msg)?;
    for file in [
        "onnxruntime.dll",
        "onnxruntime_providers_shared.dll",
        "DirectML.dll",
    ] {
        assert!(temp.0.join(&slot).join(file).is_file());
    }
    Ok(())
}
