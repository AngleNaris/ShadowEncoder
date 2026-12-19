use crate::media_command;
use std::process::Stdio;
use std::io::Write;

pub(super) fn set_dock_icon() -> Result<(), std::io::Error> {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    let main_thread = MainThreadMarker::new()
        .ok_or_else(|| std::io::Error::other("Dock icon must be set on the main thread"))?;
    let data = NSData::with_bytes(include_bytes!("../icons/icon.icns"));
    let icon = NSImage::initWithData(NSImage::alloc(), &data)
        .ok_or_else(|| std::io::Error::other("Invalid macOS Dock icon"))?;
    // Assign the raw bitmap instead of asking Icon Services for the themed bundle icon.
    // SAFETY: Called on AppKit's main thread with a valid retained NSImage.
    unsafe { NSApplication::sharedApplication(main_thread).setApplicationIconImage(Some(&icon)) };
    Ok(())
}

fn sample_mp4(encoder: &str) -> Option<Vec<u8>> {
    let mut command = media_command("ffmpeg");
    command.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-f", "lavfi",
        "-i", "color=c=black:s=128x128:r=24:d=0.25", "-an", "-pix_fmt", "yuv420p",
        "-c:v", encoder]);
    if encoder.ends_with("_videotoolbox") {
        command.args(["-allow_sw", "0"]);
    }
    let output = command.args(["-movflags", "frag_keyframe+empty_moov", "-f", "mp4", "pipe:1"])
        .output().ok()?;
    (output.status.success() && !output.stdout.is_empty()).then_some(output.stdout)
}

pub(super) fn hardware_encoder(software: &str) -> Option<&'static str> {
    let hardware = match software {
        "libx264" => "h264_videotoolbox",
        "libx265" => "hevc_videotoolbox",
        _ => return None,
    };
    sample_mp4(hardware).map(|_| hardware)
}

fn probe_sample(bytes: &[u8]) -> std::io::Result<bool> {
    let mut probe = media_command("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries",
            "stream=codec_name,width,height", "-of", "json", "pipe:0"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let written = probe.stdin.take().expect("piped stdin").write_all(bytes);
    let result = probe.wait_with_output()?;
    written?;
    let json: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap_or_default();
    let stream = &json["streams"][0];
    Ok(result.status.success() && stream["codec_name"] == "h264"
        && stream["width"] == 128 && stream["height"] == 128)
}

pub(super) fn self_test(version: &str) -> i32 {
    let encoded = sample_mp4("libx264");
    let inspected = encoded.as_deref().is_some_and(|bytes| probe_sample(bytes).unwrap_or(false));
    let protocol = cfg!(feature = "custom-protocol");
    let ok = protocol && inspected;
    println!("{}", serde_json::json!({
        "schemaVersion": 1, "productId": "shadowencoder", "version": version, "ok": ok,
        "checks": [
            {"id": "custom-protocol", "ok": protocol},
            {"id": "ffmpeg", "ok": encoded.is_some()},
            {"id": "ffprobe", "ok": inspected}
        ],
        "videoToolbox": {
            "h264": hardware_encoder("libx264").is_some(),
            "hevc": hardware_encoder("libx265").is_some()
        }
    }));
    if ok { 0 } else { 1 }
}
