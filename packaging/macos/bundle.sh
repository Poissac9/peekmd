#!/bin/bash
# Build PeekMD.app (universal: Apple Silicon + Intel) and package it as
# dist/PeekMD-macos.zip (used by auto-update) and dist/PeekMD.dmg.
# Needs Xcode (GPUI compiles its Metal shaders with `xcrun metal`) and rustup.
#   packaging/macos/bundle.sh            release build, both architectures
#   ARCHS=aarch64 packaging/macos/bundle.sh   one architecture, quicker
set -euo pipefail
cd "$(dirname "$0")/../.."
ARCHS="${ARCHS:-aarch64 x86_64}"
TARGET_DIR="${CARGO_TARGET_DIR:-target}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
export MACOSX_DEPLOYMENT_TARGET=11.0

bins=()
for a in $ARCHS; do
  rustup target add "$a-apple-darwin" >/dev/null
  cargo build --release -p peekmd-app --target "$a-apple-darwin"
  bins+=("$TARGET_DIR/$a-apple-darwin/release/peekmd")
done

APP=dist/PeekMD.app
rm -rf dist && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/peekmd" "${bins[@]}"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"

# icon: assets/peekmd.png → PeekMD.icns
ICONSET=dist/PeekMD.iconset
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/peekmd.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d assets/peekmd.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/PeekMD.icns"
rm -rf "$ICONSET"

# Ad-hoc signature (Apple Silicon refuses to run unsigned code). With a Developer ID set
# MACOS_SIGN_IDENTITY to sign properly; notarization is a separate step.
codesign --force --deep --options runtime --sign "${MACOS_SIGN_IDENTITY:--}" "$APP"
codesign --verify --verbose=2 "$APP"
lipo -info "$APP/Contents/MacOS/peekmd"

ditto -c -k --keepParent "$APP" dist/PeekMD-macos.zip
DMG_SRC=dist/dmg
mkdir -p "$DMG_SRC" && cp -R "$APP" "$DMG_SRC/" && ln -s /Applications "$DMG_SRC/Applications"
hdiutil create -volname PeekMD -srcfolder "$DMG_SRC" -fs HFS+ -format UDZO -ov dist/PeekMD.dmg >/dev/null
rm -rf "$DMG_SRC"
ls -la dist
