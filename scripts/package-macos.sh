#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 KHWLGH
# SPDX-License-Identifier: GPL-3.0-only
set -euo pipefail

binary=$1
stage=$2
version=$3
platform=$4
case "$platform" in
  macos-x64) arch=x86_64 ;;
  macos-arm64) arch=arm64 ;;
  *) exit 1 ;;
esac

folder="$stage/image"
bundle="$folder/laPower.app"
contents="$bundle/Contents"
exe="$contents/MacOS/lapower"
image="$stage/laPower_${version}_$platform.dmg"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m755 "$binary" "$exe"
install -m644 app/icons/icon.icns LICENSE LICENSE.LGPL-3.0 COPYRIGHT "$contents/Resources/"
cat > "$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>laPower</string>
  <key>CFBundleDisplayName</key><string>laPower</string>
  <key>CFBundleExecutable</key><string>lapower</string>
  <key>CFBundleIdentifier</key><string>io.github.khwlgh.lapower</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>icon.icns</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>Copyright (C) 2026 KHWLGH</string>
</dict>
</plist>
EOF
plutil -lint "$contents/Info.plist"
test "$(lipo -archs "$exe")" = "$arch"
test "$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$contents/Info.plist")" = '12.0'
xcrun vtool -show-build "$exe" | grep -E 'minos[[:space:]]+12\.0([[:space:]]|$)'
codesign --force --sign - "$bundle"
codesign --verify --deep --strict "$bundle"
codesign -dvv "$bundle" 2>&1 | grep -F 'Signature=adhoc'
ln -s /Applications "$folder/Applications"
hdiutil create -volname laPower -srcfolder "$folder" -format UDZO "$image"
hdiutil verify "$image"
