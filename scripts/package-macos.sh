#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/.."

if [[ "$(uname -s)" != Darwin ]]; then
    echo "请在目标架构的 Mac 上执行此脚本。" >&2
    exit 1
fi

mpv_lib_dir="$(brew --prefix mpv)/lib"
brew_lib_dir="$(brew --prefix)/lib"
export MACOSX_DEPLOYMENT_TARGET=13.0
cargo build --locked --release --target-dir target

app="target/Solo Player.app"
contents="$app/Contents"
frameworks="$contents/Frameworks"
mkdir -p "$contents/MacOS" "$contents/Resources" "$frameworks"
install -m 755 target/release/solo-player "$contents/MacOS/solo-player"
install -m 644 assets/solo-player.icns "$contents/Resources/solo-player.icns"
install -m 755 "$mpv_lib_dir/libmpv.2.dylib" "$frameworks/libmpv.2.dylib"

dylibbundler -b -of -ns -x "$frameworks/libmpv.2.dylib" \
    -s "$mpv_lib_dir" -s "$brew_lib_dir" -d "$frameworks" \
    -p '@executable_path/../Frameworks/'

cat > "$contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "https://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>solo-player</string>
    <key>CFBundleIdentifier</key><string>app.soloplayer.desktop</string>
    <key>CFBundleName</key><string>Solo Player</string>
    <key>CFBundleDisplayName</key><string>Solo Player</string>
    <key>CFBundleIconFile</key><string>solo-player.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>0.1.0</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Audio or Video</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>mp4</string><string>m4v</string><string>mkv</string>
                <string>mov</string><string>webm</string><string>avi</string>
                <string>mp3</string><string>m4a</string><string>aac</string>
                <string>flac</string><string>wav</string><string>ogg</string><string>opus</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>Photo</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>jpg</string><string>jpeg</string><string>png</string>
                <string>webp</string><string>bmp</string><string>tif</string><string>tiff</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
PLIST

plutil -lint "$contents/Info.plist"
for dylib in "$frameworks"/*.dylib; do
    codesign --force --sign - "$dylib"
done
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
printf '%s\n' "$app"
