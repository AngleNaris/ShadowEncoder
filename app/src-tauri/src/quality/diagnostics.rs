use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

// Drain both pipes even when a stream has no samples or the diagnostic cap is reached.
pub(super) fn run(
    job: &Job,
    cmd: &mut Command,
    timeout: u64,
    limit: usize,
    mut line: impl FnMut(&str) + Send,
) -> Result<Vec<u8>> {
    job.check()?;
    let mut process = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(msg)?;
    let stdout = process.stdout.take().unwrap();
    let stderr = process.stderr.take().unwrap();
    let child = Arc::new(Mutex::new(process));
    if let Err(e) = job.track(&child) {
        let mut p = child.lock().unwrap();
        let _ = p.kill();
        let _ = p.wait();
        return Err(e);
    }
    let start = Instant::now();
    thread::scope(|scope| {
        let out = scope.spawn(move || {
            let mut data = Vec::new();
            let mut reader = BufReader::new(stdout);
            reader
                .by_ref()
                .take(limit as u64 + 1)
                .read_to_end(&mut data)
                .map_err(msg)?;
            std::io::copy(&mut reader, &mut std::io::sink()).map_err(msg)?;
            if data.len() > limit {
                return Err("探测或解码输出超限".into());
            }
            Ok(data)
        });
        let err = scope.spawn(move || {
            let mut last = String::new();
            for s in BufReader::new(stderr)
                .lines()
                .map_while(std::result::Result::ok)
            {
                line(&s);
                if !s.trim().is_empty() {
                    last = s;
                }
            }
            last
        });
        let status = loop {
            let mut p = child.lock().map_err(msg)?;
            if let Some(status) = p.try_wait().map_err(msg)? {
                break status;
            }
            if start.elapsed().as_secs() >= timeout || job.check().is_err() {
                let _ = p.kill();
                let _ = p.wait();
                job.check()?;
                return Err("本轨解码超时，请检查素材后重试".into());
            }
            drop(p);
            thread::sleep(Duration::from_millis(25));
        };
        job.check()?;
        let tail = err.join().map_err(|_| "诊断线程失败")?;
        if !status.success() {
            return Err(format!("解码失败 {status} {tail}"));
        }
        out.join().map_err(|_| "读取线程失败")?
    })
}

pub(super) fn probe(job: &Job, path: &str) -> Result<Value> {
    let mut cmd = media::tool("ffprobe")?;
    cmd.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-show_streams",
        "-show_format",
        "-of",
        "json",
        "-i",
        path,
    ]);
    let bytes = run(job, &mut cmd, 20, 4 << 20, |_| {})?;
    serde_json::from_slice(&bytes).map_err(msg)
}

pub(super) fn ffmpeg() -> Result<Command> {
    let mut cmd = media::tool("ffmpeg")?;
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-nostats",
        "-xerror",
        "-cpucount",
        "1",
        "-filter_threads",
        "1",
        "-threads",
        "1",
        "-protocol_whitelist",
        "file,pipe",
    ]);
    Ok(cmd)
}

fn number(s: &str, key: &str) -> Option<f64> {
    let n = s
        .split_once(key)?
        .1
        .split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()?;
    n.is_finite().then_some(n)
}

#[derive(Default)]
pub(super) struct Diagnostics {
    pub events: Vec<Value>,
    pub metrics: serde_json::Map<String, Value>,
    pub truncated: bool,
    pub pts: Vec<f64>,
    pending: [Option<f64>; 3],
    channel: String,
    time: f64,
    frames: usize,
}
impl Diagnostics {
    fn event(&mut self, i: usize, end: f64) {
        if let Some(start) = self.pending[i].take() {
            if end <= start {
                return;
            }
            if self.events.len() >= 2048 {
                self.truncated = true;
                return;
            }
            let kind = ["black", "freeze", "silence"][i];
            self.events.push(
                json!({"kind":kind,"start":start,"end":end,"confirmed":false,"penalty":null}),
            );
        }
    }

    fn parse(&mut self, s: &str, video: bool, collect_pts: bool) {
        if s.contains("Parsed_blackdetect")
            || s.contains("Parsed_freezedetect")
            || s.contains("silencedetect")
        {
            for (i, k) in ["black", "freeze", "silence"].iter().enumerate() {
                if let Some(t) = number(s, &format!("{k}_start:")) {
                    self.pending[i] = Some(t);
                }
                if let Some(t) = number(s, &format!("{k}_end:")) {
                    self.event(i, t);
                }
            }
        }
        if s.contains("Parsed_astats") {
            if let Some(c) = number(s, "Channel:") {
                self.channel = format!("ch{c}");
            }
            if s.contains("Overall") {
                self.channel = "overall".into();
            }
            for (key, label) in [
                ("RMS level dB:", "rmsDbfs"),
                ("Peak level dB:", "peakDbfs"),
                ("DC offset:", "dc"),
                ("Noise floor dB:", "noiseFloorDbfs"),
                ("Crest factor:", "crest"),
                ("Dynamic range:", "dynamicDb"),
                ("Number of samples:", "samples"),
            ] {
                if let Some(x) = number(s, key) {
                    self.metrics
                        .insert(format!("{}.{label}", self.channel), json!(x));
                }
            }
        }
        for (key, label) in [("I:", "lufs"), ("LRA:", "lraLu"), ("Peak:", "truePeakDbtp")] {
            if s.trim_start().starts_with(key) {
                if let Some(x) = number(s, key) {
                    self.metrics.insert(label.into(), json!(x));
                }
            }
        }
        if !s.contains("metadata") {
            return;
        }
        if let Some(t) = number(s, "pts_time:") {
            self.time = t;
            if s.contains("metadata@timeline") {
                self.frames += 1;
                if collect_pts && self.pts.len() < 1_000_000 {
                    self.pts.push(t);
                }
            }
        }
        if video && s.contains("metadata@timeline") {
            return;
        }
        if let Some((name, value)) = s.split_once("lavfi.").and_then(|(_, v)| v.split_once('=')) {
            if !(matches!(
                name,
                "blur"
                    | "block"
                    | "signalstats.YDIF"
                    | "signalstats.UAVG"
                    | "signalstats.VAVG"
                    | "aphasemeter.phase"
            ) || name.ends_with(".rolloff"))
            {
                return;
            }
            let Some(x) = value.parse::<f64>().ok().filter(|x| x.is_finite()) else {
                return;
            };
            let entry = self
                .metrics
                .entry(name)
                .or_insert(json!({"n":0,"mean":0.0}));
            let n = entry["n"].as_u64().unwrap() + 1;
            let mean = entry["mean"].as_f64().unwrap();
            entry["mean"] = json!(mean + (x - mean) / n as f64);
            entry["n"] = json!(n);
            if entry["max"].as_f64().is_none_or(|max| x > max) {
                entry["max"] = json!(x);
                entry["at"] = json!(self.time);
            }
        }
    }
}

// libvmaf exposes the single-ended CAMBI feature through a two-input filter.
// Never read the meaningless self-comparison VMAF score.
pub(super) fn banding(job: &Job, path: &str, index: &Value) -> Result<Vec<Value>> {
    let scratch = crate::alpha::Scratch::new(&std::env::temp_dir(), "cambi")?;
    let mut cmd = ffmpeg()?;
    let graph=format!("[0:{index}]setpts=PTS-STARTPTS,trim=end=12,select='not(mod(n,96))',split[d][r];[d][r]libvmaf=n_threads=1:feature=name=cambi:log_fmt=json:log_path=cambi.json");
    cmd.current_dir(&scratch.0).args([
        "-filter_complex_threads",
        "1",
        "-i",
        path,
        "-filter_complex",
        &graph,
        "-frames:v",
        "3",
        "-f",
        "null",
        "-",
    ]);
    run(job, &mut cmd, 25, 0, |_| {})?;
    let doc: Value =
        serde_json::from_slice(&small_file(&scratch.0.join("cambi.json"))?).map_err(msg)?;
    let mut values = vec![];
    for (i, frame) in doc["frames"]
        .as_array()
        .ok_or("CAMBI 不可用")?
        .iter()
        .take(3)
        .enumerate()
    {
        if let Some(x) = frame["metrics"]["cambi"].as_f64() {
            values.push(json!({"frame":i*96,"value":x}));
        }
    }
    if values.is_empty() {
        return Err("CAMBI 缺测".into());
    }
    Ok(values)
}

pub(super) fn measure(
    job: &Job,
    path: &str,
    stream: &Value,
    duration: f64,
    collect_pts: bool,
) -> Result<Diagnostics> {
    let video = stream["codec_type"] == "video";
    let mut cmd = ffmpeg()?;
    cmd.args(["-i", path, "-map", &format!("0:{}", stream["index"])]);
    if video {
        cmd.args(["-vf","setpts=PTS-STARTPTS,blackdetect=d=0.2:pic_th=0.99:pix_th=0.10,freezedetect=n=-60dB:d=0.5,signalstats,metadata@timeline=mode=print:key=lavfi.signalstats.YDIF,select='not(mod(n,12))',blurdetect,blockdetect,metadata=mode=print"]);
    } else {
        let phase = if stream["channels"] == 2 {
            "aphasemeter=video=0,ametadata=mode=print:key=lavfi.aphasemeter.phase,"
        } else {
            ""
        };
        cmd.args(["-af",&format!("asetpts=PTS-STARTPTS,silencedetect=n=-50dB:d=0.5,astats=reset=0,ebur128=peak=true:framelog=verbose,{phase}aspectralstats=measure=rolloff,ametadata=mode=print")]);
    }
    cmd.args(["-f", "null", "-"]);
    let mut d = Diagnostics::default();
    run(job, &mut cmd, 900, 0, |s| d.parse(s, video, collect_pts))?;
    if video && d.frames == 0 || !video && !d.metrics.contains_key("overall.samples") {
        return Err("未解码出可用帧或音频样本".into());
    }
    if d.metrics
        .get("lufs")
        .and_then(Value::as_f64)
        .is_some_and(|x| x <= -70.0)
    {
        d.metrics.remove("lufs");
        d.metrics.remove("lraLu");
    }
    for i in 0..3 {
        d.event(i, duration);
    }
    Ok(d)
}
