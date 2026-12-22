//! Detect the same card we will expose to the isolated worker.
use super::{cuda::Bundle, Result};
use std::{
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::Path,
    process::Command,
};
use windows_sys::Win32::{
    Storage::FileSystem::GetDiskFreeSpaceExW,
    System::SystemInformation::GetPhysicallyInstalledSystemMemory,
};

const GIB: u64 = 1 << 30;
struct Gpu {
    uuid: String,
    mib: u64,
    sm: u32,
    driver: u32,
    free: u64,
}
pub struct Hardware {
    cards: Vec<Gpu>,
    cuda: Option<(u32, u32)>,
    ram: u64,
    disk: Option<u64>,
}

fn card(line: &str) -> Option<Gpu> {
    let mut fields = line.split(',').map(str::trim);
    Some(Gpu {
        uuid: fields.next()?.to_owned(),
        mib: fields.next()?.parse().ok()?,
        sm: fields.next()?.replace('.', "").parse().ok()?,
        driver: fields.next()?.replace('.', "").parse().ok()?,
        free: fields.next()?.parse().ok()?,
    })
}

fn cuda_version(output: &[u8]) -> Option<(u32, u32)> {
    // Windows nvidia-smi may include process paths in the local code page.
    let xml = String::from_utf8_lossy(output);
    let s = xml.split_once("<cuda_version>")?.1.split_once('<')?.0;
    let (major, minor) = s.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

impl Hardware {
    pub fn detect(root: &Path) -> Self {
        let mut ram = 0;
        let mut free = 0;
        let base = root.ancestors().find(|p| p.is_dir()).unwrap_or(root);
        let path: Vec<_> = base.as_os_str().encode_wide().chain([0]).collect();
        let disk = unsafe {
            GetPhysicallyInstalledSystemMemory(&mut ram);
            (GetDiskFreeSpaceExW(
                path.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) != 0)
                .then_some(free)
        };
        let query = |args: &[&str]| {
            let root = std::env::var_os("SystemRoot")?;
            Command::new(Path::new(&root).join("System32/nvidia-smi.exe"))
                .creation_flags(0x08000000)
                .args(args)
                .output()
                .ok()
                .filter(|r| r.status.success())
                .map(|r| r.stdout)
        };
        let cards: Vec<_> = query(&[
            "--query-gpu=uuid,memory.total,compute_cap,driver_version,memory.free",
            "--format=csv,noheader,nounits",
        ])
        .map(|r| String::from_utf8_lossy(&r).lines().filter_map(card).collect())
        .unwrap_or_default();
        let cuda = if cards.is_empty() {
            None
        } else {
            query(&["-q", "-x"]).as_deref().and_then(cuda_version)
        };
        Self {
            cards,
            cuda,
            ram: ram / 1024 / 1024,
            disk,
        }
    }

    pub fn check(&self, model: &Bundle, missing: u64, run: bool) -> Result<&str> {
        let mut reasons = Vec::new();
        let mut cards = self.cards.iter().filter(|g| g.sm >= 80).collect::<Vec<_>>();
        let (driver, cuda) = if model.id == "recavsr" {
            (58000, (13, 0))
        } else {
            (57261, (12, 8))
        };
        if self.cards.is_empty() {
            reasons.push("未检测到 NVIDIA 显卡，请检查驱动后重试".to_string());
        } else if cards.is_empty() {
            reasons.push("需要支持新一代计算功能的 NVIDIA 显卡（算力 8.0 以上）".into());
        } else {
            cards.retain(|g| g.driver >= driver);
            if !cards.is_empty() && self.cuda.is_none() {
                reasons.push("无法读取 NVIDIA 驱动支持的 CUDA 版本，请检查 nvidia-smi 后重新检测".into());
            } else if cards.is_empty() || self.cuda < Some(cuda) {
                reasons.push(format!(
                    "请将 NVIDIA 驱动更新至 {}.{:02} 或更高版本",
                    driver / 100,
                    driver % 100
                ));
            } else {
                // WDDM withholds some of the nominal memory (e.g. 16 GB reports 16311 MiB).
                cards.retain(|g| g.mib + 256 >= model.vram * 1024);
                if cards.is_empty() {
                    reasons.push(format!("需要 {} GB 显存", model.vram));
                } else if run && cards.iter().all(|g| g.free < model.free * 1024) {
                    reasons.push(format!("请先腾出 {} GB 显存", model.free));
                }
            }
        }
        if self.ram < model.ram {
            reasons.push(format!("需要 {} GB 内存", model.ram));
        }
        if missing > 0 {
            let need = missing + GIB;
            match self.disk {
                None => reasons.push("无法读取模型目录的可用空间".into()),
                Some(n) if n < need => reasons.push(format!(
                    "模型所在磁盘需要 {:.1} GB 可用空间",
                    (need as f64 / GIB as f64 * 10.).ceil() / 10.
                )),
                _ => (),
            }
        }
        if !reasons.is_empty() {
            return Err(reasons.join("，"));
        }
        cards
            .into_iter()
            .max_by_key(|g| g.free)
            .map(|g| g.uuid.as_str())
            .ok_or("没有可用的显卡".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::cuda::get;
    #[test]
    fn non_utf8_process_path_does_not_hide_cuda_version() {
        let xml = b"<cuda_version>13.0</cuda_version><process_name>D:\\\xb2\xe2\xca\xd4\\python.exe</process_name>";
        assert_eq!(cuda_version(xml), Some((13, 0)));
        assert_eq!(cuda_version(b"<cuda_version>N/A</cuda_version>"), None);
    }

    #[test]
    fn download_and_run_have_different_limits() {
        let m = get("recavsr").unwrap();
        let mut h = Hardware {
            cards: vec![card("GPU-a, 16311, 12.0, 581.80, 5000").unwrap()],
            cuda: Some((13, 0)),
            ram: 64,
            disk: Some(13 * GIB),
        };
        assert_eq!(h.check(m, 11 * GIB, false).unwrap(), "GPU-a");
        h.cuda = Some((12, 8));
        assert!(h.check(m, 0, false).unwrap_err().contains("驱动"));
        assert!(h.check(get("hypir").unwrap(), 0, false).is_ok());
        h.cuda = Some((13, 0));
        assert!(h.check(m, 0, true).unwrap_err().contains("腾出"));
        h.disk = Some(GIB);
        assert!(h.check(m, 1, false).unwrap_err().contains("磁盘"));
        assert!(h.check(m, 0, false).is_ok());
        h.cards[0].mib = 8192;
        h.ram = 8;
        let error = h.check(m, 0, false).unwrap_err();
        assert!(error.contains("16 GB 显存") && error.contains("内存"));
        h.cards
            .push(card("GPU-b, 24000, 7.5, 581.80, 20000").unwrap());
        assert!(h.check(m, 0, false).unwrap_err().contains("显存"));
        h.cards[0].driver = 55000;
        assert!(h.check(m, 0, false).unwrap_err().contains("驱动"));
        h.cards.clear();
        assert!(h.check(m, 0, false).is_err());
    }
}
