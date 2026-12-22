//! Hard-coded manifests only. Never accept a URL, worker or relative filename over IPC.
use super::{
    hardware::Hardware,
    kandinsky,
    media::msg,
    models::{self, Kind, Model},
    runtime, Job, Result,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct Bundle {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
    pub suffix: &'static str,
    pub scales: &'static [usize],
    license: &'static str,
    folder: &'static str,
    pub vram: u64,
    pub ram: u64,
    pub free: u64,
    pub source: Model,
    files: &'static [Model],
}
macro_rules! part {
    (seed, $file:literal, $size:literal, $hash:literal) => {
        part!(
            $file,
            $size,
            $hash,
            "09ced71023636e9bc8cdf9cdecfb2625d1e691e8",
            "https://huggingface.co/numz/SeedVR2_comfyUI/resolve/",
            "/"
        )
    };
    (lora, $file:literal, $size:literal, $hash:literal) => {
        part!(
            $file,
            $size,
            $hash,
            "0954d1026903bc0dc05248910663fce2d4231430",
            "https://huggingface.co/lxq007/HYPIR/resolve/",
            "/"
        )
    };
    (sd2, $file:literal, $size:literal, $hash:literal) => {
        part!(
            $file,
            $size,
            $hash,
            "4e63672c03103b6c636b8fb4119ba982469b2955",
            "https://huggingface.co/sd2-community/stable-diffusion-2-1-base/resolve/",
            "/"
        )
    };
    (flash, $file:literal, $size:literal, $hash:literal) => {
        part!(
            $file,
            $size,
            $hash,
            "46b79520946ac67dec94d1566490690953c7debc",
            "https://huggingface.co/ruchangyao/FlashVSR_plus/resolve/",
            "/"
        )
    };
    (reca, $file:literal, $size:literal, $hash:literal) => {
        part!(
            $file,
            $size,
            $hash,
            "9c874580eedeea516f31ee1f7c562a311dbf9cf7",
            "https://huggingface.co/kopper/ReCaVSR/resolve/",
            "/"
        )
    };
    (configs, $file:literal, $size:literal, $hash:literal) => {
        part!(
            $file,
            $size,
            $hash,
            "304b01ea0a02e3510e93a0f136c2be76727f437c",
            "https://raw.githubusercontent.com/kopperx/ReCaVSR/",
            "/checkpoints/"
        )
    };
    ($file:literal,$size:literal,$hash:literal,$rev:literal,$base:literal,$dir:literal) => {
        Model {
            id: $file,
            name: $file,
            usage: &["upscale"],
            license: "",
            kind: Kind::Upscale,
            file: $file,
            bytes: $size,
            sha256: Some($hash),
            revision: $rev,
            url: concat!($base, $rev, $dir, $file),
        }
    };
}
macro_rules! upstream {
    ($repo:literal, $rev:literal, $size:literal, $hash:literal) => {
        Model {
            id: $repo,
            name: concat!($repo, " 上游实现"),
            file: concat!("source-", $rev, ".zip"),
            usage: &["upscale"],
            license: "",
            kind: Kind::Upscale,
            bytes: $size,
            sha256: Some($hash),
            revision: $rev,
            url: concat!("https://codeload.github.com/", $repo, "/zip/", $rev),
        }
    };
}

pub const TRITON: Model = Model {
    id: "triton-windows",
    name: "Triton Windows",
    file: "triton_windows-3.6.0.post26-cp313-cp313-win_amd64.whl",
    usage: &["upscale"],
    license: "",
    kind: Kind::Upscale,
    bytes: 47402101,
    sha256: Some("033f3d50c6a0e4539a3ccfa042304dbf76bf79155f382f9c09d010323d5a9a32"),
    revision: "3.6.0.post26",
    url: "https://files.pythonhosted.org/packages/2e/69/7579a5da5d8c5372711bb4b99a185ad35eae6c7549d85b9f75171e06832b/triton_windows-3.6.0.post26-cp313-cp313-win_amd64.whl",
};

pub static ALL: &[Bundle] = &[
    Bundle {
        id: kandinsky::ID,
        name: kandinsky::NAME,
        kind: "image",
        suffix: "_Kandinsky_2x",
        scales: &[1, 2, 4],
        license: "MIT · VAE Apache-2.0",
        folder: kandinsky::DIR,
        vram: 12,
        ram: 16,
        free: 10,
        source: upstream!(
            "kandinskylab/kandinsky-image-sr", "908daa1a26cf942b1ecb06a0b02cab5776e39bb6", 2656451,
            "9375a14eca8f2f5c2a57fa3c13b0e39140fd21c358f3689716785a9f7eaccf96"
        ),
        files: kandinsky::FILES,
    },
    Bundle {
        id: "seedvr2",
        name: "SeedVR2 3B",
        kind: "image",
        license: "Apache-2.0",
        folder: "seedvr2",
        suffix: "_SeedVR2_2x",
        scales: &[2, 3, 4],
        vram: 12,
        ram: 24,
        free: 9,
        source: upstream!(
            "numz/ComfyUI-SeedVR2_VideoUpscaler", "f7362118d67db1045f4374428a0f5c814c7d0b7a", 4864955,
            "f12c9a0219e5f799bfe6341bddb53275ee3f7eadc1bcd79e271d0fc0c719b662"
        ),
        files: &[
            part!(
                seed,
                "ema_vae_fp16.safetensors",
                501324814,
                "20678548f420d98d26f11442d3528f8b8c94e57ee046ef93dbb7633da8612ca1"
            ),
            part!(
                seed,
                "seedvr2_ema_3b_fp16.safetensors",
                6783018808,
                "2fd0e03a3dad24e07086750360727ca437de4ecd456f769856e960ae93e2b304"
            ),
        ],
    },
    Bundle {
        id: "hypir",
        name: "HYPIR",
        kind: "image",
        license: "HYPIR 协议 · 仅限非商业，需确认授权 · SD 2.1 Open RAIL++-M",
        folder: "hypir",
        suffix: "_HYPIR_2x",
        scales: &[1, 2, 3, 4],
        vram: 8,
        ram: 16,
        free: 6,
        source: upstream!(
            "XPixelGroup/HYPIR", "b61d107c6cef38f01a93c7833558869731cfa8c1", 7605288,
            "b9c8c8b12b1b544dab704ae7a71e0d560f346f939124fd175560485c18662e5d"
        ),
        files: &[
            part!(
                lora,
                "HYPIR_sd2.pth",
                1038090392,
                "d538a2cb925451fab1f75adfe715ac2b1c8bb12fa32a0851ba01be2347b354d6"
            ),
            part!(
                sd2,
                "scheduler/scheduler_config.json",
                346,
                "11ac5627d7df0fa344b875c4b5722b1767a8a2aa1684c2cf8b4d614300127234"
            ),
            part!(
                sd2,
                "text_encoder/config.json",
                613,
                "7e33bfc475f6cf76e69b28b101993ca834d1f22ff4d35caefde32d63d4f42fba"
            ),
            part!(
                sd2,
                "text_encoder/model.safetensors",
                1361597018,
                "cce6febb0b6d876ee5eb24af35e27e764eb4f9b1d0b7c026c8c3333d4cfc916c"
            ),
            part!(
                sd2,
                "tokenizer/merges.txt",
                524619,
                "9fd691f7c8039210e0fced15865466c65820d09b63988b0174bfe25de299051a"
            ),
            part!(
                sd2,
                "tokenizer/special_tokens_map.json",
                460,
                "f118ab3a983206e4f32583448de6bd6aae4ee21869135cef1f5848a753cdaab6"
            ),
            part!(
                sd2,
                "tokenizer/tokenizer_config.json",
                807,
                "d562b18a0c6d32a168fce3d7a342fce64579ebacffb98fb71b0affc494fc32d8"
            ),
            part!(
                sd2,
                "tokenizer/vocab.json",
                1059962,
                "e089ad92ba36837a0d31433e555c8f45fe601ab5c221d4f607ded32d9f7a4349"
            ),
            part!(
                sd2,
                "unet/config.json",
                911,
                "ce0c6d379e3b1d3e1f79338de70c80a1e36f17a6372439a8249b6fb0dfa1b608"
            ),
            part!(
                sd2,
                "unet/diffusion_pytorch_model.safetensors",
                3463726498,
                "6dfae3e5f7d459b50f4b0850ead945972c75bb0e1897628933e169eb43974214"
            ),
            part!(
                sd2,
                "vae/config.json",
                553,
                "424117cb534ce03497c41305ed868980123917b2b6abba4bbaa615e968772903"
            ),
            part!(
                sd2,
                "vae/diffusion_pytorch_model.safetensors",
                334643276,
                "a1d993488569e928462932c8c38a0760b874d166399b14414135bd9c42df5815"
            ),
        ],
    },
    Bundle {
        id: "flashvsr_plus",
        name: "FlashVSR+ Turbo",
        kind: "video",
        license: "Apache-2.0",
        folder: "flashvsr_plus",
        suffix: "_FlashVSR_Plus_2x",
        scales: &[2, 3, 4],
        vram: 12,
        ram: 32,
        free: 10,
        source: upstream!(
            "OpenImagingLab/FlashVSR_Plus", "b515ffc6dba57fdc9ad84c66cadd87d05f27590a", 8943306,
            "f67fb7632222063cd490a8ef1a359f2f7828a06e6f8b67ca7bb95a6d636bc3ad"
        ),
        files: &[
            part!(
                flash,
                "TCDecoder.ckpt",
                189018333,
                "e224bdcf2f52745cbf4d393ff5374c2ba09e90285d5d19062d2bf63b915b6161"
            ),
            part!(
                flash,
                "turbo/dit.safetensors",
                5676070392,
                "7862b92178176fa3aebc34c6c071daca6b56ab1dddb8e7ff9a01c47f5226ec8b"
            ),
            part!(
                flash,
                "turbo/lq_proj_in.safetensors",
                1151384272,
                "e77b378ae12342eefbb58f924256f362a151b93ce73dd32808fcdaca9c051496"
            ),
        ],
    },
    Bundle {
        id: "recavsr",
        name: "ReCaVSR",
        kind: "video",
        license: "Apache-2.0",
        folder: "recavsr",
        suffix: "_ReCaVSR_2x",
        scales: &[2, 3, 4],
        vram: 16,
        ram: 32,
        free: 12,
        source: upstream!(
            "kopperx/ReCaVSR", "304b01ea0a02e3510e93a0f136c2be76727f437c", 41916235,
            "6308b8c0e61c30c5628215d63bdfd191a82481561c9b9d31bf96e64117008c39"
        ),
        files: &[
            part!(
                reca,
                "flashdecoder.safetensors",
                228723776,
                "f4feb3e7b0b65f98e15bb709a1ba28dfaada7c06bf7fc0ce4cdbcb58803034e8"
            ),
            part!(
                reca,
                "prompt.safetensors",
                4194392,
                "325ee3b5ec7d8bd43bc7ab186be5272dec0877c04e7c01a46fd0893260c9c6a5"
            ),
            part!(
                reca,
                "transformer.safetensors",
                10603673624,
                "a43bc91689de37d286bfb1068e90049b2e121bbabb1cf4e6f5e9a801107e23ae"
            ),
            part!(
                configs,
                "flashdecoder_config.json",
                88,
                "d89abe4c6b223d9a71fb975ac0037ef0bd792515f666a17446d8b92f9f42068c"
            ),
            part!(
                configs,
                "model_config.json",
                1145,
                "0b4bd69d5b05304861559cdcd079a3b0e6f72c295ab88d16293d612900d9c9bf"
            ),
            part!(
                configs,
                "vae_config.json",
                1599,
                "c50287da17bf094fbd67c328970725c43913ec7467affc055621cf235de48ee2"
            ),
        ],
    },
];
pub fn get(id: &str) -> Option<&'static Bundle> {
    ALL.iter().find(|m| m.id == id)
}
pub const RUNTIME_ID: &str = "encoder-cuda";
const PACKAGES: &str = "encoder-cuda-1.0.0-packages.txt";
const EXPECTED_PACKAGES: &str = include_str!("../../../../docs/encoder-cuda-1.0.0-packages.txt");
const INSTALL: &str = "请在模型管理中安装 Encoder CUDA 1.0.0，再从 Manager 重启。共享 PyTorch 2.7.1 不适用";
const REPAIR: &str = "Encoder CUDA 文件缺失或版本不匹配，请在 Manager 修复 encoder-cuda 1.0.0 后重启";

pub struct Python {
    pub exe: PathBuf,
    pub shared: PathBuf,
    pub packages: PathBuf,
}

fn managed_root(entry: &Value) -> Result<PathBuf> {
    if entry["source"] != "managed" || entry["version"] != "1.0.0" {
        return Err(INSTALL.into());
    }
    let env = &entry["env"];
    let root = PathBuf::from(env["SHADOW_RUNTIME_ENCODER_CUDA_ROOT"].as_str().ok_or(REPAIR)?);
    let exe = root.join("env/python.exe");
    if !root.is_absolute()
        || env["SHADOW_RUNTIME_ENCODER_CUDA_PYTHON"].as_str().map(Path::new) != Some(&exe)
    {
        return Err(REPAIR.into());
    }
    Ok(root)
}

// Import Torch once per app launch, not once per model. Workers recheck their selected GPU.
fn probe_torch(py: &Python) -> Result<()> {
    use std::os::windows::process::CommandExt;
    static READY: std::sync::Mutex<Option<(PathBuf, Result<()>)>> = std::sync::Mutex::new(None);
    let mut cached = READY.lock().map_err(msg)?;
    if let Some((exe, result)) = cached.as_ref() {
        if exe == &py.exe {
            return result.clone();
        }
    }
    let check = "import sys; sys.path.insert(0,sys.argv[1]); import torch; \
        sys.exit(1 if sys.version_info[:3]!=(3,13,15) or sys.maxsize!=2**63-1 or torch.__version__!='2.11.0+cu128' \
        or torch.version.cuda!='12.8' else 0 if torch.cuda.is_available() else 2)";
    let result = std::process::Command::new(&py.exe)
        .creation_flags(0x08000000)
        .args(["-I", "-B", "-S", "-X", "utf8", "-c", check])
        .arg(&py.shared)
        .env("OMP_NUM_THREADS", "1")
        .output();
    let status = match result.ok().and_then(|out| out.status.code()) {
        Some(0) => Ok(()),
        Some(2) => Err("PyTorch 未检测到可用 CUDA 设备，请检查 NVIDIA 驱动并重启应用".into()),
        _ => Err("无法加载 Python 3.13 / PyTorch 2.11.0+cu128，请在 Manager 修复 Encoder CUDA".into()),
    };
    *cached = Some((py.exe.clone(), status.clone()));
    status
}

pub fn entries(root: &Path) -> Vec<Value> {
    let hw = Hardware::detect(root);
    ALL.iter().map(|m| m.entry(root, &hw)).collect()
}
impl Bundle {
    pub fn directory(&self, root: &Path) -> PathBuf {
        root.join(self.folder)
    }
    fn parts(&self) -> impl Iterator<Item = Model> {
        std::iter::once(self.source)
            .chain((self.id == "recavsr").then_some(TRITON))
            .chain(self.files.iter().copied())
    }

    fn missing(&self, dir: &Path) -> u64 {
        self.parts()
            .filter(|f| !f.entry(dir).ready)
            .map(|f| f.bytes)
            .sum()
    }
    fn entry(&self, root: &Path, hw: &Hardware) -> Value {
        let dir = self.directory(root);
        let missing = self.missing(&dir);
        let reason = hw.check(self, missing, false).err();
        let env = self.python().err();
        let runtime_ready = env.is_none();
        let compatible = reason.is_none();
        json!({
        "id":self.id,"name":self.name,"label":self.name,"usage":["upscale",self.kind],"kind":self.kind,
        "license":self.license,"revision":self.files[0].revision,"bytes":self.parts().map(|f|f.bytes).sum::<u64>(),
        "localPath":dir,"ready":missing==0,"installed":missing==0,"present":self.parts().any(|f|dir.join(f.file).is_file()),
        "runtimeReady":runtime_ready,"compatible":compatible,"suffix":self.suffix,"scales":self.scales,
        "requirements":format!("{} GB 显存 · {} GB 内存",self.vram,self.ram),
        "downloadReason":reason,"runtimeReason":env,"reason":reason.or(env).unwrap_or_default()
        })
    }

    pub fn action(
        &self,
        root: &Path,
        action: &str,
        job: &Job,
        progress: impl Fn(u64, u64),
    ) -> Result<()> {
        job.check()?;
        let dir = self.directory(root);
        if action == "download" {
            Hardware::detect(root).check(self, self.missing(&dir), false)?;
        }
        let total = self.parts().map(|f| f.bytes).sum();
        let mut done = 0;
        for part in self.parts() {
            job.check()?;
            let path = dir.join(part.file);
            match action {
                "download" if !path.exists() => {
                    fs::create_dir_all(path.parent().unwrap()).map_err(msg)?;
                    models::download(&dir, part, job, |n, _| progress(done + n, total))?;
                }
                "download" | "verify" => {
                    part.verify_progress(&dir, || job.check(), |n| progress(done + n, total))
                        .map_err(|e| format!("{} · {e}", part.file))?;
                }
                "remove" => {
                    if path.is_file() {
                        fs::remove_file(path).map_err(msg)?;
                    }
                }
                _ => return Err("未知模型操作".into()),
            }
            done += part.bytes;
            progress(done, total);
        }
        Ok(())
    }

    fn layer(&self) -> &'static str {
        match self.id {
            kandinsky::ID => "kandinsky",
            "flashvsr_plus" => "flashvsrplus",
            id => id,
        }
    }

    fn managed_python(&self, root: &Path) -> Result<Python> {
        let dir = root.join("layers").join(self.layer());
        let packages = dir.join("Lib/site-packages");
        let shared = root.join("env/Lib/site-packages");
        let exe = root.join("env/python.exe");
        let dep = match self.id {
            kandinsky::ID => "diffusers-0.43.0",
            "seedvr2" | "recavsr" => "diffusers-0.37.1",
            "hypir" => "diffusers-0.32.2",
            "flashvsr_plus" => "huggingface_hub-0.36.0",
            _ => return Err(REPAIR.into()),
        };
        if !exe.is_file() || !root.join("env/python313.dll").is_file()
            || !fs::read_to_string(root.join(PACKAGES)).map_err(|_| REPAIR)?.lines().eq(EXPECTED_PACKAGES.lines())
            || !shared.join("torch/lib/torch_cuda.dll").is_file()
            || !shared.join("torch-2.11.0+cu128.dist-info/METADATA").is_file()
            || !packages.join(format!("{dep}.dist-info/METADATA")).is_file()
        {
            return Err(REPAIR.into());
        }
        Ok(Python { exe, shared, packages })
    }

    pub fn python(&self) -> Result<Python> {
        if let Some(entry) = crate::runtime_entry(RUNTIME_ID) {
            let root = managed_root(&entry)?;
            for key in ["SHADOW_RUNTIME_ENCODER_CUDA_ROOT", "SHADOW_RUNTIME_ENCODER_CUDA_PYTHON"] {
                if std::env::var_os(key).is_some_and(|p| Some(Path::new(&p)) != entry["env"][key].as_str().map(Path::new)) {
                    return Err("Encoder CUDA 路径与清单不一致，请从 Manager 重新启动".into());
                }
            }
            let py = self.managed_python(&root)?;
            probe_torch(&py)?;
            return Ok(py);
        }
        if !cfg!(debug_assertions) || std::env::var_os("SHADOW_RUNTIMES_MANIFEST").is_some() {
            return Err(INSTALL.into());
        }
        let base = runtime::base().ok_or("找不到本地应用目录")?;
        let dir = base.join(if self.id == kandinsky::ID {
            "kandinsky-runtime-313".into()
        } else {
            format!("{}-runtime-313", self.id)
        });
        let hint = INSTALL;
        let cfg = fs::read_to_string(dir.join("pyvenv.cfg")).map_err(|_| hint)?;
        let home = cfg
            .lines()
            .find_map(|line| line.strip_prefix("home = "))
            .ok_or(hint)?;
        let exe = Path::new(home).join("python.exe");
        let packages = dir.join("Lib/site-packages");
        if !exe.is_absolute()
            || !exe.is_file()
            || !packages.join("torch/__init__.py").is_file()
        {
            return Err(hint.into());
        }
        Ok(Python { exe, shared: packages.clone(), packages })
    }

    pub fn device(&self, root: &Path) -> Result<String> {
        Ok(Hardware::detect(root).check(self, 0, true)?.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn managed_cuda_rejects_other_sources_and_mismatched_python() {
        let root = Path::new(r"C:\Users\新 用户\Encoder CUDA");
        let mut entry = json!({"source":"managed","version":"1.0.0","env":{
            "SHADOW_RUNTIME_ENCODER_CUDA_ROOT":root,
            "SHADOW_RUNTIME_ENCODER_CUDA_PYTHON":root.join("env/python.exe")
        }});
        assert_eq!(managed_root(&entry).unwrap(), root);
        assert!(get("hypir").unwrap().managed_python(root).is_err());
        entry["env"]["SHADOW_RUNTIME_ENCODER_CUDA_PYTHON"] = json!(root.join("python/python.exe"));
        assert!(managed_root(&entry).is_err());
        entry["env"]["SHADOW_RUNTIME_ENCODER_CUDA_PYTHON"] = json!(root.join("env/python.exe"));
        entry["source"] = json!("local");
        assert!(managed_root(&entry).is_err());
        entry["source"] = json!("managed");
        entry["version"] = json!("2.7.1");
        assert!(managed_root(&entry).is_err());
        entry["version"] = json!("1.0.0");
        entry["env"]["SHADOW_RUNTIME_ENCODER_CUDA_PYTHON"] = json!("python.exe");
        assert!(managed_root(&entry).is_err());
    }

    #[test]
    fn public_catalog_has_five_cuda_profiles_and_seven_onnx_entries() {
        assert_eq!(models::all().count(), 7);
        assert_eq!(ALL.iter().map(|m| m.id).collect::<Vec<_>>(),
            [kandinsky::ID, "seedvr2", "hypir", "flashvsr_plus", "recavsr"]);
        assert_eq!(ALL.iter().filter(|m| m.kind == "image").count(), 3);
        assert!(EXPECTED_PACKAGES.contains("[env/Lib/site-packages]"));
        for model in ALL {
            assert!(EXPECTED_PACKAGES.contains(&format!("[layers/{}/Lib/site-packages]", model.layer())));
        }
    }
    #[test]
    fn every_model_has_one_kind_and_valid_hashes() {
        for (index, b) in ALL.iter().enumerate() {
            assert!(matches!(b.kind, "image" | "video"));
            assert!(ALL[..index].iter().all(|other| other.id != b.id
                && other.folder != b.folder
                && other.suffix != b.suffix));
            assert!(b.scales.contains(&2));
            assert!(b.vram >= b.free);
            for f in b.parts() {
                assert!(f.sha256.unwrap().bytes().all(|c| c.is_ascii_hexdigit()));
                assert!(Path::new(f.file)
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_))));
            }
        }
    }
    #[test]
    fn upstream_code_is_required_even_with_cached_weights() -> Result<()> {
        let tmp = crate::alpha::Scratch::new(&std::env::temp_dir(), "code-test")?;
        for b in ALL {
            let dir = b.directory(&tmp.0);
            fs::create_dir_all(&dir).map_err(msg)?;
            assert!(b.source.url.starts_with("https://codeload.github.com/"));
            assert!(b.source.file.contains(b.source.revision));
            assert!(b.parts().filter(|p| p.file.ends_with(".whl")).count() == usize::from(b.id == "recavsr"));
            let only_code = Bundle { files: &[], ..*b };
            let before = only_code.missing(&dir);
            fs::write(dir.join(b.source.file), b"not code").map_err(msg)?;
            assert_eq!(only_code.missing(&dir), before);
            assert!(only_code.action(&tmp.0, "verify", &Job::new(), |_, _| {}).is_err());
            assert!(!EXPECTED_PACKAGES.contains("kandinsky-image-sr=="));
            assert!(!EXPECTED_PACKAGES.contains("triton-windows=="));
        }
        Ok(())
    }

    #[test]
    #[ignore = "reports the actual local GPU and model download decisions"]
    fn local_cuda_status() {
        let path = runtime::base().unwrap().join("matting-models");
        let status = entries(&path);
        for m in &status {
            println!(
                "{}: hardware={:?} installed={} runtime={}",
                m["id"], m["downloadReason"], m["ready"], m["runtimeReady"]
            );
        }
        assert_eq!(status.len(), 5);
    }
    #[test]
    fn manifests_are_pinned_and_removal_is_scoped() -> Result<()> {
        let tmp = crate::alpha::Scratch::new(&std::env::temp_dir(), "bundle-test")?;
        for m in ALL {
            let dir = m.directory(&tmp.0);
            for f in std::iter::once(&m.source).chain(m.files) {
                assert_eq!(f.sha256.unwrap().len(), 64);
                assert_eq!(f.revision.len(), 40);
                assert!(f.url.contains(f.revision) && f.url.starts_with("https://"));
                assert!(f.bytes > 0);
            }
            let file = dir.join(m.source.file);
            fs::create_dir_all(file.parent().unwrap()).map_err(msg)?;
            fs::write(dir.join("user.txt"), b"keep").map_err(msg)?;
            fs::write(&file, b"bad").map_err(msg)?;
            let job = Job::new();
            assert!(m.action(&tmp.0, "verify", &job, |_, _| {}).is_err());
            m.action(&tmp.0, "remove", &job, |_, _| {})?;
            assert!(!file.exists() && dir.join("user.txt").is_file());
            job.cancel();
            assert!(m
                .action(&tmp.0, "download", &job, |_, _| {})
                .unwrap_err()
                .contains("取消"));
        }
        Ok(())
    }
    #[test]
    #[ignore = "downloads upstream code, ReCaVSR Triton and small HYPIR / ReCaVSR configs"]
    fn complete_missing_configs() -> Result<()> {
        let tmp = crate::alpha::Scratch::new(&std::env::temp_dir(), "bundle-download")?;
        for (id, range) in [("hypir", 1..3), ("recavsr", 3..6)] {
            let full = get(id).unwrap();
            let configs = Bundle {
                files: &full.files[range],
                ..*full
            };
            assert!(configs.files.iter().all(|f| f.bytes < 2048));
            let job = Job::new();
            let dir = configs.directory(&tmp.0);
            configs.action(&tmp.0, "download", &job, |_, _| {})?;
            let first = configs.files[0];
            fs::remove_file(dir.join(first.file)).map_err(msg)?;
            assert_eq!(configs.missing(&dir), first.bytes);
            configs.action(&tmp.0, "download", &job, |_, _| {})?;
            configs.action(&tmp.0, "verify", &job, |_, _| {})?;
            configs.action(&tmp.0, "remove", &job, |_, _| {})?;
            assert!(!dir.join(first.file).exists());
        }
        Ok(())
    }

    #[test]
    #[ignore = "downloads only the three pinned ImageSR configuration files"]
    fn download_imagesr_configs() -> Result<()> {
        let tmp = crate::alpha::Scratch::new(&std::env::temp_dir(), "test-imagesr")?;
        for &part in &kandinsky::FILES[..3] {
            fs::create_dir_all(tmp.0.join(part.file).parent().unwrap()).map_err(msg)?;
            models::download(&tmp.0, part, &Job::new(), |_, _| {})?;
            part.verify(&tmp.0, || Ok(()))?;
        }
        Ok(())
    }
}
