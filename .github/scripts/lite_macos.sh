#!/bin/bash
set -euo pipefail
: "${LITE_VERSION:?missing package version}"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
root="$stage/volume"
bundle="$root/ClipboardX.app"
contents="$bundle/Contents"
iconset="$stage/ClipboardX.iconset"
binary="$contents/MacOS/ClipboardX"
mkdir -p dist "$contents/MacOS" "$contents/Resources" "$iconset"

for size in 16 32 128 256 512; do
  for scale in 1 2; do
    suffix=""
    if [[ $scale == 2 ]]; then suffix="@2x"; fi
    pixels=$((size * scale))
    sips -z "$pixels" "$pixels" assets/brand/app_icon_macos_1024.png \
      --out "$iconset/icon_${size}x${size}${suffix}.png"
  done
done
iconutil -c icns "$iconset" -o "$contents/Resources/AppIcon.icns"
install -m 755 target/release/clipboardx "$binary"
test "$(lipo -archs "$binary")" = arm64
python3 - "$contents/Info.plist" "$LITE_VERSION" <<'PY'
import plistlib
import sys

with open(sys.argv[1], "xb") as output:
    plistlib.dump({
        "CFBundleName": "ClipboardX",
        "CFBundleDisplayName": "ClipboardX",
        "CFBundleIdentifier": "dev.clipboardx.app",
        "CFBundleVersion": sys.argv[2],
        "CFBundleShortVersionString": sys.argv[2],
        "CFBundleExecutable": "ClipboardX",
        "CFBundleIconFile": "AppIcon",
        "CFBundlePackageType": "APPL",
        "LSUIElement": True,
        "LSMinimumSystemVersion": "13.0",
        "NSHighResolutionCapable": True,
        "NSAutoFillRequiresTextContentTypeForOneTimeCodeOnMac": True,
    }, output)
PY
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$binary"
codesign --force --sign - "$bundle"
codesign --verify --deep --strict "$bundle"
zip=dist/clipboardx-macos-aarch64.zip
ditto -c -k --norsrc --keepParent "$bundle" "$zip"
python3 -B .github/scripts/verify_desktop_zip.py "$zip" "$binary" "v$LITE_VERSION"
ditto -x -k "$zip" "$stage/check"
codesign --verify --deep --strict "$stage/check/ClipboardX.app"
diff -qr "$bundle" "$stage/check/ClipboardX.app"
ln -s /Applications "$root/Applications"
dmg=dist/clipboardx-macos-aarch64.dmg
hdiutil create -volname "ClipboardX Lite" -srcfolder "$root" -format UDZO "$dmg"
hdiutil verify "$dmg"
