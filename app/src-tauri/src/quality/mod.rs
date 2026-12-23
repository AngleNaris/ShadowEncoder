mod audio;
mod diagnostics;
#[cfg(test)]
mod tests;
mod video;

use crate::ai::{
    self,
    media::{self, msg},
    Job, Result,
};
use crate::{emit_log, emit_progress_value, ProgressContext};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::Instant,
};

const VERSION: &str = "quality-nr-v1.1";

fn video_accepted(base: &Path) -> bool {
    fs::read_to_string(base.join("dover-nc-v1")).is_ok_and(|s| s == video::SOURCE)
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn fingerprint(job: &Job, path: &Path) -> Result<String> {
    let mut f = fs::File::open(path).map_err(msg)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 1024 * 1024];
    loop {
        job.check()?;
        let n = f.read(&mut buf).map_err(msg)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}
fn small_file(path: &Path) -> Result<Vec<u8>> {
    let mut data = vec![];
    fs::File::open(path)
        .map_err(msg)?
        .take(256 * 1024 + 1)
        .read_to_end(&mut data)
        .map_err(msg)?;
    if data.len() > 256 * 1024 {
        return Err("结果文件超出 256 KiB".into());
    }
    Ok(data)
}
fn publish(base: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let tmp = crate::alpha::Scratch::new(base, "quality")?;
    let part = tmp.0.join("part");
    fs::write(&part, bytes).map_err(msg)?;
    fs::rename(part, base.join(name)).map_err(msg)
}
pub(crate) fn component_status(root: &Path) -> Result<Value> {
    Ok(audio::status(root, &ai::model_base()?.join("quality")))
}

#[tauri::command]
pub async fn quality_component(
    window: tauri::Window,
    action: String,
    source: Option<String>,
) -> Result<()> {
    let active = ai::Active::start(&window)?;
    let root = ai::root(&window)?;
    crate::run_blocking(move || {
        let base = ai::model_base()?.join("quality");
        fs::create_dir_all(&base).map_err(msg)?;
        let license = base.join("dover-nc-v1");
        match action.as_str() {
            "accept-video" => fs::write(license, video::SOURCE).map_err(msg),
            "revoke-video" => fs::remove_file(license).map_err(msg),
            "video" if video_accepted(&base) => {
                video::import(&base, &source.ok_or("请选择独立结果 JSON")?)
            }
            "video" => Err("请先确认独立工具的许可和非商业用途".into()),
            _ => audio::install(&active.job, &root, &base, &action, source),
        }
    })
    .await
}

fn union(mut ranges: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = vec![];
    for (a, b) in ranges {
        if let Some(last) = merged.last_mut().filter(|x| x.1 >= a) {
            last.1 = last.1.max(b);
        } else {
            merged.push((a, b));
        }
    }
    merged
}
fn eligible(end: f64, excluded: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut spans = vec![];
    let mut cursor = 0.;
    for &(a, b) in excluded {
        if a > cursor {
            spans.push((cursor, a));
        }
        cursor = b;
    }
    if end > cursor {
        spans.push((cursor, end));
    }
    spans
}
fn seconds(v: &Value) -> Option<f64> {
    v.as_str()?
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite() && *x > 0. && *x < 1e9)
}
fn aggregate(t: &mut Value, video: bool) {
    let windows = t["windows"].as_array().unwrap();
    let mut n = 0usize;
    let (mut sum, mut weight) = (0., 0.);
    let mut worst = None;
    let mut ranges = vec![];
    for w in windows {
        let Some(q) = w["raw"].as_f64() else { continue };
        let k = if video {
            1.
        } else {
            w["samples"].as_f64().unwrap()
        };
        n += 1;
        sum += q * k;
        weight += k;
        ranges.push((w["start"].as_f64().unwrap(), w["end"].as_f64().unwrap()));
        if worst.is_none_or(|(x, _)| x > q) {
            worst = Some((q, &w["start"]));
        }
    }
    let problem = windows
        .iter()
        .find_map(|w| w["reason"].as_str())
        .map(str::to_owned);
    let covered = union(ranges).iter().fold(0., |acc, (a, b)| acc + (b - a));
    t["lowest"] = json!(worst);
    t["coveredSeconds"] = json!(covered);
    t["measured"] = json!(n);
    if n > 0 {
        t["raw"] = json!(sum / weight);
    }
    if n == 0 || Some(n as u64) != t["planned"].as_u64() {
        t["status"] = json!(if n > 0 { "partial" } else { "unavailable" });
        t["reason"] = json!(problem.unwrap_or_else(|| "有效连续样本不足，请重新取样".into()));
    } else {
        t["status"] = json!("measured");
    }
}

struct Scan<'a> {
    base: &'a Path,
    job: &'a Job,
    model: audio::Predictor,
    runtime: Value,
}

impl Scan<'_> {
    fn file(
        &mut self,
        path: &str,
        review: Option<&Value>,
        force: bool,
        progress: impl Fn(&str, f32),
    ) -> Result<Value> {
        let now = Instant::now();
        progress("计算文件指纹", 0.);
        let modified = fs::metadata(path).and_then(|m| m.modified()).map_err(msg)?;
        let asset = fingerprint(self.job, Path::new(path))?;
        let probe = diagnostics::probe(self.job, path)?;
        let streams: Vec<_> = probe["streams"]
            .as_array()
            .ok_or("缺少媒体流")?
            .iter()
            .filter(|s| {
                matches!(s["codec_type"].as_str(), Some("video" | "audio"))
                    && s["disposition"]["attached_pic"] != 1
            })
            .collect();
        if streams.is_empty() {
            return Err("没有可评测的视频或音频流".into());
        }
        let review_name = format!("{asset}.review.json");
        if let Some(r) = review {
            if r["asset"] != asset || !r["ids"].is_array() {
                return Err("素材已变化，请重新扫描".into());
            }
            let data = serde_json::to_vec(&r["ids"]).map_err(msg)?;
            if data.len() > 256 * 1024 {
                return Err("标记过多".into());
            }
            publish(self.base, &review_name, &data)?;
        }
        let review_path = self.base.join(&review_name);
        let confirmed: Vec<String> = if review_path.exists() {
            serde_json::from_slice(&small_file(&review_path)?).map_err(msg)?
        } else {
            vec![]
        };
        let licensed = video_accepted(self.base);
        let external: Vec<_> = streams
            .iter()
            .map(|s| {
                if !licensed {
                    return Err(
                        "请在模型管理中确认非商业用途，独立运行 DOVER++ 后导入 JSON".to_string()
                    );
                }
                let input = self.base.join(format!("{asset}-{}.dover.json", s["index"]));
                if !input.exists() {
                    return Err("未导入 DOVER++ Technical 结果，请在模型管理中导入".to_string());
                }
                small_file(&input)
            })
            .collect();
        let ids: Vec<_> = external
            .iter()
            .map(|v| v.as_ref().map(|bytes| sha(bytes)))
            .collect();
        let key = sha(&serde_json::to_vec(&(
            VERSION,
            &asset,
            &self.runtime,
            &confirmed,
            ids,
            self.model.path.as_ref().map(|_| audio::GRAPH),
        ))
        .map_err(msg)?);
        let dir = self.base.join("reports");
        fs::create_dir_all(&dir).map_err(msg)?;
        let dest = dir.join(format!("{key}.json"));
        if !force && dir.join(format!("{key}.md")).is_file() {
            if let Ok(mut cached) = fs::read(&dest)
                .map_err(msg)
                .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(msg))
            {
                if cached["cacheKey"] == key
                    && cached["status"] == "measured"
                    && cached["asset"] == asset
                    && cached["tracks"].is_array()
                    && cached["summary"].is_string()
                {
                    cached["cached"] = json!(true);
                    cached["reportPath"] = json!(dest);
                    return Ok(cached);
                }
            }
        }
        let mut tracks = vec![];
        for (i, &s) in streams.iter().enumerate() {
            self.job.check()?;
            let start = Instant::now();
            let video = s["codec_type"] == "video";
            let index = &s["index"];
            progress(
                &format!("流 {index} · FFmpeg 诊断"),
                5. + 90. * i as f32 / streams.len() as f32,
            );
            let duration = seconds(&s["duration"])
                .or_else(|| seconds(&probe["format"]["duration"]))
                .unwrap_or_default();
            let mut t = json!({"stream":index,"kind":s["codec_type"],"language":s["tags"]["language"],"default":s["disposition"]["default"],
                "timeBase":s["time_base"],"startTime":s["start_time"],"transfer":s["color_transfer"],"channels":s["channels"],
                "sampleRate":s["sample_rate"],"layout":s["channel_layout"],"duration":duration,
                "model":if video {"DOVER++ Technical"}else{"Audiobox PQ"},"precision":"FP32","direction":"higher",
                "weightSha256":if video {video::WEIGHT}else{audio::WEIGHT},"configSha256":(!video).then_some(audio::CONFIG),
                "graphSha256":(!video).then_some(audio::GRAPH),"preprocessing":if video {"rgb7x7-32x2-v1"}else{"swr-16000-mean-mask10s-v1"},
                "backend":null,"raw":null,"grade":null,"calibration":null,"score_100":null,"penalty":null,"deliveryScore":null,
                "fidelity":null,"reference_id":null,"compliance":null,"p5":null,"planned":if video {3}else{0},"measured":0,
                "coveredSeconds":0,"windows":[],"status":"unavailable","reason":null,"events":[]});
            let outcome = (|| -> Result<()> {
                let mut d =
                    diagnostics::measure(self.job, path, s, duration, video && external[i].is_ok())
                        .inspect_err(|_| t["status"] = json!("failed"))?;
                let duration = if video {
                    duration
                } else {
                    let rate = seconds(&s["sample_rate"]).ok_or("缺少原始采样率")?;
                    d.metrics["overall.samples"].as_f64().unwrap() / rate
                };
                t["duration"] = json!(duration);
                t["metrics"] = json!(d.metrics);
                if video {
                    match diagnostics::banding(self.job, path, index) {
                        Ok(values) => t["cambi"] = json!(values),
                        Err(reason) => t["cambiReason"] = json!(reason),
                    }
                }
                t["eventsTruncated"] = json!(d.truncated);
                let mut excluded = vec![];
                for e in &mut d.events {
                    let id = format!(
                        "{index}/{}/{}/{}",
                        e["kind"].as_str().unwrap(),
                        e["start"],
                        e["end"]
                    );
                    if confirmed.contains(&id) {
                        e["confirmed"] = json!(true);
                        excluded.push((
                            e["start"].as_f64().unwrap().clamp(0., duration),
                            e["end"].as_f64().unwrap().clamp(0., duration),
                        ));
                    }
                    e["id"] = json!(id);
                }
                let excluded = union(excluded);
                let spans = eligible(duration, &excluded);
                t["events"] = json!(d.events);
                t["excluded"] = json!(excluded);
                t["eligibleSeconds"] = json!(spans.iter().fold(0., |acc, (a, b)| acc + (b - a)));
                if duration <= 0. {
                    return Err("缺少有效时长".into());
                }
                if spans.is_empty() {
                    return Err("确认事故已覆盖全轨".into());
                }
                progress(
                    if video {
                        "校验技术头结果"
                    } else {
                        "音质抽检"
                    },
                    5. + 90. * (i as f32 + 0.5) / streams.len() as f32,
                );
                if video {
                    video::score(
                        external[i].as_ref().map_err(Clone::clone)?,
                        &asset,
                        s,
                        &d.pts,
                        duration,
                        &spans,
                        &mut t,
                    )?;
                } else {
                    let origin = |v: &Value| {
                        v.as_str()
                            .and_then(|x| x.parse::<f64>().ok())
                            .unwrap_or_default()
                    };
                    let offset =
                        (origin(&s["start_time"]) - origin(&probe["format"]["start_time"])).max(0.);
                    audio::score(self.job, &mut self.model, path, s, offset, &spans, &mut t)?;
                }
                aggregate(&mut t, video);
                Ok(())
            })();
            self.job.check()?;
            if let Err(e) = outcome {
                t["reason"] = json!(e);
            }
            t["elapsedMs"] = json!(start.elapsed().as_millis());
            tracks.push(t);
        }
        for kind in ["video", "audio"] {
            if !tracks.iter().any(|t| t["kind"] == kind) {
                tracks.push(json!({"kind":kind,"status":"not_applicable","raw":null,"grade":null,"score_100":null}));
            }
        }
        let complete = tracks.iter().all(|t| {
            t["status"] == "not_applicable"
                || t["status"] == "measured" && t["eventsTruncated"] != true
        });
        let summary = summary(&tracks);
        let mut report = json!({"asset":asset,"cacheKey":key,"schemaVersion":3,"mode":"scan","protocol":VERSION,
            "runtime":self.runtime,"tracks":tracks,"summary":summary,"verdict":"review","status":if complete {"measured"}else{"partial"},
            "elapsedMs":now.elapsed().as_millis()});
        self.job.check()?;
        if fs::metadata(path).and_then(|m| m.modified()).map_err(msg)? != modified {
            return Err("评测期间素材已变化，请重新扫描".into());
        }
        publish(
            &dir,
            &format!("{key}.md"),
            format!("# 技术质量抽检 · 未分级 · 待复核\n\n{asset}\n\n{summary}\n").as_bytes(),
        )?;
        publish(
            &dir,
            &format!("{key}.json"),
            &serde_json::to_vec_pretty(&report).map_err(msg)?,
        )?;
        report["reportPath"] = json!(dest);
        Ok(report)
    }
}

fn summary(tracks: &[Value]) -> String {
    tracks
        .iter()
        .filter(|t| t["status"] != "not_applicable")
        .map(|t| {
            let score = t["raw"]
                .as_f64()
                .map(|x| format!("{x:.5} ↑"))
                .unwrap_or_else(|| "未测".into());
            let low = t["lowest"][0]
                .as_f64()
                .zip(t["lowest"][1].as_f64())
                .map(|(q, x)| format!("，最低 {q:.5} @ {x:.3}s"))
                .unwrap_or_default();
            let reason = t["reason"].as_str().unwrap_or("");
            format!(
                "流 {} · {} {score} · {}/{} 窗，覆盖 {:.3}s{low} · 事件 {} 项 {reason}",
                t["stream"],
                t["model"].as_str().unwrap(),
                t["measured"],
                t["planned"],
                t["coveredSeconds"].as_f64().unwrap(),
                t["events"].as_array().unwrap().len()
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[tauri::command]
pub async fn scan_quality(
    window: tauri::Window,
    paths: Vec<String>,
    recursive: bool,
    review: Option<Value>,
    force: Option<bool>,
) -> Result<Vec<Value>> {
    let active = ai::Active::start(&window)?;
    let root = ai::root(&window)?;
    crate::run_blocking(move || {
        let job = &active.job;
        let base = ai::model_base()?.join("quality");
        fs::create_dir_all(&base).map_err(msg)?;
        let files =
            crate::expand_inputs(&paths, recursive, crate::InputMediaKind::AudioVisual).files;
        if files.is_empty() || review.is_some() && files.len() != 1 {
            return Err("请选择有效素材，复核仅支持单文件".into());
        }
        let runtime = runtime_info(job)?;
        let mut scan = Scan {
            base: &base,
            job,
            model: audio::Predictor::new(job, &root, &base),
            runtime,
        };
        let mut reports = vec![];
        for (i, path) in files.iter().enumerate() {
            let ctx = ProgressContext {
                file_index: i,
                file_count: files.len(),
                ..ProgressContext::single()
            };
            let progress =
                |stage: &str, p| emit_progress_value(&window, stage, Some(path), ctx, p, 0., 0.);
            let mut report = scan.file(path, review.as_ref(), force.unwrap_or(false), progress)
                .unwrap_or_else(|e| json!({
                    "status":"failed","verdict":"review","tracks":[],"summary":format!("未测 · {e}")
                }));
            job.check()?;
            let detail = report["summary"].as_str().unwrap_or_default();
            emit_log(&window, &format!("[质量抽检] {path} · 未分级\n{detail}"));
            progress("待复核", 100.);
            // Keep coordinates and per-window PCM details on disk, out of GUI task messages.
            if let Some(tracks) = report["tracks"].as_array_mut() {
                for obj in tracks.iter_mut().filter_map(Value::as_object_mut) {
                    obj.remove("windows");
                }
            }
            report["path"] = json!(path);
            reports.push(report);
        }
        Ok(reports)
    })
    .await
}

fn runtime_info(job: &Job) -> Result<Value> {
    let pair = crate::media_pair()
        .as_ref()
        .ok_or("未测，请在 Manager 修复 FFmpeg 9 后重新启动")?;
    Ok(
        json!({"ffmpeg":9,"ffmpegSha256":fingerprint(job,&pair[0])?,"ffprobeSha256":fingerprint(job,&pair[1])?}),
    )
}
