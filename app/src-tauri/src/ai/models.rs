use super::{media::Process, Job};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Rvm,
    Ben,
    BenUpstream,
    BiRef,
    Upscale,
    Text,
}

#[derive(Clone, Copy)]
pub(crate) struct Model {
    pub id: &'static str,
    pub name: &'static str,
    pub usage: &'static [&'static str],
    pub license: &'static str,
    pub file: &'static str,
    pub bytes: u64,
    pub sha256: Option<&'static str>,
    pub revision: &'static str,
    pub url: &'static str,
    pub kind: Kind,
}

pub(crate) const RVM_MOBILE: Model = Model {
    id: "rvm_mobilenetv3",
    name: "RVM MobileNetV3",
    usage: &["portrait", "video", "lightweight"],
    license: "GPL-3.0",
    file: "rvm_mobilenetv3_fp32.onnx",
    bytes: 14_975_696,
    sha256: Some("88d4531297118f595bf2fd60f6f566aec2e559393802d1f436c380f0cbbd2828"),
    revision: "v1.0.0",
    url: "https://github.com/PeterL1n/RobustVideoMatting/releases/download/v1.0.0/rvm_mobilenetv3_fp32.onnx",
    kind: Kind::Rvm,
};
pub(crate) const BEN_CPU: Model = Model {
    id: "ben2_base_cpu",
    name: "BEN2 Base (upstream CPU fallback)",
    usage: &["cpu_fallback"],
    license: "MIT",
    file: "ben2_upstream.onnx",
    bytes: 222_932_053,
    sha256: Some("22cea62108ff53b7ccc20f7a008bf30494228d84b1687f29ecbe76936a998101"),
    revision: "e48a20765fb421d19dcdb0bf3cc61e802ca5ec8f",
    url: "https://huggingface.co/PramaLLC/BEN2/resolve/e48a20765fb421d19dcdb0bf3cc61e802ca5ec8f/BEN2_Base.onnx",
    kind: Kind::BenUpstream,
};
pub(crate) const MODELS: &[Model] = &[
    Model {
        id: "rvm_resnet50",
        name: "RVM ResNet50",
        usage: &["portrait", "video", "recommended"],
        license: "GPL-3.0",
        file: "rvm_resnet50_fp32.onnx",
        bytes: 107_479_165,
        sha256: None,
        revision: "v1.0.0",
        url: "https://github.com/PeterL1n/RobustVideoMatting/releases/download/v1.0.0/rvm_resnet50_fp32.onnx",
        kind: Kind::Rvm,
    },
    RVM_MOBILE,
    Model {
        id: "ben2_base",
        name: "BEN2 Base",
        usage: &["general", "image", "video", "illustration"],
        license: "MIT",
        file: "ben2_fp16.onnx",
        bytes: 219_121_675,
        sha256: Some("dfdc25f421f32a0d1268e0f2ff2153d340e8f1d52d3dd16f5dc33c1ce85cedf1"),
        revision: "c552aa82688edce09f0ac9d2e31ad53d9d629010",
        url: "https://huggingface.co/onnx-community/BEN2-ONNX/resolve/c552aa82688edce09f0ac9d2e31ad53d9d629010/onnx/model_fp16.onnx",
        kind: Kind::Ben,
    },
    Model {
        id: "birefnet_matting",
        name: "BiRefNet Matting",
        usage: &["fine_edges", "translucent", "optional"],
        license: "MIT",
        file: "birefnet-matting.onnx",
        bytes: 940_840_787,
        sha256: Some("f0843e38f6a4e88efc8c5fad4178ad7ed6c818346ce12f82e7b579324fe7e0c5"),
        revision: "0d58d809b3a360b44c556223d2f5812aeace9ba3",
        url: "https://huggingface.co/emrikol/birefnet-matting-onnx/resolve/0d58d809b3a360b44c556223d2f5812aeace9ba3/birefnet-matting.onnx",
        kind: Kind::BiRef,
    },
];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    id: &'static str,
    name: &'static str,
    usage: &'static [&'static str],
    license: &'static str,
    bytes: u64,
    revision: &'static str,
    url: &'static str,
    sha256: Option<String>,
    integrity: &'static str,
    pub ready: bool,
    local_path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    cpu_fallback: Option<Box<Entry>>,
}

pub(crate) fn seal(path: &Path) -> PathBuf {
    path.with_extension("onnx.sha256")
}
fn cached_hash(path: &Path) -> Option<String> {
    let hash = fs::read_to_string(seal(path)).ok()?.trim().to_string();
    (hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit())).then_some(hash)
}

impl Model {
    pub fn entry(self, root: &Path) -> Entry {
        let path = root.join(self.file);
        let sha256 = self
            .sha256
            .map(str::to_string)
            .or_else(|| cached_hash(&path));
        Entry {
            id: self.id,
            name: self.name,
            usage: self.usage,
            license: self.license,
            bytes: self.bytes,
            revision: self.revision,
            url: self.url,
            integrity: if self.sha256.is_some() {
                "pinned_sha256"
            } else {
                "official_asset_size_and_local_sha256"
            },
            ready: sha256.is_some()
                && fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == self.bytes),
            sha256,
            local_path: path,
            cpu_fallback: (self.id == "ben2_base").then(|| Box::new(BEN_CPU.entry(root))),
        }
    }
    pub fn verify(
        self,
        root: &Path,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<PathBuf, String> {
        self.verify_progress(root, check, |_| {})
    }
    pub fn verify_progress(
        self,
        root: &Path,
        check: impl Fn() -> Result<(), String>,
        mut progress: impl FnMut(u64),
    ) -> Result<PathBuf, String> {
        let entry = self.entry(root);
        let expected = entry
            .sha256
            .filter(|_| entry.ready)
            .ok_or_else(|| format!("请先下载模型 {}", self.id))?;
        let file = File::open(&entry.local_path).map_err(msg)?;
        let mut last = std::time::Instant::now();
        let (bytes, actual) = copy_hash(file, io_sink(), self.bytes, &check, |n| {
            if last.elapsed().as_millis() >= 250 {
                progress(n);
                last = std::time::Instant::now();
            }
        })?;
        if bytes != self.bytes || !actual.eq_ignore_ascii_case(&expected) {
            return Err(format!("{} 完整性校验失败，请移除后重新下载", self.name));
        }
        Ok(entry.local_path)
    }
}

pub(crate) fn get(id: &str) -> Result<Model, String> {
    MODELS
        .iter()
        .copied()
        .chain([BEN_CPU])
        .find(|m| m.id == id)
        .ok_or_else(|| format!("未知抠图模型：{id}"))
}

fn msg(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn io_sink() -> std::io::Sink {
    std::io::sink()
}

pub(crate) fn copy_hash(
    mut src: impl Read,
    mut dest: impl Write,
    expected: u64,
    check: impl Fn() -> Result<(), String>,
    mut progress: impl FnMut(u64),
) -> Result<(u64, String), String> {
    let mut n = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    let mut hash = Sha256::new();
    loop {
        check()?;
        let read = src.read(&mut buf).map_err(msg)?;
        if read == 0 {
            break;
        }
        n += read as u64;
        if n > expected {
            return Err("模型超过固定体积，下载已中止".into());
        }
        dest.write_all(&buf[..read]).map_err(msg)?;
        hash.update(&buf[..read]);
        progress(n);
    }
    check()?;
    dest.flush().map_err(msg)?;
    Ok((n, format!("{:x}", hash.finalize())))
}

pub(crate) fn download(
    root: &Path,
    model: Model,
    job: &Job,
    mut progress: impl FnMut(u64, u64),
) -> Result<Entry, String> {
    fs::create_dir_all(root).map_err(msg)?;
    let dest = root.join(model.file);
    if dest.exists() {
        model.verify(root, || job.check())?;
        progress(model.bytes, model.bytes);
        return Ok(model.entry(root));
    }
    job.check()?;
    let scratch = crate::alpha::Scratch::new(root, "ai-download")?;
    let part = scratch.0.join("model.onnx.part");
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&part)
        .map_err(msg)?;
    let hash = fetch(
        &file,
        model.name,
        model.url,
        model.bytes,
        model.sha256,
        job,
        progress,
    )?;
    file.sync_all().map_err(msg)?;
    drop(file);
    job.check()?;
    if model.sha256.is_none() {
        let tmp_seal = scratch.0.join("sha256");
        fs::write(&tmp_seal, &hash).map_err(msg)?;
        fs::rename(&tmp_seal, seal(&dest)).map_err(msg)?;
    }
    fs::rename(part, dest).map_err(msg)?;
    Ok(model.entry(root))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_is_pinned_and_rejects_oversized_bytes() {
        assert_eq!(MODELS.len(), 4);
        assert!(all().all(|m| m.url.contains(m.revision)));
        assert!(lookup("../weights").is_err());
        assert!(get("../weights").is_err());
        assert!(copy_hash(&b"ab"[..], io_sink(), 1, || Ok(()), |_| {}).is_err());
    }

    #[test]
    #[ignore = "downloads the fixed public OCR model"]
    fn download_and_verify_ocr() -> Result<(), String> {
        let dir = crate::alpha::Scratch::new(&std::env::temp_dir(), "test-ocr")?;
        let mut received = 0;
        let entry = download(&dir.0, TEXT, &Job::new(), |n, _| received = n)?;
        assert!(entry.ready);
        assert_eq!(received, TEXT.bytes);
        TEXT.verify(&dir.0, || Ok(()))?;
        Ok(())
    }

    #[test]
    fn cancel_does_not_publish_partial_model() {
        let tmp = crate::alpha::Scratch::new(&std::env::temp_dir(), "matting-cancel-test").unwrap();
        let path = tmp.0.join("probe.onnx.part");
        {
            let part = File::create(&path).unwrap();
            let cancelled = std::cell::Cell::new(false);
            assert!(copy_hash(
                &b"abc"[..],
                part,
                3,
                || {
                    if cancelled.get() {
                        Err("取消".into())
                    } else {
                        Ok(())
                    }
                },
                |_| cancelled.set(true)
            )
            .is_err());
            assert!(!tmp.0.join("probe.onnx").exists());
        }
        let root = tmp.0.clone();
        drop(tmp);
        assert!(!root.exists());
    }
}

pub const SR: Model = Model {
    id: "real_esrgan_x2",
    name: "Real-ESRGAN 2×",
    usage: &["upscale","image","video"],
    license: "BSD-3-Clause",
    kind: Kind::Upscale,
    file: "real_esrgan_x2.onnx",
    bytes: 67073434,
    revision: "09f741bac80a246b407da3ee902bf5f3291b602f",
    url: "https://huggingface.co/SceneWorks/real-esrgan-onnx/resolve/09f741bac80a246b407da3ee902bf5f3291b602f/real_esrgan_x2.onnx",
    sha256: Some("7115ba92e8a1bfa63d68558ef006ef3d91273a068d321b1439f8bb1c9179002c"),
};
pub const TEXT: Model = Model {
    id: "text",
    name: "PP-OCRv3",
    usage: &["text"],
    license: "Apache-2.0",
    kind: Kind::Text,
    file: "text_detection_cn_ppocrv3_2023may.onnx",
    bytes: 2423490,
    revision: "c299e81aedeaf5d4f741fccccea491fb32db005f",
    url: "https://huggingface.co/opencv/text_detection_ppocr/resolve/c299e81aedeaf5d4f741fccccea491fb32db005f/text_detection_cn_ppocrv3_2023may.onnx",
    sha256: Some("03f550c6b406fda8bf54bd8327815f6c7e2edd98cea02348c93d879254366587"),
};
pub fn all() -> impl Iterator<Item = Model> {
    [SR, TEXT]
        .into_iter()
        .chain(MODELS.iter().copied())
        .chain([BEN_CPU])
}
pub fn lookup(id: &str) -> Result<Model, String> {
    all()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("未知模型：{id}"))
}

pub fn fetch(
    file: &File,
    name: &str,
    url: &str,
    size: u64,
    sha256: Option<&str>,
    job: &Job,
    mut progress: impl FnMut(u64, u64),
) -> Result<String, String> {
    let curl = PathBuf::from(std::env::var_os("SystemRoot").ok_or("缺少系统目录")?)
        .join("System32/curl.exe");
    let mut command = std::process::Command::new(curl);
    command.creation_flags(0x08000000).args([
        "-q",
        "-fsSL",
        "--proto",
        "=https",
        "--connect-timeout",
        "15",
        "--speed-time",
        "30",
        "--speed-limit",
        "1",
    ]);
    if let Some(proxy) = system_proxy() {
        command.env("HTTPS_PROXY", proxy);
    }
    command.arg(url);
    let (mut process, _, stream) = Process::spawn(job, &mut command, false, true)?;
    progress(0, size);
    let mut last = std::time::Instant::now();
    let (bytes, hash) = copy_hash(
        std::io::BufReader::new(stream.unwrap()),
        file,
        size,
        || job.check(),
        |n| {
            if n == size || last.elapsed().as_millis() >= 200 {
                progress(n, size);
                last = std::time::Instant::now();
            }
        },
    )?;
    process
        .finish(job)
        .map_err(|e| format!("无法下载 {name}：{e}"))?;
    if bytes != size || sha256.is_some_and(|wanted| wanted != hash) {
        return Err(format!("{} 下载完整性校验失败", name));
    }
    Ok(hash)
}

fn system_proxy() -> Option<String> {
    if std::env::var_os("HTTPS_PROXY").is_some() {
        return None;
    }
    let settings = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    if settings.get_value::<u32, _>("ProxyEnable").ok()? != 1 {
        return None;
    }
    let servers: String = settings.get_value("ProxyServer").ok()?;
    if !servers.contains('=') {
        return Some(servers);
    }
    servers
        .split(';')
        .find_map(|p| p.trim().strip_prefix("https=").map(str::to_string))
}
