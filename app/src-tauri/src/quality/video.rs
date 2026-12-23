//! Only interchange data crosses the boundary with the independent evaluator.
use super::*;
use serde::{Deserialize, Serialize};

pub(super) const WEIGHT: &str = "7997cac660573daf54bd489cfc4d5d067ebd8bb32e68015e6ca155ae64972b9e";
pub(super) const SOURCE: &str = "f1ddc96215bc7fbcf8f315c65d47905f339c3419";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct External {
    protocol: String,
    revision: String,
    sha256: String,
    asset: String,
    stream: u64,
    seed: u64,
    backend: String,
    tool: String,
    elapsed_ms: u64,
    segments: Vec<Segment>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Segment {
    first: usize,
    pts: Vec<f64>,
    xy: Vec<[u64; 2]>,
    raw: f64,
}

fn parse(data: &[u8]) -> Result<External> {
    let v: External = serde_json::from_slice(data).map_err(|e| format!("外部结果格式错误 {e}"))?;
    if v.protocol != "dover++-technical-rgb7x7-32x2-fp32-v1"
        || v.revision != SOURCE
        || v.sha256 != WEIGHT
        || v.asset.len() != 64
        || !v.asset.bytes().all(|x| x.is_ascii_hexdigit())
        || v.tool.trim().is_empty()
        || v.backend.trim().is_empty()
        || !(1..=3).contains(&v.segments.len())
        || v.segments
            .windows(2)
            .any(|pair| pair[0].first >= pair[1].first)
        || v.segments.iter().any(|s| {
            s.pts.len() != 32
                || s.xy.len() != 49
                || !s.raw.is_finite()
                || s.pts.windows(2).any(|p| p[0] >= p[1])
        })
    {
        return Err("需提供固定版本 DOVER++ Technical 的 FP32 逐段结果、坐标和时间戳".into());
    }
    Ok(v)
}
pub(super) fn import(base: &Path, path: &str) -> Result<()> {
    let data = small_file(Path::new(path))?;
    let v = parse(&data)?;
    publish(base, &format!("{}-{}.dover.json", v.asset, v.stream), &data)
}

pub(super) fn score(
    data: &[u8],
    asset: &str,
    stream: &Value,
    pts: &[f64],
    duration: f64,
    spans: &[(f64, f64)],
    track: &mut Value,
) -> Result<()> {
    let mut w = stream["width"].as_u64().unwrap_or_default();
    let mut h = stream["height"].as_u64().unwrap_or_default();
    if media::angle(stream) % 180 != 0 {
        std::mem::swap(&mut w, &mut h);
    }
    if w.min(h) < 224
        || matches!(
            stream["color_transfer"].as_str(),
            Some("smpte2084" | "arib-std-b67")
        )
    {
        return Err("超出已验证范围，HDR 或短边不足 224 像素".into());
    }
    if pts.len() < 63 {
        return Err("短片不足 63 个连续源帧".into());
    }
    let v = parse(data)?;
    if v.asset != asset || Some(v.stream) != stream["index"].as_u64() {
        return Err("素材指纹或视频流不匹配".into());
    }
    let mut windows = vec![];
    for s in &v.segments {
        let first = s.first;
        if first > pts.len() - 63
            || s.pts
                .iter()
                .enumerate()
                .any(|(i, t)| (pts[first + i * 2] - t).abs() > 0.0001)
            || s.xy.iter().enumerate().any(|(i, &[x, y])| {
                let col = i as u64 % 7;
                let row = i as u64 / 7;
                x < col * (w / 7)
                    || x > (col + 1) * (w / 7) - 32
                    || y < row * (h / 7)
                    || y > (row + 1) * (h / 7) - 32
            })
        {
            return Err("外部取样与解码 PTS 或原尺寸 7×7 网格不符，请重新评测".into());
        }
        let start = pts[first];
        let end = pts.get(first + 63).copied().unwrap_or(duration);
        if end <= start || end > duration + 0.001 {
            return Err("外部片段跨度无效".into());
        }
        if !spans.iter().any(|&(a, b)| start >= a && end <= b) {
            windows.push(
                json!({"start":start,"end":end,"reason":"跨越已确认事故，请重新采样","raw":null}),
            );
            continue;
        }
        windows.push(
            json!({"start":start,"end":end,"pts":s.pts,"first":s.first,"xy":s.xy,"raw":s.raw}),
        );
    }
    track["external"] = json!({"tool":v.tool,"seed":v.seed,"ms":v.elapsed_ms,"revision":v.revision,
                            "resultSha256":sha(data),"origin":"user-attested"});
    track["backend"] = json!(v.backend);
    track["windows"] = json!(windows);
    Ok(())
}
