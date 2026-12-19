use super::Result;
use ort::ep::{DirectML, ExecutionProvider};
use ort::session::Session;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub fn base() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|v| PathBuf::from(v).join("com.shadowencoder.app"))
}

fn shared_runtime() -> Option<PathBuf> {
    let entry = crate::runtime_entry("onnx-dml")?;
    if entry["source"] != "managed" || entry["version"] != "1.24.3" { return None; }
    let path = PathBuf::from(entry["env"]["SHADOW_RUNTIME_ONNX_DLL"].as_str()?);
    let dml = path.with_file_name("DirectML.dll");
    if !path.is_absolute() || !path.is_file() || !dml.is_file() { return None; }
    for (key, expected) in [("SHADOW_RUNTIME_ONNX_DLL", &path), ("SHADOW_RUNTIME_DIRECTML_DLL", &dml)] {
        if entry["env"][key].as_str().map(Path::new) != Some(expected.as_path())
            || std::env::var_os(key).is_some_and(|p| Path::new(&p) != expected) {
            return None;
        }
    }
    Some(path)
}

pub(crate) fn runtime_path() -> Option<PathBuf> {
    let shared = shared_runtime();
    if shared.is_some() || !cfg!(debug_assertions) { return shared; }
    ["SHADOW_MATTING_ORT_DLL", "ORT_DYLIB_PATH"].into_iter()
        .filter_map(|key| std::env::var_os(key).map(PathBuf::from))
        .chain(std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p)
            .join("com.shadowencoder.app/matting-runtime/onnxruntime.dll")))
        .find(|p| p.is_absolute() && p.is_file())
}

pub(crate) fn init() -> Result<()> {
    static INIT: OnceLock<()> = OnceLock::new();
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _lock = LOCK.lock().map_err(err)?;
    if INIT.get().is_none() {
        let path = runtime_path()
            .ok_or("请在 Manager 安装 ONNX Runtime DirectML 1.24.3 后重启应用")?;
        let directml = path.with_file_name("DirectML.dll");
        if directml.is_file() {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::System::LibraryLoader::{
                LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
            };
            let wide = directml
                .as_os_str()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>();
            // Pin the matching redistribution for the lifetime of ORT. Win10's
            // system DirectML.dll may be too old for this ORT release.
            let library = unsafe {
                LoadLibraryExW(
                    wide.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
                )
            };
            if library.is_null() {
                return Err(format!(
                    "无法加载配套 DirectML.dll：{}",
                    std::io::Error::last_os_error()
                ));
            }
        }
        ort::init_from(path)
            .map_err(err)?
            .with_name("ShadowEncoder")
            .commit();
        let _ = INIT.set(());
    }
    Ok(())
}

pub(crate) fn available() -> Result<bool> {
    init()?;
    DirectML::default().is_available().map_err(err)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Adapter {
    pub id: i32,
    pub name: String,
    dedicated_bytes: usize,
}
pub(crate) fn adapters() -> Vec<Adapter> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return vec![];
    };
    let mut list = Vec::new();
    for id in 0..32 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(id) }) else {
            break;
        };
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            list.push(Adapter {
                id: id as i32,
                name: String::from_utf16_lossy(&desc.Description[..len]),
                dedicated_bytes: desc.DedicatedVideoMemory,
            });
        }
    }
    list
}
pub(crate) fn adapter(id: Option<i32>) -> Option<Adapter> {
    let mut list = adapters();
    if let Some(id) = id {
        list.into_iter().find(|a| a.id == id)
    } else {
        list.sort_by_key(|a| std::cmp::Reverse(a.dedicated_bytes));
        list.into_iter().next()
    }
}
pub(crate) fn gpu_name() -> Option<String> {
    adapter(None).map(|a| a.name)
}

pub(crate) fn session(
    path: &Path,
    device_id: Option<i32>,
    dml: bool,
    profile: Option<&Path>,
) -> Result<Session> {
    let mut builder = Session::builder().map_err(err)?;
    if dml {
        let gpu = adapter(device_id).ok_or("未找到指定 DirectML 硬件适配器")?;
        let ep = DirectML::default().with_device_id(gpu.id);
        builder = builder
            .with_memory_pattern(false)
            .map_err(err)?
            .with_parallel_execution(false)
            .map_err(err)?
            .with_execution_providers([ep.build().error_on_failure()])
            .map_err(err)?;
    }
    if let Some(path) = profile {
        builder = builder.with_profiling(path).map_err(err)?;
    }
    builder.commit_from_file(path).map_err(err)
}
