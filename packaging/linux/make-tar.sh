#!/bin/sh
# 리눅스용 압축 파일 (크롬 엔진 포함). 사용: CEF_PATH=<CEF 폴더> packaging/linux/make-tar.sh <버전>
set -eu
VERSION="$1"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
CEF="${CEF_PATH:?CEF_PATH(tools/cef/fetch.sh가 알려 준 폴더)가 필요합니다}"
NAME="Eve-$VERSION-linux-x64"
WORK="$ROOT/target/package-linux/$NAME"
rm -rf "$ROOT/target/package-linux"
mkdir -p "$WORK" "$ROOT/dist"
cp "$ROOT/target/release/eve" "$WORK/eve"
# 크롬 엔진 파일 (헤더·빌드 파일은 빼고)
for f in "$CEF"/*; do
  case "$(basename "$f")" in
    include|cmake|libcef_dll|CMakeLists.txt|archive.json|*.a) ;;
    *) cp -R "$f" "$WORK/" ;;
  esac
done
cp "$ROOT/packaging/linux/install-sandbox.sh" "$WORK/install-sandbox.sh"
cp "$ROOT/assets/icon/eve-1024.png" "$WORK/eve.png"
cp "$ROOT/LICENSE" "$ROOT/README.md" "$ROOT/docs/THIRD_PARTY.md" "$WORK/"
tar -C "$ROOT/target/package-linux" -czf "$ROOT/dist/$NAME.tar.gz" "$NAME"
