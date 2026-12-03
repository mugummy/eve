#!/bin/bash
# Windows·macOS 대상으로 OS 엔진 크레이트를 cargo check 한다 (이 Linux 환경에서, 푸시 전에 컴파일 오류를 잡으려고).
# macOS의 objc 도우미는 C 파일을 컴파일하는데, check는 링크하지 않으므로 빈 오브젝트를 만드는 가짜 컴파일러로 넘긴다.
# 준비: rustup target add x86_64-pc-windows-msvc aarch64-apple-darwin
set -euo pipefail
cd "$(dirname "$0")/.."
fake=$(mktemp -d)
trap 'rm -rf "$fake"' EXIT
cat > "$fake/cc" <<'SH'
#!/bin/bash
out=""; while [ $# -gt 0 ]; do [ "$1" = "-o" ] && { out="$2"; shift; }; shift; done
[ -n "$out" ] && : > "$out"; exit 0
SH
cat > "$fake/ar" <<'SH'
#!/bin/bash
for a in "$@"; do case "$a" in *.a) printf '!<arch>\n' > "$a";; esac; done; exit 0
SH
chmod +x "$fake/cc" "$fake/ar"
for t in x86_64-pc-windows-msvc aarch64-apple-darwin; do
    echo "== $t"
    CC_aarch64_apple_darwin="$fake/cc" AR_aarch64_apple_darwin="$fake/ar" \
        RUSTFLAGS="-D warnings" cargo clippy -q -p eve-osweb --target "$t" --target-dir target/cross -- -D warnings
done
echo "대상 확인 통과"
