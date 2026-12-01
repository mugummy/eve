#!/bin/sh
# GitHub 저장소 보안 설정을 한 번에 켠다 (저장소 관리자가 자기 컴퓨터에서 한 번 실행).
#
#   준비: GitHub CLI 설치 후 로그인   https://cli.github.com   →  gh auth login
#   실행: sh tools/secure-repo.sh            (Windows는 Git Bash에서)
#         sh tools/secure-repo.sh 다른주인/다른저장소
#
# 켜는 것
#   1. 비공개 취약점 신고 (SECURITY.md의 Security → Report a vulnerability)
#   2. Dependabot 알림과 보안 업데이트 PR
#   3. 비밀값 검사와 푸시 차단 (키·토큰을 실수로 올리면 GitHub가 막는다)
#   4. main 보호: 지우기·강제 푸시(기록 덮어쓰기) 금지
#   5. 외부 기여자의 PR은 승인해야 CI가 돈다, CI 기본 권한은 읽기만
#   6. release 환경: v* 태그에서만 쓸 수 있다 (서명 키 EVE_UPDATE_KEY를 여기에 넣는다)
# 여러 번 실행해도 된다.
set -u
REPO="${1:-mugummy/eve}"
ok() { printf '  ✓ %s\n' "$1"; }
no() { printf '  ✗ %s (건너뜀)\n' "$1"; }
try() { label="$1"; shift; if "$@" >/dev/null 2>&1; then ok "$label"; else no "$label"; fi; }

gh auth status >/dev/null 2>&1 || { echo "먼저 gh auth login 으로 로그인하세요"; exit 1; }
echo "$REPO 보안 설정"

try "비공개 취약점 신고" gh api -X PUT "repos/$REPO/private-vulnerability-reporting"
try "Dependabot 알림" gh api -X PUT "repos/$REPO/vulnerability-alerts"
try "Dependabot 보안 업데이트" gh api -X PUT "repos/$REPO/automated-security-fixes"

printf '%s' '{"security_and_analysis":{"secret_scanning":{"status":"enabled"},"secret_scanning_push_protection":{"status":"enabled"}}}' |
  { if gh api -X PATCH "repos/$REPO" --input - >/dev/null 2>&1; then ok "비밀값 검사 + 푸시 차단"; else no "비밀값 검사 + 푸시 차단"; fi; }

if gh api "repos/$REPO/rulesets" --jq '.[].name' 2>/dev/null | grep -qx "protect-main"; then
  ok "main 보호 (이미 있음)"
else
  printf '%s' '{"name":"protect-main","target":"branch","enforcement":"active",
    "conditions":{"ref_name":{"include":["~DEFAULT_BRANCH"],"exclude":[]}},
    "rules":[{"type":"deletion"},{"type":"non_fast_forward"}]}' |
    { if gh api -X POST "repos/$REPO/rulesets" --input - >/dev/null 2>&1; then ok "main 보호: 지우기·강제 푸시 금지"; else no "main 보호"; fi; }
fi

try "외부 기여자 PR은 승인 후 CI" gh api -X PUT "repos/$REPO/actions/permissions/fork-pr-contributor-approval" \
  -f approval_policy=all_external_contributors
try "CI 기본 권한 읽기만" gh api -X PUT "repos/$REPO/actions/permissions/workflow" \
  -f default_workflow_permissions=read -F can_approve_pull_request_reviews=false

printf '%s' '{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}' |
  { if gh api -X PUT "repos/$REPO/environments/release" --input - >/dev/null 2>&1; then ok "release 환경"; else no "release 환경"; fi; }
if gh api "repos/$REPO/environments/release/deployment-branch-policies" --jq '.branch_policies[].name' 2>/dev/null | grep -qx 'v\*'; then
  ok "release 환경은 v* 태그만 (이미 있음)"
else
  try "release 환경은 v* 태그만" gh api -X POST "repos/$REPO/environments/release/deployment-branch-policies" \
    -f name='v*' -f type=tag
fi

echo
echo "끝. ✗ 가 있으면 저장소 Settings에서 같은 이름의 항목을 직접 켜 주세요."
echo "릴리스 전에: sh tools/make-update-key.sh → 비밀 키를 Settings → Environments → release → Secrets 의 EVE_UPDATE_KEY 에"
