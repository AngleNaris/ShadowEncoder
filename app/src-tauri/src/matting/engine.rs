use super::models::{Kind, Model, BEN_CPU};
use half::f16;
use ort::ep::{DirectML, ExecutionProvider};
use ort::session::{RunOptions, Session};
use ort::value::{DynValue, Tensor, TensorElementType, ValueType};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, String>;
fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[derive(Clone, Copy, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Device {
    #[default]
    Auto,
    Directml,
    Cpu,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Params {
    pub device: Device,
    pub device_id: Option<i32>,
    pub downsample_ratio: Option<f32>,
    pub temporal: bool,
}
impl Default for Params {
    fn default() -> Self {
        Self {
            device: Device::Auto,
            device_id: None,
            downsample_ratio: None,
            temporal: true,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Metrics {
    pub backend: &'static str,
    pub dml_nodes: usize,
    pub cpu_nodes: usize,
    pub first_inference_ms: f64,
    pub mean_inference_ms: f64,
    pub mean_warm_inference_ms: Option<f64>,
    pub mean_frame_ms: f64,
    pub frames: u64,
    pub adapter: Option<String>,
    pub device_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
}

pub(super) fn runtime_path() -> Option<PathBuf> {
    let atom = "onnxruntime.dll";
    let explicit = ["SHADOW_MATTING_ORT_DLL", "ORT_DYLIB_PATH"]
        .into_iter()
        .filter_map(|k| std::env::var_os(k).map(PathBuf::from));
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.join(atom)));
    let local = std::env::var_os("LOCALAPPDATA").map(|p| {
        PathBuf::from(p)
            .join("com.shadowencoder.app/matting-runtime")
            .join(atom)
    });
    explicit
        .chain(exe)
        .chain(local)
        .find(|p| p.is_absolute() && p.is_file())
}

pub(super) fn init() -> Result<()> {
    static INIT: OnceLock<()> = OnceLock::new();
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _lock = LOCK.lock().map_err(err)?;
    if INIT.get().is_none() {
        let path = runtime_path()
            .ok_or("缺少 ONNX Runtime DirectML x64 运行时，请配置 SHADOW_MATTING_ORT_DLL")?;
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
            .with_name("ShadowEncoder Matting")
            .commit();
        let _ = INIT.set(());
    }
    Ok(())
}

pub(super) fn available() -> Result<bool> {
    init()?;
    DirectML::default().is_available().map_err(err)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Adapter {
    id: i32,
    name: String,
    dedicated_bytes: usize,
}
pub(super) fn adapters() -> Vec<Adapter> {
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
pub(super) fn adapter(id: Option<i32>) -> Option<Adapter> {
    let mut list = adapters();
    if let Some(id) = id {
        list.into_iter().find(|a| a.id == id)
    } else {
        list.sort_by_key(|a| std::cmp::Reverse(a.dedicated_bytes));
        list.into_iter().next()
    }
}
pub(super) fn gpu_name() -> Option<String> {
    adapter(None).map(|a| a.name)
}

fn create(path: &Path, p: Params, dml: bool, profile: &Path) -> Result<Session> {
    let mut builder = Session::builder().map_err(err)?;
    if dml {
        let gpu = adapter(p.device_id).ok_or("未找到指定 DirectML 硬件适配器")?;
        let ep = DirectML::default().with_device_id(gpu.id);
        builder = builder
            .with_memory_pattern(false)
            .map_err(err)?
            .with_parallel_execution(false)
            .map_err(err)?
            .with_execution_providers([ep.build().error_on_failure()])
            .map_err(err)?;
    }
    builder
        .with_profiling(profile)
        .map_err(err)?
        .commit_from_file(path)
        .map_err(err)
}

pub(super) fn rvm_ratio(w: usize, h: usize, custom: Option<f32>) -> Result<f32> {
    if let Some(v) = custom {
        if !v.is_finite() || !(0.015625..=1.0).contains(&v) {
            return Err("downsampleRatio 必须在 0.015625–1 范围内".into());
        }
        return Ok(v);
    }
    Ok((480.0 / w.max(h).max(1) as f32).min(1.0))
}

fn axis(index: usize, input: usize, output: usize) -> (usize, usize, f32) {
    let f =
        ((index as f32 + 0.5) * input as f32 / output as f32 - 0.5).clamp(0.0, (input - 1) as f32);
    let i = f as usize;
    (i, (i + 1).min(input - 1), f - i as f32)
}

fn sample(src: &[f32], w: usize, x: (usize, usize, f32), y: (usize, usize, f32)) -> f32 {
    let (a, b, dx) = x;
    let (i, j, dy) = y;
    let top = src[i * w + a] * (1.0 - dx) + src[i * w + b] * dx;
    let bottom = src[j * w + a] * (1.0 - dx) + src[j * w + b] * dx;
    top * (1.0 - dy) + bottom * dy
}

fn preprocess(rgba: &[u8], w: usize, h: usize, tw: usize, th: usize, normalize: bool) -> Vec<f32> {
    let plane = tw * th;
    let mut rgb = vec![0.0; 3 * plane];
    let xs = (0..tw).map(|i| axis(i, w, tw)).collect::<Vec<_>>();
    let mean = [0.485, 0.456, 0.406];
    let std = [0.229, 0.224, 0.225];
    for j in 0..th {
        let (y0, y1, dy) = axis(j, h, th);
        for (i, &(x0, x1, dx)) in xs.iter().enumerate() {
            let [a, b, c, d] = [y0 * w + x0, y0 * w + x1, y1 * w + x0, y1 * w + x1].map(|p| p * 4);
            for ch in 0..3 {
                let top = (rgba[a + ch] as f32) * (1.0 - dx) + rgba[b + ch] as f32 * dx;
                let bottom = (rgba[c + ch] as f32) * (1.0 - dx) + rgba[d + ch] as f32 * dx;
                let value = (top * (1.0 - dy) + bottom * dy) / 255.0;
                rgb[ch * plane + j * tw + i] = if normalize {
                    (value - mean[ch]) / std[ch]
                } else {
                    value
                };
            }
        }
    }
    rgb
}

#[derive(Default)]
struct Temporal {
    signature: Vec<u8>,
    previous: Vec<f32>,
}
impl Temporal {
    fn cut(&mut self, rgba: &[u8], w: usize, h: usize) -> bool {
        let mut next = Vec::with_capacity(12 * 12 * 3);
        for y in 0..12 {
            for x in 0..12 {
                let i = ((y * h / 12) * w + x * w / 12) * 4;
                next.extend_from_slice(&rgba[i..i + 3]);
            }
        }
        let cut = self.signature.len() == next.len()
            && self
                .signature
                .iter()
                .zip(&next)
                .map(|(a, b)| u32::from(a.abs_diff(*b)))
                .sum::<u32>() as f32
                > 0.20 * 255.0 * next.len() as f32;
        self.signature = next;
        if cut {
            self.previous.clear();
        }
        cut
    }
    fn smooth(&mut self, mask: &mut [f32]) {
        if self.previous.len() == mask.len() {
            for (out, &last) in mask.iter_mut().zip(&self.previous) {
                let weight = (0.56 + 0.8 * (*out - last).abs()).min(0.96);
                *out = weight * *out + (1.0 - weight) * last;
            }
        }
        self.previous.clear();
        self.previous.extend_from_slice(mask);
    }
}

fn tensor(rgb: Vec<f32>, w: usize, h: usize, dtype: TensorElementType) -> Result<DynValue> {
    if dtype == TensorElementType::Float16 {
        let data: Vec<_> = rgb.into_iter().map(f16::from_f32).collect();
        Ok(Tensor::from_array(([1, 3, h, w], data))
            .map_err(err)?
            .into_dyn())
    } else if dtype == TensorElementType::Float32 {
        Ok(Tensor::from_array(([1, 3, h, w], rgb))
            .map_err(err)?
            .into_dyn())
    } else {
        Err("未知抠图 ONNX 输入精度".into())
    }
}

fn floats(data: &DynValue) -> Result<(usize, usize, Vec<f32>)> {
    let (shape, values) = if let Ok((shape, values)) = data.try_extract_tensor::<f32>() {
        (shape, values.to_vec())
    } else {
        let (shape, values) = data.try_extract_tensor::<f16>().map_err(err)?;
        (shape, values.iter().map(|v| v.to_f32()).collect())
    };
    if shape.len() < 2 {
        return Err("抠图输出缺少宽高".into());
    }
    let w = shape[shape.len() - 1] as usize;
    let h = shape[shape.len() - 2] as usize;
    if w == 0 || h == 0 || values.iter().any(|v| !v.is_finite()) {
        return Err("ONNX 抠图输出含 NaN、Inf 或无效尺寸".into());
    }
    Ok((w, h, values))
}

#[derive(Clone, Copy)]
struct MaskSize {
    w: usize,
    h: usize,
}

pub(super) struct Engine {
    kind: Kind,
    session: Session,
    p: Params,
    cpu_path: PathBuf,
    profiling: PathBuf,
    requested_dml: bool,
    profile_complete: bool,
    recurrent: Vec<DynValue>,
    temporal: Temporal,
    last_size: (usize, usize),
    stats: Metrics,
    elapsed: Duration,
    ort_elapsed: Duration,
}

impl Engine {
    pub fn new(
        root: &Path,
        model: Model,
        p: Params,
        profile: PathBuf,
        check: impl Fn() -> Result<()>,
    ) -> Result<Self> {
        init()?;
        let use_alternative = p.device == Device::Cpu && model.kind == Kind::Ben;
        let source = if use_alternative { BEN_CPU } else { model };
        let path = source.verify(root, &check)?;
        let mut cpu_path = path.clone();
        if model.kind == Kind::Ben && !use_alternative {
            cpu_path = root.join(BEN_CPU.file);
        }
        let (session, kind, requested_dml, fallback_reason) =
            match create(&path, p, p.device != Device::Cpu, &profile) {
                Ok(session) => (session, source.kind, p.device != Device::Cpu, None),
                Err(error) if p.device == Device::Auto => {
                    let kind = if model.kind == Kind::Ben {
                        BEN_CPU.verify(root, &check).map_err(|e| {
                            format!("DirectML 加载失败（{error}），CPU 回退失败：{e}")
                        })?;
                        Kind::BenUpstream
                    } else {
                        source.kind
                    };
                    (
                        create(&cpu_path, p, false, &profile)?,
                        kind,
                        false,
                        Some(error),
                    )
                }
                Err(error) => return Err(error),
            };
        Ok(Self {
            kind,
            session,
            p,
            cpu_path,
            profiling: profile,
            requested_dml,
            profile_complete: false,
            recurrent: Vec::new(),
            temporal: Temporal::default(),
            last_size: (0, 0),
            stats: Metrics {
                fallback_reason,
                ..Default::default()
            },
            elapsed: Duration::ZERO,
            ort_elapsed: Duration::ZERO,
        })
    }

    fn once(&mut self, rgba: &mut [u8], w: usize, h: usize, options: &RunOptions) -> Result<()> {
        let dur = Instant::now();
        if self.last_size != (w, h) {
            self.temporal = Temporal::default();
            self.recurrent.clear();
            self.last_size = (w, h);
        }
        if self.temporal.cut(rgba, w, h) {
            self.recurrent.clear();
        }
        let (tw, th) = if self.kind == Kind::Rvm {
            (w, h)
        } else {
            (1024, 1024)
        };
        let input = self.session.inputs().first().ok_or("模型没有图像输入")?;
        let input_name = input.name().to_string();
        let ValueType::Tensor { ty, .. } = input.dtype() else {
            return Err("图像输入不是张量".into());
        };
        let rgb = tensor(
            preprocess(
                rgba,
                w,
                h,
                tw,
                th,
                matches!(self.kind, Kind::Ben | Kind::BiRef),
            ),
            tw,
            th,
            *ty,
        )?;
        let ((mw, mh, mut mask), foreground) = if self.kind == Kind::Rvm {
            if self.recurrent.is_empty() {
                for _ in 0..4 {
                    self.recurrent.push(
                        Tensor::from_array(([1, 1, 1, 1], vec![0.0f32]))
                            .map_err(err)?
                            .into_dyn(),
                    );
                }
            }
            let ratio = Tensor::from_array(([1], vec![rvm_ratio(w, h, self.p.downsample_ratio)?]))
                .map_err(err)?;
            let inference_started = Instant::now();
            let mut result=self.session.run_with_options(ort::inputs![
                "src" => rgb, "r1i" => &self.recurrent[0], "r2i" => &self.recurrent[1],
                "r3i" => &self.recurrent[2], "r4i" => &self.recurrent[3], "downsample_ratio" => ratio
            ],options).map_err(err)?;
            self.ort_elapsed += inference_started.elapsed();
            let alpha = floats(result.get("pha").ok_or("RVM 未返回 pha")?)?;
            let (fw, fh, fg) = floats(result.get("fgr").ok_or("RVM 未返回 fgr")?)?;
            if fw != w || fh != h || fg.len() != 3 * w * h {
                return Err("RVM 前景规格不匹配".into());
            }
            self.recurrent = ["r1o", "r2o", "r3o", "r4o"]
                .into_iter()
                .map(|key| {
                    result
                        .remove(key)
                        .ok_or_else(|| format!("RVM 缺少递归输出 {key}"))
                })
                .collect::<Result<_>>()?;
            (alpha, Some(fg))
        } else {
            let inference_started = Instant::now();
            let result = self
                .session
                .run_with_options(ort::inputs![input_name => rgb], options)
                .map_err(err)?;
            self.ort_elapsed += inference_started.elapsed();
            let shape = floats(&result[0])?;
            (shape, None)
        };
        if mask.len() != mw * mh {
            return Err("模型未返回单通道遮罩".into());
        }
        if self.kind == Kind::BiRef {
            for v in &mut mask {
                *v = 1.0 / (1.0 + (-*v).exp());
            }
        } else if self.kind != Kind::Rvm
            && (self.kind == Kind::BenUpstream || mask.iter().any(|v| *v < 0.0 || *v > 1.0))
        {
            let (lo, hi) = mask
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| {
                    (a.min(v), b.max(v))
                });
            if hi - lo > 1e-6 {
                for v in &mut mask {
                    *v = (*v - lo) / (hi - lo);
                }
            }
        }
        if self.p.temporal && self.kind != Kind::Rvm {
            self.temporal.smooth(&mut mask);
        }
        write_frame(
            rgba,
            w,
            h,
            &mask,
            MaskSize { w: mw, h: mh },
            foreground.as_deref(),
        );
        self.elapsed += dur.elapsed();
        self.stats.frames += 1;
        let elapsed_ms = self.ort_elapsed.as_secs_f64() * 1000.0;
        self.stats.mean_inference_ms = elapsed_ms / self.stats.frames as f64;
        self.stats.mean_frame_ms = self.elapsed.as_secs_f64() * 1000.0 / self.stats.frames as f64;
        if self.stats.frames == 1 {
            self.stats.first_inference_ms = self.stats.mean_inference_ms;
        } else {
            self.stats.mean_warm_inference_ms =
                Some((elapsed_ms - self.stats.first_inference_ms) / (self.stats.frames - 1) as f64);
        }
        Ok(())
    }

    pub fn apply(
        &mut self,
        pixels: &mut [u8],
        w: usize,
        h: usize,
        options: &RunOptions,
        check: impl Fn() -> Result<()>,
    ) -> Result<()> {
        check()?;
        if let Err(error) = self.once(pixels, w, h, options) {
            check()?;
            if self.p.device != Device::Auto || !self.requested_dml || self.stats.frames > 0 {
                return Err(format!("抠图推理失败：{error}"));
            }
            self.to_cpu(error, &check)?;
            self.once(pixels, w, h, options)?;
        }
        if !self.profile_complete {
            self.read_profile()?;
            if self.requested_dml && self.stats.dml_nodes == 0 {
                if self.p.device == Device::Directml {
                    return Err("DirectML 已注册，但 ORT profiling 未记录任何 DML 节点".into());
                }
                self.stats.fallback_reason = Some("模型计算节点未分配到 DirectML".into());
                self.requested_dml = false;
            }
        }
        check()
    }

    fn to_cpu(&mut self, reason: String, check: impl Fn() -> Result<()>) -> Result<()> {
        if self.kind == Kind::Ben {
            BEN_CPU
                .verify(self.cpu_path.parent().ok_or("CPU 权重目录无效")?, &check)
                .map_err(|e| format!("DirectML 失败（{reason}），无法回退 CPU：{e}"))?;
            self.kind = Kind::BenUpstream;
        }
        self.session = create(&self.cpu_path, self.p, false, &self.profiling)?;
        self.recurrent.clear();
        self.temporal = Temporal::default();
        self.stats = Metrics {
            fallback_reason: Some(reason),
            ..Default::default()
        };
        self.requested_dml = false;
        self.profile_complete = false;
        self.elapsed = Duration::ZERO;
        self.ort_elapsed = Duration::ZERO;
        Ok(())
    }

    fn read_profile(&mut self) -> Result<()> {
        self.profile_complete = true;
        let path = self.session.end_profiling().map_err(err)?;
        let trace: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).map_err(err)?).map_err(err)?;
        for event in trace.as_array().ok_or("无效 ORT profiling 文件")? {
            if event["cat"] != "Node" {
                continue;
            }
            match event["args"]["provider"].as_str() {
                Some("DmlExecutionProvider") => self.stats.dml_nodes += 1,
                Some("CPUExecutionProvider") => self.stats.cpu_nodes += 1,
                _ => (),
            }
        }
        self.stats.backend = match (self.stats.dml_nodes > 0, self.stats.cpu_nodes > 0) {
            (true, true) => "mixed",
            (true, false) => "directml",
            _ => "cpu",
        };
        if self.stats.dml_nodes > 0 {
            if let Some(gpu) = adapter(self.p.device_id) {
                self.stats.adapter = Some(gpu.name);
                self.stats.device_id = Some(gpu.id);
            }
        }
        Ok(())
    }

    pub fn metrics(&self) -> Metrics {
        self.stats.clone()
    }
}

fn write_frame(
    rgba: &mut [u8],
    w: usize,
    h: usize,
    mask: &[f32],
    size: MaskSize,
    foreground: Option<&[f32]>,
) {
    let xs = (0..w).map(|i| axis(i, size.w, w)).collect::<Vec<_>>();
    let plane = w * h;
    for y in 0..h {
        let ty = axis(y, size.h, h);
        for (x, &tx) in xs.iter().enumerate() {
            let i = y * w + x;
            let a = sample(mask, size.w, tx, ty).clamp(0.0, 1.0);
            let pix = &mut rgba[i * 4..i * 4 + 4];
            if let Some(data) = foreground {
                for c in 0..3 {
                    pix[c] = (data[c * plane + i].clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
            pix[3] = (pix[3] as f32 * a).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rvm_reduces_1080p_and_tall_4k_symmetrically() {
        assert_eq!(rvm_ratio(1920, 1080, None).unwrap(), 0.25);
        assert_eq!(rvm_ratio(2160, 3840, None).unwrap(), 0.125);
        assert!(rvm_ratio(1, 1, Some(f32::NAN)).is_err());
    }
    #[test]
    fn ben_preprocessing_respects_rgb_and_cut_resets_history() {
        let rgb = preprocess(&[255, 0, 0, 255], 1, 1, 1, 1, true);
        assert!((rgb[0] - 2.2489).abs() < 0.01 && rgb[1] < -2.0 && rgb[2] < -1.7);
        let mut t = Temporal::default();
        assert!(!t.cut(&[0; 16], 2, 2));
        t.smooth(&mut [0.1; 4]);
        let mut matte = [0.3; 4];
        t.smooth(&mut matte);
        assert!(matte[0] < 0.3);
        assert!(t.cut(&[255; 16], 2, 2));
        t.smooth(&mut matte);
        assert!(t.previous == matte);
    }
}
