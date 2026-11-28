#!/usr/bin/env bash
# Build wellterm.app (and optionally a .dmg) on macOS.
#
# Usage:
#   scripts/bundle-macos.sh              # app for this Mac's architecture
#   scripts/bundle-macos.sh --universal  # one app for Apple Silicon + Intel
#   scripts/bundle-macos.sh --dmg        # also make a disk image
#
# Output: target/bundle/wellterm.app (and target/bundle/wellterm-<version>.dmg)
#
# Environment:
#   BUNDLE_ID      bundle identifier (default: io.github.ozkl.wellterm)
#   SIGN_IDENTITY  codesign identity (default: "-", ad-hoc signing for local use)

set -euo pipefail

universal=0
dmg=0
for arg in "$@"; do
    case "$arg" in
        --universal) universal=1 ;;
        --dmg) dmg=1 ;;
        -h | --help)
            sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "unknown option: $arg" >&2
            exit 2
            ;;
    esac
done

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "This script needs macOS (it uses iconutil, codesign and hdiutil)." >&2
    exit 1
fi

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

name="wellterm"
bundle_id="${BUNDLE_ID:-io.github.ozkl.wellterm}"
sign_identity="${SIGN_IDENTITY:--}"
version="$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -n1)"
out="$root/target/bundle"
app="$out/$name.app"

echo "==> Building $name $version"
if [[ $universal -eq 1 ]]; then
    rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
    cargo build --release --target aarch64-apple-darwin
    cargo build --release --target x86_64-apple-darwin
    binary="$out/$name-universal"
    mkdir -p "$out"
    lipo -create -output "$binary" \
        "target/aarch64-apple-darwin/release/$name" \
        "target/x86_64-apple-darwin/release/$name"
else
    cargo build --release
    binary="target/release/$name"
fi

echo "==> Assembling $app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/$name"
chmod +x "$app/Contents/MacOS/$name"

# Icon: build an .icns from the pre-rendered PNGs in assets/icon/png.
iconset="$(mktemp -d)/$name.iconset"
mkdir -p "$iconset"
png="assets/icon/png/$name"
cp "$png-16.png" "$iconset/icon_16x16.png"
cp "$png-32.png" "$iconset/icon_16x16@2x.png"
cp "$png-32.png" "$iconset/icon_32x32.png"
cp "$png-64.png" "$iconset/icon_32x32@2x.png"
cp "$png-128.png" "$iconset/icon_128x128.png"
cp "$png-256.png" "$iconset/icon_128x128@2x.png"
cp "$png-256.png" "$iconset/icon_256x256.png"
cp "$png-512.png" "$iconset/icon_256x256@2x.png"
cp "$png-512.png" "$iconset/icon_512x512.png"
cp "$png-1024.png" "$iconset/icon_512x512@2x.png"
iconutil --convert icns --output "$app/Contents/Resources/$name.icns" "$iconset"
rm -rf "$(dirname "$iconset")"

cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>$name</string>
    <key>CFBundleExecutable</key>
    <string>$name</string>
    <key>CFBundleIconFile</key>
    <string>$name</string>
    <key>CFBundleIdentifier</key>
    <string>$bundle_id</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>$name</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>MIT License</string>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist" >/dev/null

echo "==> Signing (identity: $sign_identity)"
codesign --force --sign "$sign_identity" --timestamp=none "$app"
codesign --verify "$app"

if [[ $dmg -eq 1 ]]; then
    dmg_path="$out/$name-$version.dmg"
    echo "==> Creating $dmg_path"
    staging="$(mktemp -d)"
    cp -R "$app" "$staging/"
    ln -s /Applications "$staging/Applications"
    rm -f "$dmg_path"
    hdiutil create -volname "$name" -srcfolder "$staging" -ov -format UDZO "$dmg_path" >/dev/null
    rm -rf "$staging"
fi

echo "==> Done: $app"
echo "    Run it:     open \"$app\""
echo "    Install it: cp -R \"$app\" /Applications/"
