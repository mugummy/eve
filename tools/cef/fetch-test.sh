#!/usr/bin/env bash
# tools/cef/fetch.sh 시험: 가짜 배포판을 작은 HTTP 서버로 내놓고, SHA-256이 틀리면 거절하고 맞으면 풀어서 CEF_PATH를 알려 주는지
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
t="$(mktemp -d)"; trap 'kill $srv 2>/dev/null; rm -rf "$t"' EXIT
V="158.0.6+g23f1736+chromium-158.0.8127.89"
name="cef_binary_${V}_linux64_minimal"
mkdir -p "$t/src/$name/Release" "$t/srv"
echo fake > "$t/src/$name/Release/libcef.so"
tar -C "$t/src" -cjf "$t/srv/$name.tar.bz2" "$name"
port=$(python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])')
(cd "$t/srv" && exec python3 -m http.server "$port" --bind 127.0.0.1 >/dev/null 2>&1) & srv=$!
sleep 1
fail=0

echo "0000000000000000000000000000000000000000000000000000000000000000  $name.tar.bz2" > "$t/srv/$name.tar.bz2.sha256"
out=$(EVE_CEF_URL="http://127.0.0.1:$port" bash "$here/fetch.sh" linux64 "$t/a" 2>&1); rc=$?
if [[ $rc -eq 1 && "$out" == *"SHA-256이 맞지 않습니다"* ]]; then echo "ok  - 틀린 SHA-256은 거절"; else echo "FAIL - 틀린 SHA-256 (rc=$rc): $out"; fail=1; fi
[[ ! -e "$t/a/cef-158.0.6-linux64/libcef.so" ]] || { echo "FAIL - 거절했는데 풀어 놓음"; fail=1; }

(cd "$t/srv" && sha256sum "$name.tar.bz2" > "$name.tar.bz2.sha256")
out=$(EVE_CEF_URL="http://127.0.0.1:$port" bash "$here/fetch.sh" linux64 "$t/b" 2>&1); rc=$?
last=$(printf '%s\n' "$out" | tail -1)
if [[ $rc -eq 0 && "$last" == "CEF_PATH=$t/b/cef-158.0.6-linux64" ]]; then echo "ok  - 맞으면 CEF_PATH"; else echo "FAIL - 정상 받기 (rc=$rc): $out"; fail=1; fi
[[ -f "$t/b/cef-158.0.6-linux64/libcef.so" ]] && echo "ok  - 풀림 (cef-dll-sys처럼 맨 위에)" || { echo "FAIL - 안 풀림"; fail=1; }
[[ ! -e "$t/b/cef-158.0.6-linux64/Release" ]] && echo "ok  - 두 벌로 남기지 않음" || { echo "FAIL - Release가 남음"; fail=1; }
grep -q "\"name\": \"cef_binary_${V}_linux64_minimal.tar.bz2\"" "$t/b/cef-158.0.6-linux64/archive.json" 2>/dev/null \
  && echo "ok  - archive.json" || { echo "FAIL - archive.json"; fail=1; }

out=$(EVE_CEF_URL="http://127.0.0.1:$port" bash "$here/fetch.sh" linux64 "$t/b" 2>&1); rc=$?
[[ $rc -eq 0 && "$out" == *"이미 있음"* ]] && echo "ok  - 두 번째는 건너뜀" || { echo "FAIL - 다시 받기 (rc=$rc): $out"; fail=1; }

exit $fail
