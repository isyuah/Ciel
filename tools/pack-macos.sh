#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
if [[ $(uname -s) != Darwin || $(uname -m) != arm64 ]]; then
    echo '请在 Apple 芯片的 Mac 上构建 DMG' >&2
    exit 1
fi
export MACOSX_DEPLOYMENT_TARGET=13.0
metadata=$(cargo +nightly metadata --locked --no-deps --format-version 1)
version=$(jq -er '.packages[] | select(.name == "ciel") | .version' <<<"$metadata")
target=$(jq -er '.target_directory' <<<"$metadata")
if [[ $version == *+* || ( ${GITHUB_REF_TYPE:-} == tag && $GITHUB_REF_NAME != "v$version" ) ]]; then
    echo "版本号与发布标签不匹配或包含构建元数据，预期 v$version" >&2
    exit 1
fi
cargo +nightly build --release --locked --bin ciel
out="${1:-$target/distribution}"
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
app="$work/image/Ciel.app"
contents="$app/Contents"
icons="$work/Ciel.iconset"
mkdir -p "$contents/MacOS" "$contents/Resources" "$icons"
install -m755 "$target/release/ciel" "$contents/MacOS/ciel"
lipo "$contents/MacOS/ciel" -verify_arch arm64
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" assets/ciel.png --out "$icons/icon_${size}x$size.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" assets/ciel.png --out "$icons/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$contents/Resources/Ciel.icns"
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Ciel</string>
    <key>CFBundleDisplayName</key><string>Ciel</string>
    <key>CFBundleExecutable</key><string>ciel</string>
    <key>CFBundleIdentifier</key><string>dev.ciel.Ciel</string>
    <key>CFBundleIconFile</key><string>Ciel.icns</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${version%%-*}</string>
    <key>CFBundleVersion</key><string>${version%%-*}</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$contents/Info.plist"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict --verbose "$app"
if [[ -n ${2:-} ]]; then
    # Keep the signed bundle available for visual review if DMG validation fails.
    ditto "$app" "$2"
fi
ln -s /Applications "$work/image/Applications"
hdiutil create -volname Ciel -srcfolder "$work/image" -format UDZO "$work/Ciel.dmg"
bash tools/macos/disk-image.sh verify "$work/Ciel.dmg"
mv "$work/Ciel.dmg" "$out/Ciel-macos-arm64.dmg"
