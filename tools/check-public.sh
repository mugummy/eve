#!/usr/bin/env bash
# 공개 저장소 안전 검사. 올리기 전(pre-push)과 CI에서 실행한다.
#   bash tools/check-public.sh               저장소에 들어 있는 파일 검사
#   bash tools/check-public.sh <범위>         + 그 범위 커밋들의 메시지·작성자 검사 (예: origin/main..HEAD)
#
# 막는 것
#   1. 비밀값: API 키·토큰·개인 키 모양의 글자
#   2. 개인정보: 실제 메일 주소(예시·noreply 주소 말고), 내 컴퓨터 경로(/home/…, /Users/…, C:\Users\…), 작업 환경 임시 경로
#   3. 올리면 안 되는 파일: .env, 키·인증서 파일, .claude/ (외부 스킬), 5MB 넘는 파일
#   4. 저작권: 의존성 라이선스가 허용형인지 (cargo-deny가 있으면, deny.toml)
# 오탐이면 그 줄 끝에 `public-ok`라고 주석을 달면 넘어간다 (이유도 함께 적기).
set -uo pipefail
cd "$(git rev-parse --show-toplevel)"
RANGE="${1:-}"
fail=0
bad() { printf '  ✗ %s\n' "$1"; fail=1; }

# 이 스크립트 자신과 라이선스 목록(외부 저장소 주소 모음)은 패턴 검사에서 뺀다
mapfile -t FILES < <(git ls-files | grep -vxE 'tools/check-public\.sh')
TEXT=()
for f in "${FILES[@]}"; do
  [ -f "$f" ] && grep -Iq . "$f" 2>/dev/null && TEXT+=("$f")
done

scan() { # 이름, 정규식
  local hits
  hits=$(printf '%s\0' "${TEXT[@]}" | xargs -0 grep -nIE -- "$2" 2>/dev/null | grep -v 'public-ok' | head -5)
  if [ -n "$hits" ]; then bad "$1"; printf '%s\n' "$hits" | sed 's/^/      /'; fi
}

echo "1. 비밀값"
scan "API 키·토큰" '(sk-ant-[A-Za-z0-9_-]{10,}|sk-(proj-)?[A-Za-z0-9]{32,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35}|xox[abposr]-[A-Za-z0-9-]{10,}|glpat-[A-Za-z0-9_-]{20})'
scan "개인 키" '-----BEGIN ([A-Z]+ )?PRIVATE KEY-----'

echo "2. 개인정보"
ALLOW_MAIL='@(example\.(com|org|net)|[a-z0-9.-]+\.(test|invalid|example|local)|users\.noreply\.github\.com|anthropic\.com)\b'
hits=$(printf '%s\0' "${TEXT[@]}" | xargs -0 grep -noIE '[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}' 2>/dev/null \
  | grep -viE "$ALLOW_MAIL" | grep -vE ':(git|noreply|no-reply)@' | grep -v 'public-ok' | head -5)
if [ -n "$hits" ]; then
  # 줄 전체에 public-ok가 있으면 넘어간다
  real=""
  while IFS= read -r h; do
    f=${h%%:*}; rest=${h#*:}; n=${rest%%:*}
    sed -n "${n}p" "$f" | grep -q 'public-ok' || real+="$h"$'\n'
  done <<<"$hits"
  [ -n "$real" ] && { bad "메일 주소"; printf '%s' "$real" | sed 's/^/      /'; }
fi
scan "내 컴퓨터 경로" '(/home/[a-z][a-z0-9_-]*/|/Users/[A-Za-z][^/ ]*/|[Cc]:\\Users\\|/tmp/claude-|scratchpad/)'

echo "3. 파일"
for f in "${FILES[@]}"; do
  case "$f" in
    .env|.env.*|*/.env|*.pem|*.key|*.p12|*.pfx|*.keystore|.claude/*|*/.claude/*) bad "올리면 안 되는 파일: $f" ;;
  esac
  if [ -f "$f" ] && [ "$(wc -c <"$f")" -gt 5242880 ]; then bad "5MB 넘는 파일: $f"; fi
done

if [ -n "$RANGE" ]; then
  echo "4. 커밋 ($RANGE)"
  while IFS=$'\t' read -r sha ae ce; do
    for m in "$ae" "$ce"; do
      echo "$m" | grep -qiE "$ALLOW_MAIL|^noreply@" || bad "커밋 ${sha:0:7}의 메일 주소가 공개용(noreply)이 아님: $m"
    done
    msg=$(git log -1 --format=%B "$sha")
    echo "$msg" | grep -qE '(sk-ant-|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_|AKIA[0-9A-Z]{16}|PRIVATE KEY)' && bad "커밋 ${sha:0:7} 메시지에 비밀값 모양"
    echo "$msg" | grep -qE '(/home/[a-z]|/Users/[A-Za-z]|/tmp/claude-)' && bad "커밋 ${sha:0:7} 메시지에 내 컴퓨터 경로"
  done < <(git log --format=$'%H\t%ae\t%ce' "$RANGE")
fi

echo "5. 의존성 라이선스"
if command -v cargo-deny >/dev/null; then
  cargo deny --log-level error check licenses sources bans >/dev/null 2>&1 || bad "cargo deny: 허용하지 않은 라이선스나 출처 (cargo deny check licenses sources bans 로 확인)"
else
  echo "  (cargo-deny가 없어 건너뜀: cargo install cargo-deny --locked)"
fi

echo
if [ "$fail" = 0 ]; then echo "공개 안전 검사 통과"; else echo "공개 안전 검사 실패: 위 항목을 고치거나, 오탐이면 이유와 함께 public-ok 주석"; fi
exit "$fail"
