use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use tauri::Emitter;

static ACTIVE: Mutex<Option<(String, PathBuf)>> = Mutex::new(None);

fn python() -> PathBuf {
    if let Some(path) = std::env::var_os("SHADOW_UPSCALE_PYTHON") {
        return path.into();
    }
    let config = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .and_then(|dir| std::fs::read(dir.join("ComfyUI/config.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    if let Some(base) = config.as_ref().and_then(|v| v["basePath"].as_str()) {
        let path = PathBuf::from(base).join(".venv/Scripts/python.exe");
        if path.is_file() {
            return path;
        }
    }
    "python".into()
}

struct Active;
impl Active {
    fn start(window: &tauri::Window, token: PathBuf) -> Result<Self, String> {
        let mut active = ACTIVE.lock().map_err(|e| e.to_string())?;
        if active.is_some() {
            return Err("已有超分或下载任务正在进行".into());
        }
        *active = Some((window.label().to_owned(), token));
        Ok(Self)
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        if let Ok(mut active) = ACTIVE.lock() {
            if let Some((_, token)) = active.take() {
                let _ = std::fs::remove_file(token);
            }
        }
    }
}

fn worker(mut request: Value, window: Option<&tauri::Window>) -> Result<Value, String> {
    if !cfg!(target_os = "windows") {
        return Err("超分辨率目前仅支持 Windows".into());
    }
    let scratch = super::alpha::Scratch::new(&std::env::temp_dir(), "upscale")?;
    let script = scratch.0.join("worker.py");
    let token = scratch.0.join("cancel");
    let _active = window
        .map(|w| Active::start(w, token.clone()))
        .transpose()?;
    std::fs::write(&script, include_bytes!("worker.py"))
        .map_err(|e| format!("无法写入超分临时 worker：{e}"))?;
    request["cancel"] = json!(token);
    request["stream"] = json!(window.is_some());
    request["catalog"] = serde_json::from_str(include_str!("models.json")).unwrap();
    request["graphs"] = serde_json::from_str(include_str!("graphs.json")).unwrap();
    request["ffmpeg"] = json!(super::resolve_media_program("ffmpeg"));
    request["ffprobe"] = json!(super::resolve_media_program("ffprobe"));
    let mut cmd = std::process::Command::new(python());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(super::CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .args(["-I", "-X", "utf8"])
        .arg(&script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!("无法启动 Python，请安装 ComfyUI Desktop 或设置 SHADOW_UPSCALE_PYTHON：{e}")
        })?;
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut data = Vec::new();
        let _ = stderr.read_to_end(&mut data);
        data
    });
    if let Err(error) = child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
    {
        let _ = child.kill();
        let _ = child.wait();
        let stderr = errors.join().unwrap_or_default();
        return Err(format!(
            "超分 worker 启动失败：{error} {}",
            String::from_utf8_lossy(&stderr).trim()
        ));
    }
    let stdout = child.stdout.take().unwrap();
    let mut result = None;
    let mut last_percent = 0.0_f32;
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        let Ok(mut event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match event["type"].as_str() {
            Some("result") => result = Some(event["value"].take()),
            Some("progress") => {
                if let Some(window) = window {
                    let phase = event["phase"].as_str().unwrap_or("");
                    let completed = event["completed"].as_f64();
                    let total = event["total"].as_f64();
                    let ratio = completed
                        .zip(total)
                        .filter(|(_, t)| *t > 0.0)
                        .map(|(n, t)| (n / t).clamp(0.0, 1.0) as f32);
                    let (start, end) = match phase {
                        "download" => (0.0, 99.0),
                        "queued" => (2.0, 2.0),
                        "inference" => (3.0, 82.0),
                        "video" => (82.0, 96.0),
                        "mux" => (96.0, 99.0),
                        _ => (0.0, 0.0),
                    };
                    last_percent = last_percent.max(start + (end - start) * ratio.unwrap_or(0.0));
                    emit(window, &request, &mut event, last_percent);
                }
            }
            _ => (),
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let stderr = errors.join().unwrap_or_default();
    if !status.success() {
        let detail = String::from_utf8_lossy(&stderr);
        let detail = detail.trim();
        return Err(if !detail.is_empty() {
            detail.into()
        } else if token.exists() {
            "已取消".into()
        } else {
            format!("超分 worker 异常退出：{status}")
        });
    }
    let result = result.ok_or("超分 worker 未返回可识别的结果")?;
    if let Some(window) = window {
        emit(window, &request, &mut json!({"phase":"complete"}), 100.0);
    }
    Ok(result)
}

fn emit(window: &tauri::Window, request: &Value, event: &mut Value, percent: f32) {
    let source = request["input"].as_str();
    event["operation"] = request["op"].clone();
    event["model"] = request["model"].clone();
    event["sourcePath"] = json!(source);
    event["percent"] = json!(percent);
    // UpscaleTab aggregates files. Generic single-file progress would overwrite that total.
    let _ = window.emit("upscale-progress", &*event);
}

async fn execute(request: Value, window: Option<tauri::Window>) -> Result<Value, String> {
    super::run_blocking(move || worker(request, window.as_ref())).await
}

#[tauri::command]
pub async fn upscale_status(model_dir: String) -> Result<Value, String> {
    execute(json!({"op":"status","dir":model_dir}), None).await
}
#[tauri::command]
pub async fn upscale_download(
    model_dir: String,
    model: String,
    window: tauri::Window,
) -> Result<Value, String> {
    execute(
        json!({"op":"download","dir":model_dir,"model":model}),
        Some(window),
    )
    .await
}
#[tauri::command]
pub async fn upscale_run(
    model_dir: String,
    model: String,
    input: String,
    output: super::OutputOptions,
    auto_text: bool,
    rect: Vec<f64>,
    window: tauri::Window,
) -> Result<Value, String> {
    let (path, _reservation) = destination(&input, &model, output)?;
    execute(json!({"op":"run","dir":model_dir,"model":model,"input":input,"destination":path,"autoText":auto_text,"rect":rect}),Some(window)).await
}

fn destination(
    input: &str,
    model: &str,
    mut output: super::OutputOptions,
) -> Result<(PathBuf, super::OutputPathReservation), String> {
    let graphs: Value = serde_json::from_str(include_str!("graphs.json")).unwrap();
    let graph = graphs[model].as_object().ok_or("未知超分模型")?;
    let extension = graph
        .values()
        .find_map(|node| match node["class_type"].as_str()? {
            "SaveVideo" => Some("mkv"),
            "SaveImage" => Some("png"),
            _ => None,
        })
        .ok_or("超分工作流缺少输出节点")?;
    output.unique_name = true;
    let path =
        super::resolve_output_path(input, Some(&output), &format!("_{model}_2x"), extension)?;
    let reservation = super::OutputPathReservation::for_unique_output(&path, true);
    Ok((path, reservation))
}

pub(super) fn cancel_for(window: &str) -> Result<bool, String> {
    if let Some((owner, path)) = ACTIVE.lock().map_err(|e| e.to_string())?.as_ref() {
        if owner == window {
            std::fs::write(path, []).map_err(|e| e.to_string())?;
            return Ok(true);
        }
    }
    Ok(false)
}

#[tauri::command]
pub fn upscale_cancel(window: tauri::Window) -> Result<(), String> {
    cancel_for(window.label()).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_stem_batch_protects_existing_and_in_flight_outputs() -> Result<(), String> {
        let dir = crate::alpha::Scratch::new(&std::env::temp_dir(), "upscale-names")?;
        let options = serde_json::from_value::<crate::OutputOptions>(json!({
            "mode":"fixed", "directory":dir.0, "uniqueName":false
        }))
        .unwrap();
        for (model, ext) in [("hypir", "png"), ("recavsr", "mkv")] {
            let base = format!("同名_{model}_2x");
            let old = dir.0.join(format!("{base}.{ext}"));
            std::fs::write(&old, b"keep").unwrap();
            let (a, _first) = destination("A/同名.png", model, options.clone())?;
            let (b, _second) = destination("B/同名.png", model, options.clone())?;
            assert_eq!(a, dir.0.join(format!("{base}_2.{ext}")));
            assert_eq!(b, dir.0.join(format!("{base}_3.{ext}")));
            assert_eq!(std::fs::read(old).unwrap(), b"keep");
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires local ComfyUI, HYPIR, ReCaVSR, OCR, transparent PNG and 8-frame MP4"]
    fn real_worker_image_and_video() -> Result<(), String> {
        let dir = crate::alpha::Scratch::new(&std::env::temp_dir(), "upscale-test")?;
        for (model, key, width, frames) in [
            ("hypir", "SHADOW_UPSCALE_TEST_IMAGE", 768, 1),
            ("recavsr", "SHADOW_UPSCALE_TEST_VIDEO", 512, 8),
        ] {
            let input = std::env::var(key).map_err(|_| key)?;
            let output = serde_json::from_value(json!({"mode":"fixed","directory":dir.0})).unwrap();
            let (path, _reservation) = destination(&input, model, output)?;
            let start = std::time::Instant::now();
            let result = worker(
                json!({"op":"run","dir":"","model":model,"input":input,
                "destination":path,"autoText":true,"rect":[]}),
                None,
            )?;
            assert_eq!(result, json!(path));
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
                if model == "hypir" {
                    assert_eq!(frame[3], 0);
                    assert!(frame.chunks_exact(4).any(|p| p[3] == 120));
                }
            }
        }
        Ok(())
    }
}
