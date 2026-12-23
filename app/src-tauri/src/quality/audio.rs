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

pub(crate) fn status(root: &Path, base: &Path) -> Value {
    json!({"accepted":accepted(base),"present":root.join(FILE).is_file(),"bytes":BYTES,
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
        "remove" => fs::remove_file(dest).map_err(msg),
        _ if !accepted(base) => Err("请先确认 Meta Audiobox CC BY 4.0".into()),
        "verify" => verify(job, &dest, std::io::sink()),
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
            let p = root.join(FILE);
            if !p.is_file() {
                return Err("未安装 Audiobox PQ，请在模型管理导入已验证的 FP32 图".into());
            }
            verify(job, &p, std::io::sink())?;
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
    offset: f64,
    spans: &[(f64, f64)],
    track: &mut Value,
) -> Result<()> {
    let windows = plan(spans);
    track["planned"] = json!(windows.len());
    model.path.as_ref().map_err(Clone::clone)?;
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
            cmd.args([
                "-v",
                "error",
                "-ss",
                &format!("{:.8}", start + offset),
                "-i",
                path,
                "-map",
                &format!("0:{}", stream["index"]),
                "-t",
                &format!("{:.8}", end - start),
                "-af",
                &format!(
                    "atrim=duration={:.8},aresample=16000,pan=mono|c0<{mix}",
                    end - start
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
            if pcm.is_empty() || pcm.iter().all(|&x| x == 0.) {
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
