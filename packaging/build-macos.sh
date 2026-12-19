#!/bin/bash
# 打包 macOS 通用版（Intel + Apple Silicon）HomeDrop.app 與 zip
set -euo pipefail
cd "$(dirname "$0")/.."
VER=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
rustup target add x86_64-apple-darwin aarch64-apple-darwin >/dev/null
cargo build --release --target x86_64-apple-darwin
cargo build --release --target aarch64-apple-darwin

APP=dist/HomeDrop.app
rm -rf "$APP" dist/HomeDrop*-macOS.zip && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/homedrop" \
  target/x86_64-apple-darwin/release/homedrop target/aarch64-apple-darwin/release/homedrop
cp assets/HomeDrop.icns "$APP/Contents/Resources/"
# 自用版：指定 HOMEDROP_LICENSE_FILE 時把授權檔包進 App，打開就自動啟用 Pro（不要拿去公開發佈）
if [ -n "${HOMEDROP_LICENSE_FILE:-}" ]; then
  cp "$HOMEDROP_LICENSE_FILE" "$APP/Contents/Resources/homedrop-license.txt"
  echo "已包入自用授權檔"
fi
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>HomeDrop</string>
  <key>CFBundleDisplayName</key><string>HomeDrop</string>
  <key>CFBundleIdentifier</key><string>com.homedrop.server</string>
  <key>CFBundleVersion</key><string>$VER</string>
  <key>CFBundleShortVersionString</key><string>$VER</string>
  <key>CFBundleExecutable</key><string>homedrop</string>
  <key>CFBundleIconFile</key><string>HomeDrop</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHumanReadableCopyright</key><string>© matt</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <!-- 不出現在 Dock；再點一次 App 會打開控制頁 -->
  <key>LSUIElement</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>HomeDrop 需要區域網路權限，讓手機和其他電腦能連進來。</string>
  <key>NSBonjourServices</key><array><string>_http._tcp</string><string>_webdav._tcp</string></array>
</dict>
</plist>
PLIST
# 未簽章的 App 用 ad-hoc 簽章，避免 Apple Silicon 拒絕執行
codesign --force --deep --sign - "$APP" 2>/dev/null || true
(cd dist && ditto -c -k --keepParent HomeDrop.app "HomeDrop-macOS.zip")
echo "完成：dist/HomeDrop.app、dist/HomeDrop-macOS.zip（v${VER}）"
du -sh "$APP"
