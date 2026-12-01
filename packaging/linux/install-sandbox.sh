#!/bin/sh
# 크로미움 샌드박스 도우미를 root 소유 setuid로 (사용자 네임스페이스를 쓸 수 없는 배포판용, 한 번만)
# 사용: sudo sh install-sandbox.sh
set -eu
DIR="$(cd "$(dirname "$0")" && pwd)"
chown root:root "$DIR/chrome-sandbox"
chmod 4755 "$DIR/chrome-sandbox"
echo "샌드박스를 설치했습니다: $DIR/chrome-sandbox"
