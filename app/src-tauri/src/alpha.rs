use super::{append_video_rate_control, OutputOptions, OutputPathReservation};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Layout {
    #[default]
    RgbTop,
    AlphaTop,
    RgbLeft,
    AlphaLeft,
}

impl Layout {
    fn vertical(self) -> bool {
        matches!(self, Self::RgbTop | Self::AlphaTop)
    }

    fn alpha_first(self) -> bool {
        matches!(self, Self::AlphaTop | Self::AlphaLeft)
    }
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Background {
    #[default]
    Black,
    White,
    Original,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Split,
    Stack,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Audio {
    Rgb,
    Both,
    Keep,
    Mute,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Range {
    #[default]
    Tv,
    Pc,
}

impl Range {
    fn value(self) -> &'static str {
        match self {
            Self::Tv => "tv",
            Self::Pc => "pc",
        }
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Preset {
    video_codec: String,
    video_profile: String,
    container: String,
    crf: Option<i32>,
    speed_preset: String,
    tune: String,
    video_level: String,
    rate_mode: String,
    video_bitrate: i32,
    maxrate: i32,
    bufsize: i32,
    two_pass: bool,
    audio_only: bool,
    no_audio: bool,
    audio_codec: String,
    audio_bitrate: i32,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct Format {
    id: &'static str,
    label: &'static str,
    container: &'static str,
    video_codec: &'static str,
    pixel_format: &'static str,
    profile: &'static str,
}

impl Format {
    fn supports_full_range(self) -> bool {
        // FFmpeg's MOV/ProRes 422 path advertises TV even when given PC samples.
        self.id != "prores422hq"
    }
}

const COMPOSE: &[Format] = &[
    Format {
        id: "prores4444",
        label: "MOV · ProRes 4444",
        container: "mov",
        video_codec: "prores_ks",
        pixel_format: "yuva444p10le",
        profile: "4",
    },
    Format {
        id: "vp9_alpha",
        label: "WebM · VP9 Alpha",
        container: "webm",
        video_codec: "libvpx-vp9",
        pixel_format: "yuva420p",
        profile: "",
    },
    Format {
        id: "png_alpha",
        label: "MOV · PNG Alpha",
        container: "mov",
        video_codec: "png",
        pixel_format: "rgba",
        profile: "",
    },
    Format {
        id: "qtrle",
        label: "MOV · Animation Alpha",
        container: "mov",
        video_codec: "qtrle",
        pixel_format: "argb",
        profile: "",
    },
    Format {
        id: "ffv1_alpha",
        label: "MKV · FFV1 Alpha",
        container: "mkv",
        video_codec: "ffv1",
        pixel_format: "bgra",
        profile: "",
    },
];
const DECOMPOSE: &[Format] = &[
    Format {
        id: "h264",
        label: "MP4 · H.264",
        container: "mp4",
        video_codec: "libx264",
        pixel_format: "yuv420p",
        profile: "",
    },
    Format {
        id: "h265",
        label: "MP4 · H.265",
        container: "mp4",
        video_codec: "libx265",
        pixel_format: "yuv420p",
        profile: "",
    },
    Format {
        id: "prores422hq",
        label: "MOV · ProRes 422 HQ",
        container: "mov",
        video_codec: "prores_ks",
        pixel_format: "yuv422p10le",
        profile: "3",
    },
    Format {
        id: "ffv1",
        label: "MKV · FFV1",
        container: "mkv",
        video_codec: "ffv1",
        pixel_format: "yuv420p",
        profile: "",
    },
    Format {
        id: "vp9",
        label: "WebM · VP9",
        container: "webm",
        video_codec: "libvpx-vp9",
        pixel_format: "yuv420p",
        profile: "",
    },
];

#[tauri::command]
pub(super) fn alpha_capabilities() -> serde_json::Value {
    let decompose: Vec<_> = DECOMPOSE
        .iter()
        .map(|f| {
            let mut item = serde_json::json!(f);
            item["ranges"] = if f.supports_full_range() {
                serde_json::json!(["tv", "pc"])
            } else {
                serde_json::json!(["tv"])
            };
            item
        })
        .collect();
    serde_json::json!({"compose": COMPOSE, "decompose": decompose})
}

fn encoding(alpha: bool, id: Option<&str>, preset: Option<&Preset>) -> Result<Format, String> {
    let list = if alpha { COMPOSE } else { DECOMPOSE };
    let mut selected = list[0];
    if let Some(id) = id {
        selected = *list
            .iter()
            .find(|f| f.id == id)
            .ok_or("不支持的透明通道编码格式")?;
    }
    if let Some(p) = preset {
        if p.two_pass || p.audio_only || p.rate_mode == "filesize" {
            return Err("透明通道任务不支持两遍编码、目标文件大小或纯音频预设".into());
        }
        let codec = if p.video_codec == "prores" {
            "prores_ks"
        } else {
            &p.video_codec
        };
        let compatible = list.iter().find(|f| {
            f.video_codec == codec && (p.container.is_empty() || f.container == p.container)
        });
        if !codec.is_empty() {
            let found = *compatible.ok_or("转码预设的容器或编码器不支持此透明通道操作")?;
            if id.is_some() && selected.id != found.id {
                return Err("编码格式与转码预设不一致".into());
            }
            selected = found;
        } else if !p.container.is_empty() && p.container != selected.container {
            return Err("转码预设的容器与编码格式不一致".into());
        }
        if selected.video_codec == "prores_ks" && !p.video_profile.is_empty() {
            match (alpha, p.video_profile.as_str()) {
                (true, "4444" | "4") | (false, "422hq" | "hq" | "3") => (),
                (true, "4444xq" | "5") => selected.profile = "5",
                _ => return Err("该 ProRes 预设与当前透明通道操作不兼容".into()),
            }
        }
    }
    Ok(selected)
}

struct Source {
    width: i64,
    height: i64,
    duration: f32,
    alpha: bool,
    vp9_alpha: bool,
    audio: Vec<String>,
}

fn alpha_tag(video: &serde_json::Value) -> bool {
    video["tags"].as_object().is_some_and(|tags| {
        tags.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("alpha_mode")
                && (v.as_str() == Some("1") || v.as_i64() == Some(1))
        })
    })
}

pub(super) fn has_alpha(video: &serde_json::Value) -> bool {
    let pix = video["pix_fmt"].as_str().unwrap_or("");
    alpha_tag(video)
        || [
            "yuva", "gbrap", "rgba", "bgra", "argb", "abgr", "ayuv", "ya", "vuya",
        ]
        .iter()
        .any(|p| pix.starts_with(p))
}

fn source(input: &str) -> Result<Source, String> {
    if cfg!(windows)
        && ["ffmpeg", "ffprobe"]
            .iter()
            .any(|tool| !super::resolve_media_program(tool).is_absolute())
    {
        return Err("找不到受控的 FFmpeg / FFprobe，请使用随包或 Shadow Manager 运行时".into());
    }
    let probe = super::get_video_info_blocking(input.into())?;
    let streams = probe["streams"].as_array().ok_or("无法读取媒体轨道")?;
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video")
        .ok_or("输入没有视频轨道")?;
    let duration = [&probe["format"]["duration"], &video["duration"]]
        .into_iter()
        .filter_map(|d| d.as_str()?.parse::<f32>().ok())
        .find(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(0.0);
    Ok(Source {
        width: video["width"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or("无法读取视频宽度")?,
        height: video["height"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or("无法读取视频高度")?,
        duration,
        alpha: has_alpha(video),
        vp9_alpha: alpha_tag(video) && video["codec_name"] == "vp9",
        audio: streams
            .iter()
            .filter(|s| s["codec_type"] == "audio")
            .map(|s| s["codec_name"].as_str().unwrap_or("").to_string())
            .collect(),
    })
}

fn compose_filter(w: i64, h: i64, layout: Layout) -> Result<String, String> {
    if (if layout.vertical() { h } else { w }) % 2 != 0 {
        return Err("拼接轴长度必须能平分为两幅等大的画面".into());
    }
    let (w, h, x, y) = if layout.vertical() {
        (w, h / 2, 0, h / 2)
    } else {
        (w / 2, h, w / 2, 0)
    };
    let (rgb, mask) = if layout.alpha_first() {
        ((x, y), (0, 0))
    } else {
        ((0, 0), (x, y))
    };
    Ok(format!(
        "[0:v:0]format=yuv444p,split=2[r0][a0];[r0]crop={w}:{h}:{}:{}[rgb];[a0]crop={w}:{h}:{}:{},scale=in_range=auto:out_range=pc,format=gray[mask];[rgb][mask]alphamerge[out]",
        rgb.0,rgb.1,mask.0,mask.1
    ))
}

fn decompose_filter(options: &Decompose, format: Format, mask_format: Format) -> String {
    let base = "[0:v:0]format=rgba,pad=ceil(iw/2)*2:ceil(ih/2)*2:0:0:color=black@0";
    let (prefix, rgb) = match options.background {
        Background::Original => (format!("{base},split=2[rgb0][alpha0];"), "rgb0"),
        background => {
            let value = if matches!(background, Background::White) {
                255
            } else {
                0
            };
            (format!("{base},split=3[fg][bg][alpha0];[bg]lutrgb=r={value}:g={value}:b={value}:a=255[solid];[solid][fg]overlay=format=rgb:shortest=1[rgb0];"), "rgb0")
        }
    };
    let range = options.range.value();
    let rgb_range = if matches!(options.mode, Mode::Stack) {
        range
    } else {
        "tv"
    };
    let mask_range = if matches!(options.mode, Mode::Stack) {
        range
    } else if !mask_format.supports_full_range() {
        "tv"
    } else {
        "pc"
    };
    let out = |input: &str, range: &str, pix: &str, label: &str, mask| {
        let mask = if mask { "alphaextract," } else { "" };
        format!("[{input}]{mask}scale=in_range=pc:out_range={range}:out_color_matrix=bt709,format={pix}[{label}]")
    };
    let filters = format!(
        "{prefix}{};{}",
        out(rgb, rgb_range, format.pixel_format, "rgb", false),
        out("alpha0", mask_range, mask_format.pixel_format, "mask", true)
    );
    if matches!(options.mode, Mode::Split) {
        return filters;
    }
    let layout = options.layout.unwrap_or(Layout::AlphaTop);
    let order = if layout.alpha_first() {
        "[mask][rgb]"
    } else {
        "[rgb][mask]"
    };
    let join = if layout.vertical() {
        "vstack"
    } else {
        "hstack"
    };
    format!("{filters};{order}{join}=inputs=2:shortest=1[out]")
}

fn add(args: &mut Vec<String>, values: &[&str]) {
    args.extend(values.iter().map(|s| s.to_string()));
}

fn video(args: &mut Vec<String>, f: Format, p: Option<&Preset>) {
    add(args, &["-c:v", f.video_codec, "-pix_fmt", f.pixel_format]);
    if !f.profile.is_empty() {
        add(args, &["-profile:v", f.profile]);
    }
    if matches!(f.video_codec, "libx264" | "libx265" | "libvpx-vp9") {
        let p = p.cloned().unwrap_or_default();
        let default_crf = if f.video_codec == "libvpx-vp9" {
            18
        } else {
            16
        };
        let max_crf = if f.video_codec == "libvpx-vp9" {
            63
        } else {
            51
        };
        let rate_mode = if p.rate_mode.is_empty() && p.video_bitrate > 0 {
            "bitrate"
        } else {
            &p.rate_mode
        };
        append_video_rate_control(
            args,
            f.video_codec,
            rate_mode,
            p.crf.unwrap_or(default_crf).clamp(0, max_crf),
            p.video_bitrate,
            p.maxrate,
            p.bufsize,
        );
        if matches!(f.video_codec, "libx264" | "libx265") {
            if matches!(
                p.speed_preset.as_str(),
                "ultrafast"
                    | "superfast"
                    | "veryfast"
                    | "faster"
                    | "fast"
                    | "medium"
                    | "slow"
                    | "slower"
                    | "veryslow"
                    | "placebo"
            ) {
                add(args, &["-preset", &p.speed_preset]);
            }
            if matches!(
                p.tune.as_str(),
                "film"
                    | "animation"
                    | "grain"
                    | "stillimage"
                    | "fastdecode"
                    | "zerolatency"
                    | "psnr"
                    | "ssim"
            ) {
                add(args, &["-tune", &p.tune]);
            }
            if !p.video_level.is_empty()
                && p.video_level.len() <= 6
                && p.video_level.as_bytes()[0].is_ascii_digit()
                && p.video_level
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b == b'.')
            {
                add(args, &["-level:v", &p.video_level]);
            }
            if matches!(
                (f.video_codec, p.video_profile.as_str()),
                ("libx264", "baseline" | "main" | "high")
                    | ("libx265", "main" | "mainstillpicture")
            ) {
                super::append_video_profile(args, f.video_codec, &p.video_profile);
            }
        }
        if f.id == "vp9_alpha" {
            add(args, &["-auto-alt-ref", "0"]);
        }
    }
    add(args, &["-fps_mode", "passthrough"]);
    if matches!(f.container, "mp4" | "mov") {
        add(args, &["-movflags", "+faststart"]);
    }
}

fn audio(args: &mut Vec<String>, f: Format, p: Option<&Preset>, tracks: &[String], keep: bool) {
    if !keep || tracks.is_empty() || p.is_some_and(|p| p.no_audio) {
        add(args, &["-an"]);
        return;
    }
    add(args, &["-map", "0:a?"]);
    let requested = p.map(|p| p.audio_codec.as_str()).unwrap_or("");
    let aac_safe = |c: &str| matches!(c, "aac" | "mp3" | "alac" | "ac3" | "eac3");
    let webm_safe = |c: &str| matches!(c, "opus" | "vorbis");
    let channels_safe = match f.container {
        "webm" => tracks.iter().all(|c| webm_safe(c)),
        "mp4" => tracks.iter().all(|c| aac_safe(c)),
        _ => true,
    };
    let encoder = match (f.container, requested) {
        (_, "" | "copy") if channels_safe => "copy",
        ("webm", "libopus" | "libvorbis") => requested,
        ("webm", _) => "libopus",
        ("mp4", "aac" | "libmp3lame" | "alac" | "ac3" | "eac3") => requested,
        ("mp4", _) => "aac",
        (_, "copy" | "") => "copy",
        (
            _,
            "aac" | "alac" | "pcm_s16le" | "pcm_s24le" | "libopus" | "libvorbis" | "libmp3lame",
        ) => requested,
        _ => "aac",
    };
    add(args, &["-c:a", encoder]);
    if matches!(
        encoder,
        "aac" | "libopus" | "libvorbis" | "libmp3lame" | "ac3" | "eac3"
    ) {
        let mut bitrate = p
            .filter(|p| p.audio_codec == encoder)
            .map(|p| p.audio_bitrate)
            .unwrap_or(0);
        if bitrate <= 0 {
            bitrate = if encoder == "libopus" { 160 } else { 256 };
        }
        add(args, &["-b:a", &format!("{bitrate}k")]);
    }
}

fn base_args(input: &str, filter: &str, vp9_alpha: bool) -> Vec<String> {
    let mut args = Vec::new();
    add(
        &mut args,
        &["-nostdin", "-y", "-filter_complex_threads", "1"],
    );
    if vp9_alpha {
        add(&mut args, &["-c:v", "libvpx-vp9"]);
    }
    add(&mut args, &["-i", input, "-filter_complex", filter]);
    args
}

pub(super) struct Scratch(pub PathBuf);
impl Scratch {
    pub(super) fn new(parent: &Path, label: &str) -> Result<Self, String> {
        let path = parent.join(format!(
            ".shadow-{label}-{}-{}",
            std::process::id(),
            super::next_ffmpeg_task_id()
        ));
        std::fs::create_dir(&path).map_err(|e| format!("无法创建临时目录：{e}"))?;
        Ok(Self(path))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn destination(
    input: &str,
    output: Option<&OutputOptions>,
    suffix: &str,
    f: Format,
) -> Result<PathBuf, String> {
    let mut output = output.cloned().unwrap_or_else(|| OutputOptions {
        mode: "source".into(),
        name_template: String::new(),
        subdirectory: String::new(),
        directory: String::new(),
        preset_name: String::new(),
        resolution: String::new(),
        fps_label: String::new(),
        codec_label: String::new(),
        bitrate_label: String::new(),
        unique_name: true,
    });
    if matches!(output.mode.as_str(), "" | "source") && !output.codec_label.is_empty() {
        output.mode = "rename".into();
        output.name_template = "{name}_{res}_{fps}_{codec}_{bitrate}{suffix}".into();
    } else if matches!(output.mode.as_str(), "" | "source") && !output.preset_name.is_empty() {
        output.mode = "rename".into();
        output.name_template = "{name}_{preset}{suffix}".into();
    }
    if !output.name_template.is_empty() && !output.name_template.contains("{suffix}") {
        let name = output.name_template.trim();
        let extension = name.rsplit_once('.').filter(|(_, ext)| {
            ["{ext}", "mov", "mp4", "webm", "mkv"]
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        });
        output.name_template = if let Some((stem, _)) = extension {
            format!("{stem}{{suffix}}.{{ext}}")
        } else {
            format!("{name}{{suffix}}")
        };
    }
    output.unique_name = true;
    super::resolve_output_path(input, Some(&output), suffix, f.container)
}

// A file may appear after name reservation. std::fs::rename replaces it on Windows.
#[cfg(windows)]
pub(super) fn publish_new(temp: &Path, path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(temp), wide(path));
    // Both UTF-16 strings remain alive for the call. Scratch is beside the destination.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn publish_new(temp: &Path, path: &Path) -> std::io::Result<()> {
    std::fs::hard_link(temp, path)
}

fn render(
    mut args: Vec<String>,
    outputs: Vec<(PathBuf, Vec<String>)>,
    duration: f32,
    window: &tauri::Window,
    stage: &str,
) -> Result<Vec<String>, String> {
    let mut scratch = Vec::new();
    let mut temps = Vec::new();
    let mut reservations = Vec::new();
    for (path, options) in &outputs {
        reservations.push(OutputPathReservation::for_unique_output(path, true));
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let temp = Scratch::new(parent, "alpha")?;
        let file = temp.0.join(path.file_name().ok_or("无效输出文件名")?);
        args.extend(options.iter().cloned());
        args.push(file.to_string_lossy().into_owned());
        scratch.push(temp);
        temps.push(file);
    }
    super::run_with_progress(&args, duration, window, stage)?;
    let mut published: Vec<&Path> = Vec::new();
    for ((path, _), temp) in outputs.iter().zip(temps) {
        if let Err(e) = publish_new(&temp, path) {
            for prior in published {
                let _ = std::fs::remove_file(prior);
            }
            return Err(format!("无法写入 {}：{e}", path.display()));
        }
        published.push(path);
    }
    Ok(outputs
        .into_iter()
        .map(|(path, _)| path.to_string_lossy().into_owned())
        .collect())
}

pub(super) fn compose(
    input: String,
    fps: Option<f32>,
    output: Option<OutputOptions>,
    layout: Option<Layout>,
    format: Option<String>,
    preset: Option<Preset>,
    window: &tauri::Window,
) -> Result<String, String> {
    super::ensure_video_input(&input)?;
    let src = source(&input)?;
    let f = encoding(true, format.as_deref(), preset.as_ref())?;
    let filter = compose_filter(src.width, src.height, layout.unwrap_or_default())?;
    let args = base_args(&input, &filter, false);
    let mut out = Vec::new();
    add(&mut out, &["-map", "[out]"]);
    video(&mut out, f, preset.as_ref());
    if let Some(fps) = fps.filter(|n| n.is_finite() && *n > 0.0) {
        // The explicit legacy override is the only path that changes the timeline.
        add(&mut out, &["-fps_mode", "cfr", "-r", &fps.to_string()]);
    }
    audio(&mut out, f, preset.as_ref(), &src.audio, true);
    let path = destination(&input, output.as_ref(), "_alpha", f)?;
    Ok(render(
        args,
        vec![(path, out)],
        src.duration,
        window,
        "合成透明通道",
    )?
    .remove(0))
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Decompose {
    mode: Mode,
    layout: Option<Layout>,
    background: Background,
    audio: Option<Audio>,
    range: Range,
    format: Option<String>,
    preset: Option<Preset>,
    mask_format: Option<String>,
    mask_preset: Option<Preset>,
}

#[cfg(windows)]
impl Decompose {
    pub(super) fn fill_preset(&mut self, preset: Option<Preset>) {
        if self.preset.is_none() {
            self.preset = preset;
        }
    }
}

#[cfg(windows)]
pub(super) fn matting_image_destination(
    input: &str,
    output: Option<&OutputOptions>,
    suffix: &str,
) -> Result<PathBuf, String> {
    let png = Format {
        container: "png",
        ..COMPOSE[2]
    };
    destination(input, output, suffix, png)
}

fn opaque_output(
    f: Format,
    p: Option<&Preset>,
    label: &str,
    range: &str,
    tracks: &[String],
    keep: bool,
) -> Vec<String> {
    let mut args = Vec::new();
    add(&mut args, &["-map", label]);
    video(&mut args, f, p);
    add(
        &mut args,
        &[
            "-color_range",
            range,
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
        ],
    );
    audio(&mut args, f, p, tracks, keep);
    args
}

type Outputs = Vec<(PathBuf, Vec<String>)>;

fn projection(
    input: &str,
    o: Decompose,
    output_options: Option<&OutputOptions>,
    tracks: &[String],
) -> Result<(String, Outputs), String> {
    let p = o.preset.as_ref();
    let f = encoding(false, o.format.as_deref(), p)?;
    if matches!((o.mode, o.range), (Mode::Stack, Range::Pc)) && !f.supports_full_range() {
        return Err(
            "ProRes 422 HQ MOV 不可靠地标记满量程。请选 TV 范围，或换用 H.264、H.265、VP9 或 FFV1"
                .into(),
        );
    }
    let mp = o.mask_preset.as_ref().or(p);
    let m = if o.mask_format.is_some() || o.mask_preset.is_some() {
        encoding(false, o.mask_format.as_deref(), o.mask_preset.as_ref())?
    } else {
        f
    };
    let filter = decompose_filter(&o, f, if matches!(o.mode, Mode::Stack) { f } else { m });
    let sound = o.audio.unwrap_or(if matches!(o.mode, Mode::Stack) {
        Audio::Keep
    } else {
        Audio::Rgb
    });
    let path = |suffix, format| destination(input, output_options, suffix, format);
    let outputs = match o.mode {
        Mode::Stack => vec![(
            path("_packed", f)?,
            opaque_output(
                f,
                p,
                "[out]",
                o.range.value(),
                tracks,
                !matches!(sound, Audio::Mute),
            ),
        )],
        Mode::Split => vec![
            (
                path("_rgb", f)?,
                opaque_output(f, p, "[rgb]", "tv", tracks, !matches!(sound, Audio::Mute)),
            ),
            (
                path("_alpha", m)?,
                opaque_output(
                    m,
                    if o.mask_format.is_some() {
                        o.mask_preset.as_ref()
                    } else {
                        mp
                    },
                    "[mask]",
                    if m.supports_full_range() { "pc" } else { "tv" },
                    tracks,
                    matches!(sound, Audio::Both),
                ),
            ),
        ],
    };
    Ok((filter, outputs))
}

#[cfg(windows)]
pub(super) fn matting_plan(
    input: &str,
    projection_options: Option<Decompose>,
    format: Option<&str>,
    preset: Option<&Preset>,
    output_options: Option<&OutputOptions>,
    tracks: &[String],
    angle: i64,
) -> Result<(Option<String>, Outputs), String> {
    let (filter, mut outputs) = if let Some(mut options) = projection_options {
        if matches!(options.mode, Mode::Stack) {
            // Layout is selected in display coordinates even when pixels retain their coded orientation.
            let layout = options.layout.unwrap_or(Layout::AlphaTop);
            let direction = match layout {
                Layout::AlphaTop => 0,
                Layout::AlphaLeft => 1,
                Layout::RgbTop => 2,
                Layout::RgbLeft => 3,
            };
            options.layout = Some(
                [
                    Layout::AlphaTop,
                    Layout::AlphaLeft,
                    Layout::RgbTop,
                    Layout::RgbLeft,
                ][(direction as i64 - angle / 90).rem_euclid(4) as usize],
            );
        }
        let (filter, outputs) = projection(input, options, output_options, tracks)?;
        (Some(filter), outputs)
    } else {
        let f = encoding(true, format, preset)?;
        let mut args = vec!["-map".into(), "0:v:0".into()];
        if f.id == "vp9_alpha" {
            add(
                &mut args,
                &["-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2:0:0:color=black@0"],
            );
        }
        video(&mut args, f, preset);
        audio(&mut args, f, preset, tracks, true);
        (
            None,
            vec![(destination(input, output_options, "_matte", f)?, args)],
        )
    };
    for (_, opts) in &mut outputs {
        for arg in opts {
            if arg == "0:a?" {
                *arg = "1:a?".into();
            }
        }
    }
    Ok((filter, outputs))
}

#[tauri::command]
pub(super) async fn decompose_alpha(
    input: String,
    options: Option<Decompose>,
    output_options: Option<OutputOptions>,
    window: tauri::Window,
) -> Result<Vec<String>, String> {
    let _batch = super::MediaBatch::start(window.label())?;
    super::run_blocking(move || {
        super::ensure_video_input(&input)?;
        super::MediaBatch::check(window.label())?;
        let src = source(&input)?;
        super::MediaBatch::check(window.label())?;
        if !src.alpha {
            return Err("输入视频没有透明通道；请先选择带 Alpha 的视频".into());
        }
        let (filter, outputs) = projection(
            &input,
            options.unwrap_or_default(),
            output_options.as_ref(),
            &src.audio,
        )?;
        let args = base_args(&input, &filter, src.vp9_alpha);
        render(args, outputs, src.duration, &window, "拆解透明通道")
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::Stdio;

    fn fixture(root: &Path) -> PathBuf {
        let path = root.join("fixture.mkv");
        let mut args = vec![];
        add(
            &mut args,
            &[
                "-v",
                "error",
                "-f",
                "rawvideo",
                "-pixel_format",
                "rgba",
                "-video_size",
                "31x23",
                "-framerate",
                "10",
                "-i",
                "pipe:0",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=0.4",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-vf",
                "setpts=if(eq(N\\,2)\\,3\\,N)",
                "-fps_mode",
                "passthrough",
                "-c:v",
                "ffv1",
                "-pix_fmt",
                "bgra",
                "-c:a",
                "pcm_s16le",
            ],
        );
        let mut child = super::super::media_command("ffmpeg")
            .args(args)
            .arg(&path)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let pixels: Vec<u8> = (0..31 * 23 * 3)
            .flat_map(|n| [255, 0, 0, if n % 31 >= 15 { 255 } else { 0 }])
            .collect();
        child.stdin.take().unwrap().write_all(&pixels).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        path
    }

    fn ffmpeg(args: &[String]) -> Vec<u8> {
        let o = super::super::media_command("ffmpeg")
            .args(["-v", "error"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{args:?}\n{}",
            String::from_utf8_lossy(&o.stderr)
        );
        o.stdout
    }

    fn first_plane(path: &Path, filter: &str, vp9: bool) -> Vec<u8> {
        let mut a = vec![];
        if vp9 {
            add(&mut a, &["-c:v", "libvpx-vp9"]);
        }
        add(
            &mut a,
            &[
                "-i",
                path.to_str().unwrap(),
                "-an",
                "-vf",
                filter,
                "-frames:v",
                "1",
                "-c:v",
                "rawvideo",
                "-threads",
                "1",
                "-f",
                "rawvideo",
                "-",
            ],
        );
        ffmpeg(&a)
    }

    fn stamps(path: &Path) -> Vec<String> {
        let o = super::super::media_command("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "frame=best_effort_timestamp_time",
                "-of",
                "csv=p=0",
            ])
            .arg(path)
            .output()
            .unwrap();
        assert!(o.status.success());
        String::from_utf8(o.stdout)
            .unwrap()
            .lines()
            .filter_map(|l| {
                let t = l.split(',').next()?;
                t.parse::<f64>().ok().map(|v| format!("{v:.3}"))
            })
            .collect()
    }

    #[test]
    fn ffmpeg_alpha_matrix_roundtrips_pixels_audio_timestamps_and_presets() {
        let dir = Scratch::new(&std::env::temp_dir(), "alpha-test").unwrap();
        let input = fixture(&dir.0);
        let src = source(input.to_str().unwrap()).unwrap();
        assert!(src.alpha);
        assert_eq!((src.width, src.height), (31, 23));
        let default = DECOMPOSE[0];
        let split = Decompose::default();
        let (rgb, mask) = (dir.0.join("split_rgb.mp4"), dir.0.join("split_alpha.mp4"));
        let mut args = base_args(
            input.to_str().unwrap(),
            &decompose_filter(&split, default, default),
            false,
        );
        for (p, label, keep, range) in [(&rgb, "[rgb]", true, "tv"), (&mask, "[mask]", false, "pc")]
        {
            args.extend(opaque_output(default, None, label, range, &src.audio, keep));
            args.push(p.to_str().unwrap().into());
        }
        ffmpeg(&args);
        assert_eq!(source(rgb.to_str().unwrap()).unwrap().audio, ["aac"]);
        assert!(source(mask.to_str().unwrap()).unwrap().audio.is_empty());
        assert!(!source(rgb.to_str().unwrap()).unwrap().alpha);
        assert_eq!(stamps(&input), ["0.000", "0.100", "0.300"]);
        assert_eq!(stamps(&rgb), stamps(&input));
        assert_eq!(stamps(&mask), stamps(&input));
        let m = first_plane(&mask, "extractplanes=y", false);
        assert!(
            m[5 * 32 + 5] <= 3 && m[5 * 32 + 22] >= 252 && m[23 * 32 + 22] <= 3,
            "full range samples: {:?}",
            [m[5 * 32 + 5], m[5 * 32 + 22], m[23 * 32 + 22]]
        );
        let mask_probe =
            super::super::get_video_info_blocking(mask.to_str().unwrap().into()).unwrap();
        assert_eq!(mask_probe["streams"][0]["color_range"], "pc");

        for (i, layout) in [
            Layout::RgbTop,
            Layout::AlphaTop,
            Layout::RgbLeft,
            Layout::AlphaLeft,
        ]
        .into_iter()
        .enumerate()
        {
            let pack = dir.0.join(format!("packed-{i}.mp4"));
            let o = Decompose {
                mode: Mode::Stack,
                layout: Some(layout),
                range: if i % 2 == 0 { Range::Tv } else { Range::Pc },
                ..Default::default()
            };
            let mut args = base_args(
                input.to_str().unwrap(),
                &decompose_filter(&o, default, default),
                false,
            );
            args.extend(opaque_output(
                default,
                None,
                "[out]",
                o.range.value(),
                &src.audio,
                true,
            ));
            args.push(pack.to_str().unwrap().into());
            ffmpeg(&args);
            let packed = source(pack.to_str().unwrap()).unwrap();
            assert_eq!(
                (packed.width, packed.height),
                if layout.vertical() {
                    (32, 48)
                } else {
                    (64, 24)
                }
            );
            assert_eq!(stamps(&pack), stamps(&input));
            let row = first_plane(&pack, "extractplanes=y", false);
            let (x, y) = if layout.alpha_first() {
                (0, 0)
            } else if layout.vertical() {
                (0, 24)
            } else {
                (32, 0)
            };
            let k = (y + 5) * (packed.width as usize) + x;
            let bounds = if i % 2 == 0 {
                (16i32, 235i32)
            } else {
                (0, 255)
            };
            assert!(
                (row[k + 5] as i32 - bounds.0).abs() <= 3
                    && (row[k + 22] as i32 - bounds.1).abs() <= 3,
                "{i} {:?} {bounds:?}",
                [row[k + 5], row[k + 22]]
            );
            for f in COMPOSE {
                let output = dir.0.join(format!("round-{i}-{}.{}", f.id, f.container));
                let mut a = base_args(
                    pack.to_str().unwrap(),
                    &compose_filter(packed.width, packed.height, layout).unwrap(),
                    false,
                );
                add(&mut a, &["-map", "[out]"]);
                video(&mut a, *f, None);
                audio(&mut a, *f, None, &packed.audio, true);
                a.push(output.to_str().unwrap().into());
                ffmpeg(&a);
                let out = source(output.to_str().unwrap()).unwrap();
                assert!(out.alpha, "{}", f.id);
                let pixels = first_plane(&output, "format=rgba,alphaextract", out.vp9_alpha);
                assert!(
                    pixels[5 * 32 + 5] <= 6 && pixels[5 * 32 + 22] >= 249,
                    "{} layout {i}: {:?}",
                    f.id,
                    [pixels[5 * 32 + 5], pixels[5 * 32 + 22]]
                );
            }
        }

        for f in DECOMPOSE {
            let preset = Preset {
                video_codec: f.video_codec.into(),
                video_profile: f.profile.into(),
                container: f.container.into(),
                crf: Some(22),
                ..Default::default()
            };
            let chosen = encoding(false, None, Some(&preset)).unwrap();
            assert_eq!(chosen.id, f.id);
            let o = Decompose {
                mode: Mode::Stack,
                background: Background::White,
                range: if f.supports_full_range() {
                    Range::Pc
                } else {
                    Range::Tv
                },
                ..Default::default()
            };
            let path = dir.0.join(format!("preset-{}.{}", f.id, f.container));
            let mut a = base_args(
                input.to_str().unwrap(),
                &decompose_filter(&o, chosen, chosen),
                false,
            );
            a.extend(opaque_output(
                chosen,
                Some(&preset),
                "[out]",
                o.range.value(),
                &src.audio,
                false,
            ));
            a.push(path.to_str().unwrap().into());
            ffmpeg(&a);
            let info =
                super::super::get_video_info_blocking(path.to_str().unwrap().into()).unwrap();
            let pixel_format = info["streams"][0]["pix_fmt"].as_str().unwrap_or("");
            // FFprobe describes full-range 4:2:0 as yuvj420p for some decoders.
            let normalized = if o.range.value() == "pc" && pixel_format == "yuvj420p" {
                "yuv420p"
            } else {
                pixel_format
            };
            assert_eq!(normalized, chosen.pixel_format, "{}", f.id);
            assert_eq!(info["streams"][0]["color_space"], "bt709");
            assert_eq!(
                info["streams"][0]["color_range"],
                o.range.value(),
                "{}",
                f.id
            );
            assert!(source(path.to_str().unwrap()).unwrap().audio.is_empty());
        }
    }

    #[test]
    fn split_prores_rgb_baselines_and_independent_audio_and_mask_codec() {
        let dir = Scratch::new(&std::env::temp_dir(), "alpha-split-test").unwrap();
        let input = fixture(&dir.0);
        let source_path = input.to_str().unwrap();
        let src = source(source_path).unwrap();
        let rgb_format = DECOMPOSE[2];
        let mask_format = DECOMPOSE[0];
        let pcm_opts = opaque_output(mask_format, None, "[mask]", "pc", &src.audio, true);
        assert!(pcm_opts
            .windows(4)
            .any(|p| p == ["-c:a", "aac", "-b:a", "256k"]));
        let output = OutputOptions {
            mode: "rename".into(),
            name_template: "custom.mov".into(),
            subdirectory: String::new(),
            directory: String::new(),
            preset_name: String::new(),
            resolution: String::new(),
            fps_label: String::new(),
            codec_label: String::new(),
            bitrate_label: String::new(),
            unique_name: false,
        };
        let rgb = destination(source_path, Some(&output), "_rgb", rgb_format).unwrap();
        let mask = destination(source_path, Some(&output), "_alpha", mask_format).unwrap();
        assert_eq!(rgb.file_name().unwrap(), "custom_rgb.mov");
        assert_eq!(mask.file_name().unwrap(), "custom_alpha.mp4");
        let options = Decompose {
            background: Background::White,
            ..Default::default()
        };
        let mut a = base_args(
            source_path,
            &decompose_filter(&options, rgb_format, mask_format),
            false,
        );
        a.extend(opaque_output(
            rgb_format, None, "[rgb]", "tv", &src.audio, true,
        ));
        a.push(rgb.to_str().unwrap().into());
        a.extend(pcm_opts);
        a.push(mask.to_str().unwrap().into());
        ffmpeg(&a);
        let info = super::super::get_video_info_blocking(rgb.to_str().unwrap().into()).unwrap();
        assert_eq!(info["streams"][0]["pix_fmt"], "yuv422p10le");
        assert_eq!(info["streams"][0]["profile"], "HQ");
        assert_eq!(source(rgb.to_str().unwrap()).unwrap().audio, ["pcm_s16le"]);
        assert_eq!(source(mask.to_str().unwrap()).unwrap().audio, ["aac"]);
        let pixels = first_plane(&rgb, "format=rgb24", false);
        assert!(pixels[0..3].iter().all(|c| *c >= 246));

        let options = Decompose {
            background: Background::Original,
            ..Default::default()
        };
        let a = base_args(
            source_path,
            &decompose_filter(&options, mask_format, mask_format),
            false,
        );
        assert!(!a.join(" ").contains("overlay"));
    }

    #[test]
    fn preset_cli_options_reject_malformed_or_flag_like_values() {
        let mut safe_args = Vec::new();
        let valid = Preset {
            speed_preset: "slow".into(),
            tune: "film".into(),
            video_level: "4.1".into(),
            ..Default::default()
        };
        video(&mut safe_args, DECOMPOSE[0], Some(&valid));
        assert!(safe_args.windows(2).any(|w| w == ["-preset", "slow"]));
        assert!(safe_args.windows(2).any(|w| w == ["-tune", "film"]));
        assert!(safe_args.windows(2).any(|w| w == ["-level:v", "4.1"]));

        let mut bad_args = Vec::new();
        let invalid = Preset {
            speed_preset: "-i".into(),
            tune: "-filter_complex".into(),
            video_level: "-y".into(),
            ..Default::default()
        };
        video(&mut bad_args, DECOMPOSE[0], Some(&invalid));
        assert!(!bad_args.iter().any(|a| a == "-preset" || a == "-tune" || a == "-level:v"));
    }
}
