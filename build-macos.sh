#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

# Xcode includes both SDK targets. CI can build arm64 on an Intel host.
[[ "$(uname -s)" == Darwin ]] || { echo "Requires macOS" >&2; exit 1; }
cpu=${1:-$(uname -m)}
case "$cpu" in
  arm64)
    target=aarch64-apple-darwin
    arch=arm64
    frp_arch=arm64
    sha=05b04f1b23ada78c1bd683f510914e4631e8726a3c069a2ab0327600b0aea6cc
    ;;
  x86_64)
    target=x86_64-apple-darwin
    arch=x64
    frp_arch=amd64
    sha=01fd607f73775a79dc7dd4288413b5e0f8efcf790182f05b6ea979e7d88ae039
    ;;
  *) echo "Requires an Intel or Apple Silicon Mac" >&2; exit 1 ;;
esac

mkdir -p .build dist
work=$(mktemp -d .build/client-macos.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
version=$(cargo metadata --manifest-path YiSuFrp/Cargo.toml --locked --no-deps --format-version 1 | jq -r '.packages[0].version')
archive="frp_0.72.1_darwin_$frp_arch"
curl -fLsS --retry 3 -o "$work/frp.tar.gz" \
  "https://github.com/fatedier/frp/releases/download/v0.72.1/$archive.tar.gz"
echo "$sha  $work/frp.tar.gz" | shasum -a 256 -c -
tar -xzf "$work/frp.tar.gz" -C "$work" "$archive/frpc" "$archive/LICENSE"

cargo build --manifest-path YiSuFrp/Cargo.toml --target-dir YiSuFrp/target --target "$target" --release --locked
app="$work/YiSuFrp.app"
bin="$app/Contents/MacOS"
res="$app/Contents/Resources"
tui="$work/YiSuFrp-TUI"
mkdir -p "$bin" "$res" "$tui" "$work/YiSuFrp.iconset"
install -m755 "YiSuFrp/target/$target/release/yisufrp" "$bin/YiSuFrp"
install -m755 "YiSuFrp/target/$target/release/yisufrp-tui" "$tui/yisufrp-tui"
install -m755 "$work/$archive/frpc" "$bin/frpc"
install -m644 "$work/$archive/LICENSE" "$res/frp-LICENSE"
cp "$res/frp-LICENSE" "$tui/"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" YiSuFrp/assets/icon.png --out "$work/YiSuFrp.iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" YiSuFrp/assets/icon.png --out "$work/YiSuFrp.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns -o "$res/YiSuFrp.icns" "$work/YiSuFrp.iconset"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.github.TouMingQAQ.YiSuFrp</string>
  <key>CFBundleExecutable</key><string>YiSuFrp</string>
  <key>CFBundleName</key><string>YiSuFrp</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>YiSuFrp.icns</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>用于连接指定服务器和共享已授权的本地映射。</string>
</dict></plist>
EOF
plutil -lint "$app/Contents/Info.plist"
for exe in "$bin/frpc" "$bin/YiSuFrp" "$tui/yisufrp-tui"; do
  lipo "$exe" -verify_arch "$cpu"
  codesign --force --sign - "$exe"
done
cp "$bin/frpc" "$tui/"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
if [[ "$cpu" == "$(uname -m)" ]]; then
  "$tui/yisufrp-tui" --version
  "$bin/frpc" --version
fi
ditto -c -k --keepParent "$app" "dist/YiSuFrp-macos-$arch.zip"
ditto -c -k --keepParent "$tui" "dist/YiSuFrp-TUI-macos-$arch.zip"
