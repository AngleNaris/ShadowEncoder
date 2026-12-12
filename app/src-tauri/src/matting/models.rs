use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Rvm,
    Ben,
    BenUpstream,
    BiRef,
}

#[derive(Clone, Copy)]
pub(super) struct Model {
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

pub(super) const RVM_MOBILE: Model = Model {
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
pub(super) const BEN_CPU: Model = Model {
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
pub(super) const MODELS: &[Model] = &[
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
    ready: bool,
    local_path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    cpu_fallback: Option<Box<Entry>>,
}

fn seal(path: &Path) -> PathBuf {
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
        let entry = self.entry(root);
        let expected = entry
            .sha256
            .filter(|_| entry.ready)
            .ok_or_else(|| format!("请先下载模型 {}", self.id))?;
        let file = File::open(&entry.local_path).map_err(msg)?;
        let (bytes, actual) = copy_hash(file, io_sink(), self.bytes, &check, |_| {})?;
        if bytes != self.bytes || !actual.eq_ignore_ascii_case(&expected) {
            return Err(format!("{} 完整性校验失败，请移除后重新下载", self.name));
        }
        Ok(entry.local_path)
    }
}

pub(super) fn get(id: &str) -> Result<Model, String> {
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

fn copy_hash(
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

pub(super) fn download(
    root: &Path,
    model: Model,
    check: impl Fn() -> Result<(), String>,
    mut progress: impl FnMut(u64, u64),
) -> Result<Entry, String> {
    fs::create_dir_all(root).map_err(msg)?;
    let dest = root.join(model.file);
    if dest.exists() {
        model.verify(root, &check)?;
        progress(model.bytes, model.bytes);
        return Ok(model.entry(root));
    }
    check()?;
    let scratch = crate::alpha::Scratch::new(root, "matting-model")?;
    let part = scratch.0.join("model.onnx.part");
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&part)
        .map_err(msg)?;
    let client = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(10))
        .timeout_read(std::time::Duration::from_secs(3))
        .build();
    let response = client
        .get(model.url)
        .call()
        .map_err(|e| format!("无法下载 {}：{e}", model.name))?;
    progress(0, model.bytes);
    let mut last = std::time::Instant::now();
    let (bytes, hash) = copy_hash(response.into_reader(), &file, model.bytes, &check, |n| {
        if n == model.bytes || last.elapsed().as_millis() >= 200 {
            progress(n, model.bytes);
            last = std::time::Instant::now();
        }
    })?;
    if bytes != model.bytes || model.sha256.is_some_and(|wanted| wanted != hash) {
        return Err(format!("{} 下载完整性校验失败", model.name));
    }
    file.sync_all().map_err(msg)?;
    drop(file);
    check()?;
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
        assert!(MODELS.iter().all(|m| m.url.contains(m.revision)));
        assert!(get("../weights").is_err());
        assert!(copy_hash(&b"ab"[..], io_sink(), 1, || Ok(()), |_| {}).is_err());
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
