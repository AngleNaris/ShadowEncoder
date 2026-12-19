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
    source: &'static str,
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
        source: "",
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
        source: "f7362118d67db1045f4374428a0f5c814c7d0b7a",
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
        license: "限非商业使用 · Open RAIL++-M",
        folder: "hypir",
        suffix: "_HYPIR_2x",
        scales: &[1, 2, 3, 4],
        vram: 8,
        ram: 16,
        free: 6,
        source: "b61d107c6cef38f01a93c7833558869731cfa8c1",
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
        source: "b515ffc6dba57fdc9ad84c66cadd87d05f27590a",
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
        source: "304b01ea0a02e3510e93a0f136c2be76727f437c",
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
pub const UNAVAILABLE: &str = "本版暂未开放五款 CUDA 模型，请使用 Real-ESRGAN 2×";
pub fn entries(root: &Path) -> Vec<Value> {
    if !cfg!(debug_assertions) { return Vec::new(); }
    let hw = Hardware::detect(root);
    ALL.iter().map(|m| m.entry(root, &hw)).collect()
}
impl Bundle {
    pub fn directory(&self, root: &Path) -> PathBuf {
        root.join(self.folder)
    }
    fn missing(&self, dir: &Path) -> u64 {
        self.files
            .iter()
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
        let compatible = reason.is_none() && (missing > 0 || runtime_ready);
        json!({
        "id":self.id,"name":self.name,"label":self.name,"usage":["upscale",self.kind],"kind":self.kind,
        "license":self.license,"revision":self.files[0].revision,"bytes":self.files.iter().map(|f|f.bytes).sum::<u64>(),
        "localPath":dir,"ready":missing==0,"installed":missing==0,"present":self.files.iter().any(|f|dir.join(f.file).is_file()),
        "runtimeReady":runtime_ready,"compatible":compatible,"suffix":self.suffix,"scales":self.scales,
        "requirements":format!("{} GB 显存 · {} GB 内存",self.vram,self.ram),
        "downloadReason":reason,"reason":reason.or(if missing==0 {env}else{None}).unwrap_or_default()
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
        let total = self.files.iter().map(|f| f.bytes).sum();
        let mut done = 0;
        for &part in self.files {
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

    pub fn python(&self) -> Result<(PathBuf, PathBuf, PathBuf)> {
        let base = runtime::base().ok_or("找不到本地应用目录")?;
        let dir = base.join(if self.source.is_empty() {
            "kandinsky-runtime-313".into()
        } else {
            format!("{}-runtime-313", self.id)
        });
        let hint = "请按超分使用说明安装此模型的运行环境";
        let cfg = fs::read_to_string(dir.join("pyvenv.cfg")).map_err(|_| hint)?;
        let home = cfg
            .lines()
            .find_map(|line| line.strip_prefix("home = "))
            .ok_or(hint)?;
        let exe = Path::new(home).join("python.exe");
        let packages = dir.join("Lib/site-packages");
        let src = dir.join(format!("source-{}", self.source));
        let installed = if self.source.is_empty() {
            packages.join("kandinsky_image_sr/__init__.py").is_file()
        } else {
            src.is_dir()
                && fs::read_to_string(dir.join("ready"))
                    .is_ok_and(|value| value.trim() == self.source)
        };
        if !exe.is_absolute()
            || !exe.is_file()
            || !packages.join("torch/__init__.py").is_file()
            || !installed
        {
            return Err(hint.into());
        }
        Ok((exe, packages, src))
    }

    pub fn device(&self, root: &Path) -> Result<String> {
        Ok(Hardware::detect(root).check(self, 0, true)?.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_model_has_one_kind_and_valid_hashes() {
        for (index, b) in ALL.iter().enumerate() {
            assert!(matches!(b.kind, "image" | "video"));
            assert!(ALL[..index].iter().all(|other| other.id != b.id
                && other.folder != b.folder
                && other.suffix != b.suffix));
            assert!(b.scales.contains(&2));
            assert!(b.vram >= b.free);
            for f in b.files {
                assert!(f.sha256.unwrap().bytes().all(|c| c.is_ascii_hexdigit()));
                assert!(Path::new(f.file)
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_))));
            }
        }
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
            for f in m.files {
                assert_eq!(f.sha256.unwrap().len(), 64);
                assert_eq!(f.revision.len(), 40);
                assert!(f.url.contains(f.revision) && f.url.starts_with("https://"));
                assert!(f.bytes > 0);
            }
            let file = dir.join(m.files[0].file);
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
    #[ignore = "requires compatible hardware and network for HYPIR and ReCaVSR configs"]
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
