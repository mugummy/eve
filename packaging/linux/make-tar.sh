#!/bin/sh
# 리눅스용 압축 파일. 사용: packaging/linux/make-tar.sh <버전>
set -eu
VERSION="$1"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
NAME="Eve-$VERSION-linux-x64"
WORK="$ROOT/target/package-linux/$NAME"
rm -rf "$ROOT/target/package-linux"
mkdir -p "$WORK" "$ROOT/dist"
cp "$ROOT/target/release/eve" "$WORK/eve"
cp "$ROOT/assets/icon/eve-1024.png" "$WORK/eve.png"
cp "$ROOT/LICENSE" "$ROOT/README.md" "$ROOT/docs/THIRD_PARTY.md" "$WORK/"
tar -C "$ROOT/target/package-linux" -czf "$ROOT/dist/$NAME.tar.gz" "$NAME"
