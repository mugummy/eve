#!/bin/sh
# Eve.app(크롬 엔진 포함)을 만들고 dmg로 묶는다. 사용: CEF_PATH=<CEF 폴더> packaging/macos/make-dmg.sh <버전>
# 인증서가 없어 임시 서명(ad-hoc)만 한다: 처음 열 때 "확인되지 않은 개발자" 경고가 뜬다 (README 참고)
set -eu
VERSION="$1"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
CEF="${CEF_PATH:?CEF_PATH(tools/cef/fetch.sh가 알려 준 폴더)가 필요합니다}"
WORK="$ROOT/target/package-macos"
APP="$WORK/Eve.app"
rm -rf "$WORK"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$APP/Contents/Frameworks" "$ROOT/dist"
cp "$ROOT/target/release/eve" "$APP/Contents/MacOS/eve"
cp "$ROOT/assets/icon/eve.icns" "$APP/Contents/Resources/eve.icns"
sed "s/@VERSION@/$VERSION/g" "$ROOT/packaging/macos/Info.plist" > "$APP/Contents/Info.plist"
cp -R "$CEF/Chromium Embedded Framework.framework" "$APP/Contents/Frameworks/"
# CEF 도우미 앱: 렌더러·GPU 등 하위 프로세스. 같은 실행 파일을 쓰고(subprocess_dispatch가 가른다) 이름만 CEF 규칙대로
for kind in "" " (GPU)" " (Renderer)" " (Plugin)" " (Alerts)"; do
  name="eve Helper$kind"
  id=$(echo "helper$kind" | tr -cd 'a-zA-Z' | tr 'A-Z' 'a-z')
  dir="$APP/Contents/Frameworks/$name.app/Contents"
  mkdir -p "$dir/MacOS"
  cp "$ROOT/target/release/eve" "$dir/MacOS/$name"
  cat > "$dir/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>$name</string>
  <key>CFBundleIdentifier</key><string>io.github.mugummy.eve.$id</string>
  <key>CFBundleName</key><string>$name</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>LSUIElement</key><string>1</string>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST
done
codesign --force --deep --sign - "$APP"
ln -s /Applications "$WORK/Applications"
cp "$ROOT/LICENSE" "$WORK/LICENSE.txt"
# hdiutil이 크기를 작게 잡아 "No space left on device"로 실패하는 일이 있어 크기를 넉넉히 정해 준다
SIZE_MB=$(( $(du -sm "$WORK" | cut -f1) * 12 / 10 + 50 ))
hdiutil create -volname "Eve $VERSION" -srcfolder "$WORK" -fs HFS+ -size "${SIZE_MB}m" -ov -format UDZO \
  "$ROOT/dist/Eve-$VERSION-macos-arm64.dmg"
