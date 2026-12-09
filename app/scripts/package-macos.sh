#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -sm)" == "Darwin arm64" ]] || { echo 'Requires native Apple Silicon macOS' >&2; exit 1; }
media_dir="${1:?Pass the directory containing arm64 ffmpeg and ffprobe}"
media_dir="$(cd "$media_dir" && pwd)"
for tool in ffmpeg ffprobe; do
    [[ "$(lipo -archs "$media_dir/$tool")" == arm64 ]]
    if ! otool -L "$media_dir/$tool" | awk '
        NR > 1 && $1 !~ /^\/(System\/Library|usr\/lib)\// { bad=1 }
        END { exit bad }
    '; then
        echo "$tool must not depend on external dylibs for this local bundle" >&2
        exit 1
    fi
    "$media_dir/$tool" -version >/dev/null
done
swift scripts/square-icon.swift src-tauri/icons/icon.png src-tauri/icons/icon.icns
npm run tauri -- build --target aarch64-apple-darwin --bundles app --features custom-protocol
cargo build --locked --release --manifest-path agent-cli/Cargo.toml
app=src-tauri/target/aarch64-apple-darwin/release/bundle/macos/ShadowEncoder.app
mkdir -p "$app/Contents/Resources/media"
for tool in ffmpeg ffprobe; do
    install -m 755 "$media_dir/$tool" "$app/Contents/Resources/media/$tool"
    codesign --force --sign - "$app/Contents/Resources/media/$tool"
done
install -m 755 agent-cli/target/release/shadowencoder-cli "$app/Contents/MacOS/shadowencoder-cli"
codesign --force --sign - "$app/Contents/MacOS/shadowencoder-cli"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
