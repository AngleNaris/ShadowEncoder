use super::*;
use crate::ai::{models, runtime};
use ort::{session::Session, value::Tensor};

pub(super) const GRAPH: &str = "72f3cc04d2b371632f9aba6cd802fb59051043578bb4e99af882c214804369a2";
const BYTES: u64 = 387602601;
pub(super) const WEIGHT: &str = "a5a3c2412649cc2384ec525ffd5180ce6c4778f43bed6108e0a1303de04d014e";
pub(super) const CONFIG: &str = "0b8eabc5ced92cefed116a3aca8f1e59d2a33dc4d376b9e86dfb9c072e1d280d";
const FILE: &str = "audiobox-pq/fp32-v1/pq.onnx";
const WINDOW: usize = 160000;
const LIMIT: usize = 12;
const REPAIR: &str = "请在 Manager 检查或修复 Audiobox PQ，然后重启应用";

fn resolve(manifest: Option<&Path>, direct: Option<&Path>) -> Result<Option<PathBuf>> {
    let path = if let Some(file) = manifest {
        if !file.is_absolute() {
            return Err(REPAIR.into());
        }
        let registry: Value =
            serde_json::from_slice(&small_file(file).map_err(|_| REPAIR)?).map_err(|_| REPAIR)?;
        if registry["schemaVersion"] != 1 {
            return Err(REPAIR.into());
        }
        let models = registry["models"].as_object().ok_or(REPAIR)?;
        let Some(entry) = models.get("audiobox-pq") else {
            return if direct.is_none() {
                Ok(None)
            } else {
                Err(REPAIR.into())
            };
        };
        let path = Path::new(entry["path"].as_str().ok_or(REPAIR)?);
        if entry["source"] != "managed"
            || entry["version"] != "fp32-v1"
            || entry["sha256"] != GRAPH
            || entry["bytes"] != BYTES
            || direct.is_some_and(|p| p != path)
        {
            return Err(REPAIR.into());
        }
        path.to_owned()
    } else if let Some(path) = direct {
        path.to_owned()
    } else {
        return Ok(None);
    };
    if !path.is_absolute() || !path.is_file() {
        return Err(REPAIR.into());
    }
    Ok(Some(path))
}

fn managed() -> Result<Option<PathBuf>> {
    resolve(
        std::env::var_os("SHADOW_MODELS_MANIFEST")
            .as_deref()
            .map(Path::new),
        std::env::var_os("SHADOW_MODEL_AUDIOBOX_PQ")
            .as_deref()
            .map(Path::new),
    )
}

fn checked_graph(job: &Job, root: &Path) -> Result<PathBuf> {
    let shared = managed()?;
    let path = shared.clone().unwrap_or_else(|| root.join(FILE));
    if !path.is_file() {
        return Err("未安装 Audiobox PQ，请在 Manager 准备或导入已验证的 FP32 图".into());
    }
    if let Err(e) = verify(job, &path, std::io::sink()) {
        job.check()?;
        return Err(if shared.is_some() { REPAIR.into() } else { e });
    }
    Ok(path)
}

pub(crate) fn status(root: &Path, base: &Path) -> Value {
    let shared = managed();
    let present = match &shared {
        Ok(Some(_)) => true,
        Ok(None) => root.join(FILE).is_file(),
        Err(_) => false,
    };
    json!({"accepted":accepted(base),"present":present,"bytes":BYTES,
           "managed":!matches!(shared, Ok(None)), "managerError":shared.err(),
           "sha256":GRAPH,"videoAccepted":video_accepted(base)})
}
fn accepted(base: &Path) -> bool {
    fs::read_to_string(base.join("pq-cc-by-4-v1")).is_ok_and(|v| v == GRAPH)
}

fn verify(job: &Job, path: &Path, target: impl std::io::Write) -> Result<()> {
    let file = fs::File::open(path).map_err(msg)?;
    let (n, sha) = models::copy_hash(file, target, BYTES, || job.check(), |_| {})?;
    if n != BYTES || sha != GRAPH {
        return Err("PQ 文件长度或 SHA-256 不符，请重新导入已验证的 FP32 图".into());
    }
    Ok(())
}
pub(super) fn install(
    job: &Job,
    root: &Path,
    base: &Path,
    action: &str,
    source: Option<String>,
) -> Result<()> {
    let dest = root.join(FILE);
    let license = base.join("pq-cc-by-4-v1");
    match action {
        "accept" => fs::write(license, GRAPH).map_err(msg),
        "revoke" => fs::remove_file(license).map_err(msg),
        "remove" | "import" if managed()?.is_some() => Err("托管模型请通过 Manager 管理".into()),
        "remove" => fs::remove_file(dest).map_err(msg),
        _ if !accepted(base) => Err("请先确认 Meta Audiobox CC BY 4.0".into()),
        "verify" => checked_graph(job, root).map(|_| ()),
        "import" => {
            let folder = dest.parent().unwrap();
            fs::create_dir_all(folder).map_err(msg)?;
            let scratch = crate::alpha::Scratch::new(folder, "pq")?;
            let part = scratch.0.join("verified");
            let file = fs::File::create(&part).map_err(msg)?;
            verify(job, Path::new(&source.ok_or("请选择 ONNX 文件")?), &file)?;
            file.sync_all().map_err(msg)?;
            drop(file);
            job.check()?;
            fs::write(
                folder.join("NOTICE.txt"),
                include_str!("../../../../docs/modules/quality-notices.txt"),
            )
            .map_err(msg)?;
            fs::rename(part, dest).map_err(msg)
        }
        _ => Err("未知音质模型操作".into()),
    }
}

pub(super) struct Predictor {
    pub path: Result<PathBuf>,
    session: Option<Session>,
}
impl Predictor {
    pub fn new(job: &Job, root: &Path, base: &Path) -> Self {
        let path = (|| {
            if !accepted(base) {
                return Err("未确认 CC BY 4.0，请在设置 → 模型管理 → 质量评测中确认".into());
            }
            let p = checked_graph(job, root)?;
            runtime::init()?;
            Ok(p)
        })();
        Self {
            path,
            session: None,
        }
    }
    fn predict(&mut self, job: &Job, mut pcm: Vec<f32>) -> Result<f64> {
        let path = self.path.as_ref().map_err(Clone::clone)?;
        job.check()?;
        if self.session.is_none() {
            self.session = Some(
                Session::builder()
                    .map_err(msg)?
                    .with_intra_threads(1)
                    .map_err(msg)?
                    .with_parallel_execution(false)
                    .map_err(msg)?
                    .commit_from_file(path)
                    .map_err(msg)?,
            );
        }
        let mut mask = vec![0f32; WINDOW];
        mask[..pcm.len()].fill(1.);
        pcm.resize(WINDOW, 0.);
        let wav = Tensor::from_array(([1, 1, WINDOW], pcm)).map_err(msg)?;
        let valid = Tensor::from_array(([1, 1, WINDOW], mask)).map_err(msg)?;
        let opts = job.run_options()?;
        let (done, wait) = std::sync::mpsc::channel();
        let guard = opts.clone();
        let timer = std::thread::spawn(move || {
            if matches!(
                wait.recv_timeout(std::time::Duration::from_secs(90)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                let _ = guard.terminate();
                return true;
            }
            false
        });
        let output = self
            .session
            .as_mut()
            .unwrap()
            .run_with_options(ort::inputs![&wav, &valid], &opts);
        let _ = done.send(());
        if timer.join().unwrap_or(true) {
            let _ = opts.unterminate();
            return Err("PQ CPU 推理超时，请稍后重试".into());
        }
        job.check()?;
        let y = output.map_err(msg)?;
        let (_, data) = y[0].try_extract_tensor::<f32>().map_err(msg)?;
        match data {
            [pq] if pq.is_finite() => Ok(*pq as f64),
            _ => Err("PQ 未返回有限单值".into()),
        }
    }
}

fn plan(spans: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let sizes: Vec<_> = spans
        .iter()
        .map(|(a, b)| ((b - a) / 10.).ceil() as usize)
        .collect();
    let count = sizes.iter().sum::<usize>();
    let n = count.min(LIMIT);
    (0..n)
        .map(|i| {
            let mut index = if n <= 1 { 0 } else { i * (count - 1) / (n - 1) };
            for (&(a, b), &size) in spans.iter().zip(&sizes) {
                if index < size {
                    let start = a + index as f64 * 10.;
                    return (start, (start + 10.).min(b));
                }
                index -= size;
            }
            unreachable!()
        })
        .collect()
}

pub(super) fn score(
    job: &Job,
    model: &mut Predictor,
    path: &str,
    stream: &Value,
    spans: &[(f64, f64)],
    track: &mut Value,
) -> Result<()> {
    let windows = plan(spans);
    track["planned"] = json!(windows.len());
    model.path.as_ref().map_err(Clone::clone)?;
    let rate = seconds(&stream["sample_rate"]).ok_or("缺少原始采样率")?;
    let channels = stream["channels"]
        .as_u64()
        .filter(|n| (1..=64).contains(n))
        .ok_or("未知声道布局")?;
    let mix = (0..channels)
        .map(|i| format!("c{i}"))
        .collect::<Vec<_>>()
        .join("+");
    let mut scores = vec![];
    for (start, end) in windows {
        job.check()?;
        let now = Instant::now();
        let result = (|| -> Result<(usize, f64)> {
            let mut cmd = diagnostics::ffmpeg()?;
            // Use the same decoded sample origin as astats. Even -ss 0 can
            // skip AAC priming twice, and seeking can lose MP3 preroll.
            let first = (start * rate).round() as u64;
            let last = (end * rate).round() as u64;
            cmd.args([
                "-v",
                "error",
                "-i",
                path,
                "-map",
                &format!("0:{}", stream["index"]),
                "-af",
                &format!(
                    "atrim=start_sample={first}:end_sample={last},asetpts=N/SR/TB,aresample=16000,pan=mono|c0<{mix},atrim=end_sample={WINDOW}"
                ),
                "-f",
                "f32le",
                "-",
            ]);
            let bytes = diagnostics::run(job, &mut cmd, 45, WINDOW * 4, |_| {})?;
            let pcm: Vec<_> = bytes
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect();
            if pcm.is_empty() {
                return Err("窗口过短或解码后无采样点".into());
            }
            if pcm.iter().all(|&x| x == 0.) {
                return Err("无有效声音或降混抵消".into());
            }
            if pcm.len() + 16 < ((end - start) * 16000.).round() as usize {
                return Err("解码样本不足，请检查该轨时间轴".into());
            }
            Ok((pcm.len(), model.predict(job, pcm)?))
        })();
        scores.push(match result {
            Ok((n, raw)) => json!({
                "start":start, "end":start+n as f64/16000., "samples":n,
                "raw":raw, "ms":now.elapsed().as_millis()
            }),
            Err(e) => json!({"start":start,"end":end,"raw":null,"reason":e}),
        });
    }
    track["backend"] = json!("ORT 1.24.3 CPU");
    track["windows"] = json!(scores);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires Manager ORT, verified PQ and the synthetic comparison matrix"]
    fn pq_directml_matrix() -> Result<()> {
        let folder = PathBuf::from(std::env::var_os("QUALITY_DML_MATRIX").ok_or("缺少合成矩阵")?);
        assert_eq!(
            std::env::var("QUALITY_BENCH_CONSENT").as_deref(),
            Ok("cc-by-4.0+noncommercial")
        );
        let scratch = crate::alpha::Scratch::new(&folder, "pq-dml")?;
        let job = Job::new();
        let base = &scratch.0;
        install(&job, base, base, "accept", None)?;
        let mut model = Predictor::new(&job, base, base);
        let graph = model.path.as_ref().map_err(Clone::clone)?;
        let gpu = runtime::adapter(None).ok_or("缺少硬件适配器")?;
        model.session = Some(runtime::session(
            graph,
            Some(gpu.id),
            true,
            Some(&base.join("trace")),
        )?);
        let mut rows = vec![];
        let mut maximum = 0f64;
        for name in [
            "pcm.wav",
            "flac.flac",
            "aac-32.m4a",
            "aac-96.m4a",
            "aac-256.m4a",
            "opus-32.opus",
            "opus-96.opus",
            "opus-256.opus",
            "mp3-32.mp3",
            "mp3-96.mp3",
            "mp3-256.mp3",
            "rate44.wav",
            "rate8.wav",
            "mono.wav",
            "limit.m4a",
            "tail.wav",
            "anti.wav",
        ] {
            let file = folder.join(name);
            let path = file.to_str().unwrap();
            let cpu: Value =
                serde_json::from_slice(&small_file(&file.with_extension("report.json"))?)
                    .map_err(msg)?;
            assert_eq!(cpu["asset"], fingerprint(&job, &file)?);
            assert_eq!(cpu["protocol"], VERSION);
            let track = &cpu["tracks"][0];
            assert_eq!(track["backend"], "ORT 1.24.3 CPU");
            assert_eq!(track["graphSha256"], GRAPH);
            let stream = &diagnostics::probe(&job, path)?["streams"][0];
            let mut dml = json!({});
            score(
                &job,
                &mut model,
                path,
                stream,
                &[(0., track["duration"].as_f64().unwrap())],
                &mut dml,
            )?;
            aggregate(&mut dml, false);
            assert_eq!(dml["status"], track["status"]);
            assert_eq!(dml["planned"], track["planned"]);
            for (i, w) in dml["windows"].as_array().unwrap().iter().enumerate() {
                let reference = &track["windows"][i];
                assert_eq!(w["samples"], reference["samples"]);
                assert_eq!(w["raw"].is_number(), reference["raw"].is_number());
                if let Some(raw) = w["raw"].as_f64() {
                    maximum = maximum.max((raw - reference["raw"].as_f64().unwrap()).abs());
                }
                rows.push(json!([name, i, reference["raw"], w["raw"], w["ms"]]));
            }
        }
        let trace = model
            .session
            .as_mut()
            .unwrap()
            .end_profiling()
            .map_err(msg)?;
        let data: Value = serde_json::from_slice(&fs::read(trace).map_err(msg)?).map_err(msg)?;
        let count = |ep: &str| {
            data.as_array()
                .unwrap()
                .iter()
                .filter(|event| event["cat"] == "Node" && event["args"]["provider"] == ep)
                .count()
        };
        let dml = count("DmlExecutionProvider");
        println!(
            "PQ_MATRIX {}",
            json!({"gpu":gpu.name,"dmlNodes":dml,"cpuNodes":count("CPUExecutionProvider"),
            "maxDelta":maximum,"windows":rows})
        );
        assert_eq!(rows.len(), 33);
        assert_eq!(rows.iter().filter(|row| row[3].is_number()).count(), 30);
        assert_eq!(count("CPUExecutionProvider"), 0);
        assert!(dml >= 30 && maximum < 0.001);
        Ok(())
    }
    #[test]
    fn manager_discovery_requires_consistent_pinned_metadata_and_verified_bytes() {
        let tmp = crate::alpha::Scratch::new(&std::env::temp_dir(), "pq-registry").unwrap();
        let path = tmp.0.join("pq.onnx");
        let manifest = tmp.0.join("models.json");
        let write = |v: Value| fs::write(&manifest, v.to_string()).unwrap();
        fs::write(&path, b"wrong bytes").unwrap();
        assert_eq!(resolve(None, None).unwrap(), None);
        assert_eq!(resolve(None, Some(&path)).unwrap(), Some(path.clone()));
        assert!(resolve(None, Some(Path::new("pq.onnx"))).is_err());
        write(json!({"schemaVersion":1, "models":{}}));
        assert_eq!(resolve(Some(&manifest), None).unwrap(), None);
        assert!(resolve(Some(&manifest), Some(&path)).is_err());
        let entry = json!({"source":"managed","path":path,"version":"fp32-v1","bytes":BYTES,"sha256":GRAPH});
        let save = |e: Value| write(json!({"schemaVersion":1,"models":{"audiobox-pq":e}}));
        save(entry.clone());
        let found = resolve(Some(&manifest), None).unwrap().unwrap();
        assert_eq!(found, path);
        assert!(verify(&Job::new(), &found, std::io::sink()).is_err());
        assert!(resolve(Some(&manifest), Some(&manifest)).is_err());
        for key in ["source", "version", "bytes", "sha256", "path"] {
            let mut bad = entry.clone();
            bad[key] = json!("invalid");
            save(bad);
            assert!(resolve(Some(&manifest), None).is_err());
        }
        save(entry);
        fs::remove_file(&path).unwrap();
        assert!(resolve(Some(&manifest), None).is_err());
        fs::write(&manifest, b"{").unwrap();
        assert!(resolve(Some(&manifest), None).is_err());
    }

    #[test]
    fn separated_and_bounded() {
        assert_eq!(
            plan(&[(0., 2.), (3., 15.)]),
            [(0., 2.), (3., 13.), (13., 15.)]
        );
        let p = plan(&[(0., 36001.)]);
        assert_eq!(p.len(), 12);
        assert_eq!(p.last(), Some(&(36000., 36001.)));
    }
}
