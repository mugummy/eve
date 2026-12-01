#!/bin/sh
# 실행 파일 하나로 크롬 엔진이 든 .app을 만든다 (Eve.app과 측정 도구 probe.app이 같이 쓴다).
# 사용: CEF_PATH=<CEF 폴더> packaging/macos/bundle.sh <실행 파일> <만들 .app 경로> <버전> [Info.plist 틀]
# - Contents/Frameworks에 CEF 프레임워크, 도우미 앱 5종("<이름> Helper", "(GPU)" 등: 같은 실행 파일, CEF 이름 규칙)
set -eu
EXE="$1"; APP="$2"; VERSION="$3"; PLIST="${4:-}"
CEF="${CEF_PATH:?CEF_PATH(tools/cef/fetch.sh가 알려 준 폴더)가 필요합니다}"
NAME="$(basename "$EXE")"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$APP/Contents/Frameworks"
cp "$EXE" "$APP/Contents/MacOS/$NAME"
if [ -n "$PLIST" ]; then
  sed "s/@VERSION@/$VERSION/g" "$PLIST" > "$APP/Contents/Info.plist"
else
  cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>$NAME</string>
  <key>CFBundleIdentifier</key><string>io.github.mugummy.eve.$NAME</string>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>NSAppSleepDisabled</key><true/>
</dict>
</plist>
PLIST
fi
cp -R "$CEF/Chromium Embedded Framework.framework" "$APP/Contents/Frameworks/"
for kind in "" " (GPU)" " (Renderer)" " (Plugin)" " (Alerts)"; do
  helper="$NAME Helper$kind"
  id=$(echo "helper$kind" | tr -cd 'a-zA-Z' | tr 'A-Z' 'a-z')
  dir="$APP/Contents/Frameworks/$helper.app/Contents"
  mkdir -p "$dir/MacOS"
  cp "$EXE" "$dir/MacOS/$helper"
  cat > "$dir/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>$helper</string>
  <key>CFBundleIdentifier</key><string>io.github.mugummy.eve.$NAME.$id</string>
  <key>CFBundleName</key><string>$helper</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>LSUIElement</key><string>1</string>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST
done
codesign --force --deep --sign - "$APP"
