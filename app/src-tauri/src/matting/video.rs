use super::{engine, models, Job, Mode, Result, RunRequest};
use crate::{ai::media::*, alpha, OutputOptions};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
pub(super) fn infer_frame(
    engine: &mut engine::Engine,
    job: &Job,
    opts: &ort::session::RunOptions,
    rgba: &mut [u8],
    source: &Source,
    rotated: &mut Vec<u8>,
) -> Result<()> {
    let turn = source.rotation.rem_euclid(360);
    if turn == 0 {
        return engine.apply(rgba, source.w, source.h, opts, || job.check());
    }
    let (width, height) = source.display_dimensions();
    rotated.resize(rgba.len(), 0);
    let target = |x: usize, y: usize| {
        let (u, v) = match turn {
            90 => (y, source.w - 1 - x),
            180 => (source.w - 1 - x, source.h - 1 - y),
            _ => (source.h - 1 - y, x),
        };
        (v * width + u) * 4
    };
    for y in 0..source.h {
        for x in 0..source.w {
            let i = (y * source.w + x) * 4;
            let j = target(x, y);
            rotated[j..j + 4].copy_from_slice(&rgba[i..i + 4]);
        }
    }
    engine.apply(rotated, width, height, opts, || job.check())?;
    for y in 0..source.h {
        for x in 0..source.w {
            let i = (y * source.w + x) * 4;
            let j = target(x, y);
            rgba[i..i + 4].copy_from_slice(&rotated[j..j + 4]);
        }
    }
    Ok(())
}

fn video_flow(
    job: &Job,
    input: &str,
    src: &Source,
    opts: &RunRequest,
    output: Option<&OutputOptions>,
    apply: impl FnMut(&mut [u8], u64) -> Result<()>,
) -> Result<Vec<String>> {
    let projection = match opts.mode {
        Mode::Transparent => None,
        mode => {
            let mut raw = opts
                .alpha_options
                .clone()
                .unwrap_or_else(|| serde_json::json!({}));
            if !raw.is_object() {
                return Err("alphaOptions 必须是对象".into());
            }
            raw["mode"] = serde_json::json!(if matches!(mode, Mode::Stack) {
                "stack"
            } else {
                "split"
            });
            if raw.get("format").is_none() && opts.format.is_some() {
                raw["format"] = serde_json::json!(opts.format);
            }
            // The command's common preset can be used for both modes.
            let mut projected: alpha::Decompose = serde_json::from_value(raw).map_err(msg)?;
            projected.fill_preset(opts.preset.clone());
            Some(projected)
        }
    };
    let (filter, plan) = alpha::matting_plan(
        input,
        projection,
        opts.format.as_deref(),
        opts.preset.as_ref(),
        output,
        &src.audio,
        src.rotation,
    )?;
    let mut encoder = tool("ffmpeg")?;
    encoder.args([
        "-v",
        "error",
        "-nostdin",
        "-copyts",
        "-noautorotate",
        "-f",
        "nut",
        "-i",
        "pipe:0",
        "-i",
        input,
        "-filter_complex_threads",
        "1",
    ]);
    let clock_source = if filter.is_some() { "filter" } else { "demux" };
    if let Some(graph) = filter {
        encoder.args(["-filter_complex", &graph]);
    }
    let mut staged = Vec::new();
    for (path, args) in plan {
        let item = PendingOutput::new(path)?;
        encoder.args(args).args([
            "-map_metadata",
            "1",
            "-map_chapters",
            "1",
            "-avoid_negative_ts",
            "disabled",
            "-enc_time_base:v",
            clock_source,
        ]);
        encoder.arg(&item.temporary);
        staged.push(item);
    }
    relay(job, input, src, 1, encoder, apply)?;
    for pending in &mut staged {
        orientation(job, pending, src.rotation)?;
    }
    publish(job, staged)
}

pub(super) fn run(
    job: &Job,
    root: &Path,
    input: &str,
    model: models::Model,
    opts: &RunRequest,
    output: Option<&OutputOptions>,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<(Vec<String>, engine::Metrics)> {
    let src = probe(job, input)?;
    let scratch = alpha::Scratch::new(&std::env::temp_dir(), "matting-profile")?;
    let mut engine = engine::Engine::new(root, model, opts.params, scratch.0.join("ort"), || {
        job.check()
    })?;
    let run = job.run_options()?;
    let mut rotated = Vec::new();
    let mut apply = |rgba: &mut [u8], n| {
        infer_frame(&mut engine, job, &run, rgba, &src, &mut rotated)?;
        progress(n + 1, src.frames);
        Ok(())
    };
    let outputs = if src.image {
        let mut frame = one_frame(job, input, 0.0, &src)?;
        apply(&mut frame, 0)?;
        let mut paths = Vec::new();
        for mask in [false, true] {
            if mask && !opts.mask {
                break;
            }
            let suffix = if mask { "_alpha" } else { "_matte" };
            let key = alpha::matting_image_destination(input, output, suffix)?;
            let next = PendingOutput::new(key)?;
            std::fs::write(&next.temporary, png(job, &frame, &src, mask)?).map_err(msg)?;
            paths.push(next);
        }
        publish(job, paths)?
    } else {
        video_flow(job, input, &src, opts, output, &mut apply)?
    };
    Ok((outputs, engine.metrics()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matting::{models::RVM_MOBILE, preview, PreviewOptions};

    #[test]
    fn late_collision_preserves_existing_mask_and_rolls_back_rgb() -> Result<()> {
        let dir = alpha::Scratch::new(&std::env::temp_dir(), "matting-collision")?;
        let rgb = dir.0.join("人像 彩色.png");
        let mask = dir.0.join("人像 蒙版.png");
        let mut pending = Vec::new();
        for path in [&rgb, &mask] {
            let item = PendingOutput::new(crate::unique_output_path(path.clone())?)?;
            std::fs::write(&item.temporary, b"new").map_err(msg)?;
            pending.push(item);
        }
        std::fs::write(&mask, b"existing").map_err(msg)?;
        assert!(publish(&Job::new(), pending).is_err());
        assert_eq!(std::fs::read(mask).map_err(msg)?, b"existing");
        assert!(!rgb.exists());
        assert_eq!(std::fs::read_dir(&dir.0).map_err(msg)?.count(), 1);
        Ok(())
    }

    fn make_video(job: &Job, input: Option<&Path>, target: &Path) -> Result<()> {
        let intermediate = target.with_file_name("base.mov");
        let mut cmd = tool("ffmpeg")?;
        cmd.args(["-v", "error", "-nostdin"]);
        if let Some(image) = input {
            cmd.args(["-loop", "1", "-framerate", "10", "-i"])
                .arg(image);
        } else {
            cmd.args(["-f", "lavfi", "-i", "testsrc2=s=48x32:r=10:d=0.4"]);
        }
        cmd.args([
            "-f",
            "lavfi",
            "-i",
            "sine=f=400:d=0.6",
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-vf",
            r"scale=96:72,transpose=clock,setpts=N+gte(N\,2)",
            "-frames:v",
            "4",
            "-fps_mode",
            "passthrough",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ])
        .arg(&intermediate);
        let (mut p, _, _) = Process::spawn(job, &mut cmd, false, false)?;
        p.finish(job)?;
        let mut cmd = tool("ffmpeg")?;
        cmd.args(["-v", "error", "-nostdin", "-display_rotation", "90", "-i"])
            .arg(intermediate)
            .args(["-map", "0", "-c", "copy"])
            .arg(target);
        let (mut p, _, _) = Process::spawn(job, &mut cmd, false, false)?;
        p.finish(job)
    }

    fn timestamps(job: &Job, path: &str) -> Result<Vec<String>> {
        let mut cmd = tool("ffprobe")?;
        cmd.args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=best_effort_timestamp_time",
            "-of",
            "json",
            path,
        ]);
        let info: serde_json::Value =
            serde_json::from_slice(&collect(job, &mut cmd, None)?).map_err(msg)?;
        Ok(info["frames"]
            .as_array()
            .ok_or("未读到视频 PTS")?
            .iter()
            .map(|f| f["best_effort_timestamp_time"].as_str().unwrap().into())
            .collect())
    }

    fn fixture_output(
        job: &Job,
        input: &str,
        out: &str,
        expected: &[String],
        has_alpha: bool,
        has_audio: bool,
    ) -> Result<()> {
        let info = probe_info(job, out)?;
        let track = video_stream(&info)?;
        assert_eq!(angle(track).rem_euclid(360), 90);
        assert_eq!(
            crate::alpha::has_alpha(track),
            has_alpha,
            "{input} -> {out}"
        );
        assert_eq!(
            info["streams"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["codec_type"] == "audio"),
            has_audio
        );
        assert_eq!(timestamps(job, out)?, expected);
        Ok(())
    }

    #[test]
    fn ffmpeg_nut_relay_keeps_vfr_audio_rotation_and_w1b_outputs() -> Result<()> {
        let job = Job::new();
        let scratch = alpha::Scratch::new(&std::env::temp_dir(), "matting-pipe-test")?;
        let input = scratch.0.join("vfr.mov");
        make_video(&job, None, &input)?;
        let input = input.to_str().unwrap();
        let src = probe(&job, input)?;
        let expected = timestamps(&job, input)?;
        let clock = expected
            .iter()
            .map(|s| s.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        let relative = clock
            .iter()
            .map(|&p| ((p - clock[0]) * 1000.0).round() as i64)
            .collect::<Vec<_>>();
        assert_eq!(relative, [0, 100, 300, 400]);
        for mode in [Mode::Transparent, Mode::Split, Mode::Stack] {
            let options = RunRequest {
                mode,
                format: Some(
                    if matches!(mode, Mode::Transparent) {
                        "ffv1_alpha"
                    } else {
                        "h264"
                    }
                    .into(),
                ),
                ..Default::default()
            };
            let outputs = video_flow(&job, input, &src, &options, None, |frame, _| {
                for (n, p) in frame.chunks_exact_mut(4).enumerate() {
                    p[3] = if n % 96 < 48 { 0 } else { 255 };
                }
                Ok(())
            })?;
            assert_eq!(
                outputs.len(),
                if matches!(mode, Mode::Split) { 2 } else { 1 }
            );
            for (i, path) in outputs.iter().enumerate() {
                fixture_output(
                    &job,
                    input,
                    path,
                    &expected,
                    matches!(mode, Mode::Transparent),
                    i == 0,
                )?;
            }
        }
        Ok(())
    }

    #[test]
    fn stopping_relay_reaps_children_and_leaves_no_partial_output() -> Result<()> {
        let job = Job::new();
        let dir = alpha::Scratch::new(&std::env::temp_dir(), "matting-cancel-media")?;
        let input = dir.0.join("source.mov");
        make_video(&job, None, &input)?;
        let input = input.to_str().unwrap();
        let source = probe(&job, input)?;
        let mut stop = None;
        let error = video_flow(
            &job,
            input,
            &source,
            &RunRequest::default(),
            None,
            |_pixels, frame| {
                if frame == 1 {
                    stop = Some(std::time::Instant::now());
                    job.cancel();
                }
                Ok(())
            },
        )
        .unwrap_err();
        assert!(error.contains("取消"), "{error}");
        let latency = stop
            .ok_or("did not reach the cancellation point")?
            .elapsed();
        assert!(latency.as_secs_f32() < 2.0, "cancel took {latency:?}");
        println!(
            "active raw-pipe cancel and teardown: {:.0} ms",
            latency.as_secs_f64() * 1000.0
        );
        assert_eq!(std::fs::read_dir(&dir.0).map_err(msg)?.count(), 2);
        Ok(())
    }

    #[test]
    #[ignore = "requires RVM MobileNetV3 weights, DirectML and synthetic portrait PNG/MP4"]
    fn directml_exports_and_cancels_without_overwriting() -> Result<()> {
        let cache = PathBuf::from(std::env::var_os("SHADOW_MATTING_TEST_MODELS").ok_or("models")?);
        let dir = alpha::Scratch::new(&std::env::temp_dir(), "matting-export")?;
        let opts: RunRequest = serde_json::from_value(serde_json::json!({
            "device":"directml", "deviceId":0, "format":"ffv1_alpha", "mask":true
        }))
        .map_err(msg)?;
        for (name, ext, expected) in [
            ("SHADOW_MATTING_TEST_PORTRAIT", "png", 1),
            ("SHADOW_MATTING_TEST_VIDEO", "mp4", 8),
        ] {
            let source = dir.0.join(format!("合成 人像.{ext}"));
            std::fs::copy(std::env::var_os(name).ok_or(name)?, &source).map_err(msg)?;
            let input = source.to_str().unwrap();
            let prior = source.with_file_name(if ext == "png" {
                "合成人像_matte.png"
            } else {
                "合成人像_matte.mkv"
            });
            std::fs::write(&prior, b"keep").map_err(msg)?;
            let job = Job::new();
            let start = std::time::Instant::now();
            let mut frames = Vec::new();
            let (paths, metrics) = run(&job, &cache, input, RVM_MOBILE, &opts, None, |n, _| {
                frames.push(n)
            })?;
            let elapsed = start.elapsed();
            assert_eq!(frames, (1..=expected).collect::<Vec<_>>());
            assert!(metrics.dml_nodes > 0 && metrics.frames == expected);
            assert_eq!(std::fs::read(&prior).map_err(msg)?, b"keep");
            assert!(paths[0].ends_with(if ext == "png" {
                "_matte_2.png"
            } else {
                "_matte_2.mkv"
            }));
            let src = probe(&job, input)?;
            let out = probe(&job, &paths[0])?;
            assert_eq!((out.w, out.h, &out.audio), (src.w, src.h, &src.audio));
            let mut cmd = tool("ffmpeg")?;
            cmd.args([
                "-v", "error", "-xerror", "-i", &paths[0], "-pix_fmt", "rgba", "-f", "rawvideo",
                "pipe:1",
            ]);
            let bytes = collect(&job, &mut cmd, None)?;
            assert_eq!(bytes.len(), src.bytes() * expected as usize);
            let mut ranges = Vec::new();
            for frame in bytes.chunks_exact(src.bytes()) {
                let (lo, hi) = frame
                    .chunks_exact(4)
                    .fold((255, 0), |(lo, hi), p| (lo.min(p[3]), hi.max(p[3])));
                assert!(lo < 32 && hi > 225, "alpha {lo}..{hi}");
                assert!(frame.chunks_exact(4).any(|p| p[3] > 225 && p[0] > 100));
                ranges.push((lo, hi));
            }
            println!(
                "{ext} {}x{} {elapsed:?} alpha {ranges:?} {metrics:?}",
                src.w, src.h
            );
            if src.image {
                let mask = one_frame(&job, &paths[1], 0.0, &src)?;
                assert!(mask
                    .chunks_exact(4)
                    .zip(bytes.chunks_exact(4))
                    .all(|(m, p)| m[0] == p[3]));
            } else {
                assert_eq!(timestamps(&job, input)?, timestamps(&job, &paths[0])?);
            }
            let count = std::fs::read_dir(&dir.0).map_err(msg)?.count();
            let mut stopped = None;
            let result = run(&job, &cache, input, RVM_MOBILE, &opts, None, |_, _| {
                stopped = Some(std::time::Instant::now());
                job.cancel();
            });
            assert!(result.unwrap_err().contains("取消"));
            println!("{ext} teardown {:?}", stopped.unwrap().elapsed());
            assert_eq!(std::fs::read_dir(&dir.0).map_err(msg)?.count(), count);
            assert!(job
                .children
                .lock()
                .unwrap()
                .iter()
                .all(|child| child.upgrade().is_none()));
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires official RVM weights, DirectML runtime and a portrait fixture"]
    fn directml_rvm_preview_and_video() -> Result<()> {
        let job = Job::new();
        let scratch = alpha::Scratch::new(&std::env::temp_dir(), "matting-dml-test")?;
        let cache = PathBuf::from(
            std::env::var_os("SHADOW_MATTING_TEST_MODELS").ok_or("SHADOW_MATTING_TEST_MODELS")?,
        );
        let image = PathBuf::from(
            std::env::var_os("SHADOW_MATTING_TEST_PORTRAIT")
                .ok_or("SHADOW_MATTING_TEST_PORTRAIT")?,
        );
        let params = engine::Params {
            device: engine::Device::Directml,
            ..Default::default()
        };
        let preview = preview(
            &job,
            &cache,
            image.to_str().unwrap(),
            0.0,
            RVM_MOBILE,
            PreviewOptions { params, mask: true },
        )?;
        assert!(preview
            .rgba_png
            .starts_with("data:image/png;base64,iVBORw0KGgo"));
        assert!(preview
            .mask_png
            .as_ref()
            .unwrap()
            .starts_with("data:image/png;base64,iVBORw0KGgo"));
        assert!(preview.metrics.dml_nodes > 0);
        use base64::Engine as _;
        let png = base64::engine::general_purpose::STANDARD
            .decode(preview.rgba_png.split_once(',').unwrap().1)
            .map_err(msg)?;
        let png_path = scratch.0.join("preview.png");
        std::fs::write(&png_path, &png).map_err(msg)?;
        let src = probe(&job, png_path.to_str().unwrap())?;
        let pixels = one_frame(&job, png_path.to_str().unwrap(), 0.0, &src)?;
        let (lo, hi) = pixels
            .chunks_exact(4)
            .fold((255, 0), |(l, h), p| (l.min(p[3]), h.max(p[3])));
        assert!(
            lo < 32 && hi > 225,
            "real portrait alpha extremes: {lo} {hi}"
        );
        println!(
            "Preview {}x{} alpha {lo}..{hi}: {:?}",
            preview.width, preview.height, preview.metrics
        );
        let input = scratch.0.join("rvm.mov");
        make_video(&job, Some(&image), &input)?;
        let input = input.to_str().unwrap();
        let expected = timestamps(&job, input)?;
        for mode in [Mode::Transparent, Mode::Split] {
            let start = std::time::Instant::now();
            let transparent = matches!(mode, Mode::Transparent);
            let opts = RunRequest {
                params,
                mode,
                format: Some(if transparent { "ffv1_alpha" } else { "h264" }.into()),
                ..Default::default()
            };
            let (outputs, metrics) = run(&job, &cache, input, RVM_MOBILE, &opts, None, |_, _| {})?;
            assert!(metrics.dml_nodes > 0 && metrics.frames == 4);
            let elapsed = start.elapsed().as_secs_f64();
            println!(
                "{}: {:?}, total {:.1} ms, {:.2} fps",
                if transparent { "transparent" } else { "split" },
                metrics,
                elapsed * 1000.0,
                4.0 / elapsed
            );
            for (i, path) in outputs.iter().enumerate() {
                fixture_output(&job, input, path, &expected, transparent, i == 0)?;
            }
        }
        Ok(())
    }
}
