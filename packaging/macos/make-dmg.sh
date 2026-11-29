#!/bin/sh
# Eve.app을 만들고 dmg로 묶는다. 사용: packaging/macos/make-dmg.sh <버전>
# 인증서가 없어 임시 서명(ad-hoc)만 한다: 처음 열 때 "확인되지 않은 개발자" 경고가 뜬다 (README 참고)
set -eu
VERSION="$1"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
WORK="$ROOT/target/package-macos"
APP="$WORK/Eve.app"
rm -rf "$WORK"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$ROOT/dist"
cp "$ROOT/target/release/eve" "$APP/Contents/MacOS/eve"
cp "$ROOT/assets/icon/eve.icns" "$APP/Contents/Resources/eve.icns"
sed "s/@VERSION@/$VERSION/g" "$ROOT/packaging/macos/Info.plist" > "$APP/Contents/Info.plist"
codesign --force --deep --sign - "$APP"
ln -s /Applications "$WORK/Applications"
cp "$ROOT/LICENSE" "$WORK/LICENSE.txt"
hdiutil create -volname "Eve $VERSION" -srcfolder "$WORK" -ov -format UDZO "$ROOT/dist/Eve-$VERSION-macos-arm64.dmg"
