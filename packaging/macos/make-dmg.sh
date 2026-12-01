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
mkdir -p "$WORK" "$ROOT/dist"
sh "$ROOT/packaging/macos/bundle.sh" "$ROOT/target/release/eve" "$APP" "$VERSION" "$ROOT/packaging/macos/Info.plist"
cp "$ROOT/assets/icon/eve.icns" "$APP/Contents/Resources/eve.icns"
codesign --force --deep --sign - "$APP"
ln -s /Applications "$WORK/Applications"
cp "$ROOT/LICENSE" "$WORK/LICENSE.txt"
# hdiutil이 크기를 작게 잡아 "No space left on device"로 실패하는 일이 있어 크기를 넉넉히 정해 준다
SIZE_MB=$(( $(du -sm "$WORK" | cut -f1) * 12 / 10 + 50 ))
hdiutil create -volname "Eve $VERSION" -srcfolder "$WORK" -fs HFS+ -size "${SIZE_MB}m" -ov -format UDZO \
  "$ROOT/dist/Eve-$VERSION-macos-arm64.dmg"
