#!/usr/bin/env bash
# 크롬 엔진(CEF) 배포판을 받아 확인하고 풀어서, cef 크레이트가 쓸 CEF_PATH를 알려 준다.
#
#   bash tools/cef/fetch.sh <linux64|windows64|macosarm64> <받을 폴더>
#   → 마지막 줄: CEF_PATH=<폴더>/cef-<버전>-<플랫폼>
#
# 기본은 이 저장소의 코덱 포함 빌드(릴리스 cef-<버전>-codecs, .github/workflows/cef-codecs.yml)를 SHA-256으로 확인한다.
# 환경 변수
#   EVE_CEF_OFFICIAL=1  공식 배포판(코덱 없음, cef-builds.spotifycdn.com, SHA-1 확인). 코덱 빌드가 아직 없을 때
#   EVE_CEF_URL         받을 주소(폴더)를 바꾼다 (시험용)
#   EVE_CEF_VERSION     CEF 버전 (기본: cef 크레이트 158에 맞춘 값)
set -euo pipefail

PLATFORM="${1:?사용: fetch.sh <linux64|windows64|macosarm64> <받을 폴더>}"
DEST="${2:?사용: fetch.sh <플랫폼> <받을 폴더>}"
V="${EVE_CEF_VERSION:-158.0.6+g23f1736+chromium-158.0.8127.89}"
SHORT="${V%%+*}"
NAME="cef_binary_${V}_${PLATFORM}_minimal"
OUT="$DEST/cef-${SHORT}-${PLATFORM}"
OFFICIAL="${EVE_CEF_OFFICIAL:-0}"
if [[ "$OFFICIAL" == 1 ]]; then
  BASE="${EVE_CEF_URL:-https://cef-builds.spotifycdn.com}"
else
  BASE="${EVE_CEF_URL:-https://github.com/mugummy/eve/releases/download/cef-${SHORT}-codecs}"
fi

case "$PLATFORM" in linux64 | windows64 | macosarm64 | macosx64) ;; *) echo "모르는 플랫폼: $PLATFORM" >&2; exit 2 ;; esac

if [[ -f "$OUT/archive.json" ]] && grep -qF "\"name\": \"$NAME.tar.bz2\"" "$OUT/archive.json"; then
  echo "이미 있음: $OUT"
  echo "CEF_PATH=$OUT"
  exit 0
fi

hash_of() { # 알고리즘(256|1), 파일
  if command -v sha${1}sum > /dev/null; then sha${1}sum "$2" | cut -d' ' -f1; else shasum -a "$1" "$2" | cut -d' ' -f1; fi
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
echo "받는 중: $BASE/$NAME.tar.bz2"
curl -fsSL --retry 5 --retry-all-errors --retry-delay 5 -o "$tmp/$NAME.tar.bz2" "$BASE/$NAME.tar.bz2"
if [[ "$OFFICIAL" == 1 ]]; then
  want="$(curl -fsSL --retry 5 --retry-all-errors --retry-delay 5 "$BASE/$NAME.tar.bz2.sha1" | tr -d '[:space:]')"
  got="$(hash_of 1 "$tmp/$NAME.tar.bz2")"
  kind=SHA-1
else
  want="$(curl -fsSL --retry 5 --retry-all-errors --retry-delay 5 "$BASE/$NAME.tar.bz2.sha256" | cut -d' ' -f1 | tr -d '[:space:]')"
  got="$(hash_of 256 "$tmp/$NAME.tar.bz2")"
  kind=SHA-256
fi
if [[ -z "$want" || "$want" != "$got" ]]; then
  echo "$kind이 맞지 않습니다: 기대 ${want:-없음}, 실제 $got" >&2
  exit 1
fi
echo "$kind 확인: $got"

mkdir -p "$tmp/x"
tar -C "$tmp/x" -xjf "$tmp/$NAME.tar.bz2"
[[ -d "$tmp/x/$NAME" ]] || { echo "압축 안에 $NAME 폴더가 없습니다" >&2; exit 1; }
# cef-dll-sys는 Release·Resources를 한 폴더에서 찾는다 (export-cef-dir과 같은 배치)
mkdir -p "$tmp/flat"
cp -R "$tmp/x/$NAME/." "$tmp/flat/"
for d in Release Resources; do
  if [[ -d "$tmp/flat/$d" ]]; then
    cp -R "$tmp/flat/$d/." "$tmp/flat/"
    rm -rf "${tmp:?}/flat/$d"
  fi
done
printf '{\n  "type": "minimal",\n  "name": "%s",\n  "sha1": ""\n}\n' "$NAME.tar.bz2" > "$tmp/flat/archive.json"
rm -rf "$OUT"
mkdir -p "$DEST"
mv "$tmp/flat" "$OUT"
echo "CEF_PATH=$OUT"
