use crate::ai::{
    media::msg,
    models::{Model, SR, TEXT},
    runtime, Job, Result,
};
use ort::{session::Session, value::Tensor};
use std::path::{Path, PathBuf};

type Region = Option<[f64; 4]>;
pub fn region(rect: &[f64], rotation: i64) -> Region {
    let &[x, y, w, h] = rect else { return None };
    Some(match rotation.rem_euclid(360) {
        90 => [1. - y - h, x, h, w],
        180 => [1. - x - w, 1. - y - h, w, h],
        270 => [y, 1. - x - w, h, w],
        _ => [x, y, w, h],
    })
}

struct Network {
    session: Session,
    path: PathBuf,
    dml: bool,
}
impl Network {
    fn new(job: &Job, dir: &Path, model: Model) -> Result<Self> {
        let path = model.verify(dir, || job.check())?;
        let (session, dml) = match runtime::session(&path, None, true, None) {
            Ok(s) => (s, true),
            Err(err) => (
                runtime::session(&path, None, false, None)
                    .map_err(|e| format!("DirectML 加载失败：{err}，CPU 加载失败：{e}"))?,
                false,
            ),
        };
        Ok(Self { session, path, dml })
    }
    fn run(
        &mut self,
        job: &Job,
        rgb: Vec<f32>,
        w: usize,
        h: usize,
        output: [usize; 3],
    ) -> Result<Vec<f32>> {
        let input = Tensor::from_array(([1, 3, h, w], rgb)).map_err(msg)?;
        let options = job.run_options()?;
        let infer = |session: &mut Session| -> Result<Vec<f32>> {
            job.check()?;
            let result = session
                .run_with_options(ort::inputs![&input], &options)
                .map_err(msg)?;
            let (shape, data) = result[0].try_extract_tensor::<f32>().map_err(msg)?;
            let [c, oh, ow] = output;
            if **shape != [1, c as i64, oh as i64, ow as i64]
                && !(c == 1 && **shape == [oh as i64, ow as i64])
            {
                return Err(format!("模型返回了意外尺寸 {shape:?}"));
            }
            Ok(data.to_vec())
        };
        match infer(&mut self.session) {
            Err(error) if self.dml => {
                job.check()?;
                self.session = runtime::session(&self.path, None, false, None)?;
                self.dml = false;
                infer(&mut self.session)
                    .map_err(|e| format!("DirectML 推理失败：{error}，CPU 推理失败：{e}"))
            }
            result => result,
        }
    }
}
pub struct Engine {
    sr: Network,
    ocr: Option<Network>,
}
impl Engine {
    pub fn new(job: &Job, dir: &Path, auto: bool) -> Result<Self> {
        runtime::init()?;
        Ok(Self {
            sr: Network::new(job, dir, SR)?,
            ocr: if auto {
                Some(Network::new(job, dir, TEXT)?)
            } else {
                None
            },
        })
    }
    pub fn apply(
        &mut self,
        job: &Job,
        src: &[u8],
        w: usize,
        h: usize,
        dst: &mut [u8],
        rect: Region,
        progress: impl Fn(u64, u64),
    ) -> Result<()> {
        let mask = if let Some(ocr) = &mut self.ocr {
            Some(text_mask(ocr, job, src, w, h)?)
        } else {
            None
        };
        // Keep a fixed even tensor shape, discarding the overlap at internal tile edges.
        const TILE: usize = 256;
        const PAD: usize = 24;
        let tw = w.min(TILE).next_multiple_of(2) + PAD * 2;
        let th = h.min(TILE).next_multiple_of(2) + PAD * 2;
        let total = w.div_ceil(TILE) * h.div_ceil(TILE);
        let mut n = 0;
        for top in (0..h).step_by(TILE) {
            for left in (0..w).step_by(TILE) {
                job.check()?;
                let mut input = vec![0.; tw * th * 3];
                for y in 0..th {
                    let sy = (top + y).saturating_sub(PAD).min(h - 1);
                    for x in 0..tw {
                        let sx = (left + x).saturating_sub(PAD).min(w - 1);
                        for c in 0..3 {
                            input[c * tw * th + y * tw + x] =
                                src[(sy * w + sx) * 4 + c] as f32 / 255.;
                        }
                    }
                }
                let enhanced = self.sr.run(job, input, tw, th, [3, th * 2, tw * 2])?;
                for y in 0..2 * (h - top).min(TILE) {
                    for x in 0..2 * (w - left).min(TILE) {
                        let (dx, dy) = (2 * left + x, 2 * top + y);
                        let pixel = &mut dst[(dy * 2 * w + dx) * 4..][..4];
                        let i = (y + 2 * PAD) * 2 * tw + x + 2 * PAD;
                        for c in 0..3 {
                            pixel[c] = (enhanced[i + c * 4 * tw * th] * 255.).round() as u8;
                        }
                    }
                }
                n += 1;
                progress(n, total as u64);
            }
        }
        protect(job, src, w, h, dst, rect, mask.as_deref(), 2)
    }
}

pub struct Protection(Option<Network>);
impl Protection {
    pub fn new(job: &Job, root: &Path, auto: bool) -> Result<Self> {
        Ok(Self(if auto {
            runtime::init()?;
            Some(Network::new(job, root, TEXT)?)
        } else {
            None
        }))
    }
    pub fn apply(
        &mut self,
        job: &Job,
        src: &[u8],
        w: usize,
        h: usize,
        dst: &mut [u8],
        rect: Region,
        scale: usize,
    ) -> Result<()> {
        let mask = self
            .0
            .as_mut()
            .map(|net| text_mask(net, job, src, w, h))
            .transpose()?;
        protect(job, src, w, h, dst, rect, mask.as_deref(), scale)
    }
}

fn protect(
    job: &Job,
    src: &[u8],
    w: usize,
    h: usize,
    dst: &mut [u8],
    rect: Region,
    mask: Option<&[bool]>,
    scale: usize,
) -> Result<()> {
    for (dy, row) in dst.chunks_exact_mut(4 * w * scale).take(scale * h).enumerate() {
        job.check()?;
        for (dx, pixel) in row.chunks_exact_mut(4).enumerate() {
            let (sx, sy) = (dx / scale, dy / scale);
            let protected = rect.is_some_and(|[a, b, r, s]| {
                let u = (sx as f64 + 0.5) / w as f64;
                let v = (sy as f64 + 0.5) / h as f64;
                u >= a && v >= b && u < a + r && v < b + s
            }) || mask.is_some_and(|m| m[sy * w + sx]);
            for c in (if protected { 0 } else { 3 })..4 {
                pixel[c] = sample(src, w, h, dx, dy, c, scale);
            }
        }
    }
    Ok(())
}

// Bilinear interpolation for alpha and protected source pixels.
fn sample(src: &[u8], w: usize, h: usize, x: usize, y: usize, c: usize, scale: usize) -> u8 {
    // Align output pixel centers with source centers and clamp at the edges.
    let unit = 2 * scale;
    let axis = |v: usize, len: usize| {
        let pos = (2 * v + 1).saturating_sub(scale);
        let left = pos / unit;
        (left, (left + 1).min(len - 1), pos % unit)
    };
    let (x0, x1, fx) = axis(x, w);
    let (y0, y1, fy) = axis(y, h);
    let at = |i: usize, j: usize| src[(j * w + i) * 4 + c] as usize;
    let row = |j| at(x0, j) * (unit - fx) + at(x1, j) * fx;
    ((row(y0) * (unit - fy) + row(y1) * fy + unit * unit / 2) / (unit * unit)) as u8
}

fn text_mask(net: &mut Network, job: &Job, src: &[u8], w: usize, h: usize) -> Result<Vec<bool>> {
    let scale = (1280. / w.max(h) as f32).min(1.);
    let dim = |v: usize| ((v as f32 * scale / 32.).round() as usize).max(1) * 32;
    let (tw, th) = (dim(w), dim(h));
    let mut rgb = vec![0.; tw * th * 3];
    for y in 0..th {
        for x in 0..tw {
            let i = ((y * h / th) * w + x * w / tw) * 4;
            for c in 0..3 {
                rgb[c * tw * th + y * tw + x] = (src[i + c] as f32 / 255.
                    - [0.485, 0.456, 0.406][c])
                    / [0.229, 0.224, 0.225][c];
            }
        }
    }
    let scores = net.run(job, rgb, tw, th, [1, th, tw])?;
    // Expand DB text cores to protect stroke edges.
    let mut map = vec![false; tw * th];
    for (i, &value) in scores.iter().enumerate() {
        if value < 0.3 {
            continue;
        }
        let (x, y) = (i % tw, i / tw);
        for row in y.saturating_sub(4)..(y + 5).min(th) {
            map[row * tw + x.saturating_sub(4)..row * tw + (x + 5).min(tw)].fill(true);
        }
    }
    Ok((0..w * h)
        .map(|i| map[(i / w * th / h) * tw + (i % w * tw / w)])
        .collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotated_selection_and_alpha() {
        assert_eq!(region(&[0., 0., 0.25, 0.5], 90), Some([0.5, 0., 0.5, 0.25]));
        let p = [0, 0, 0, 0, 0, 0, 0, 240];
        for scale in [1, 3, 4] {
            let values: Vec<_> = (0..2 * scale).map(|x| sample(&p, 2, 1, x, 0, 3, scale)).collect();
            assert_eq!(values[0], 0);
            assert_eq!(values[2 * scale - 1], 240);
            assert!(values.windows(2).all(|v| v[0] <= v[1]));
        }
        assert_eq!(
            (0..4)
                .map(|i| sample(&p, 2, 1, i, 0, 3, 2))
                .collect::<Vec<_>>(),
            [0, 60, 180, 240]
        );
    }
}
