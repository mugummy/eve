#!/bin/sh
# 업데이트 서명 키를 만든다 (한 번만). 비밀 키는 GitHub 저장소 Settings → Secrets에, 공개 키는 Variables에 넣는다.
#   EVE_UPDATE_KEY     (Secret)   : 아래에서 만든 eve-update-key.pem 의 내용 전체
#   EVE_UPDATE_PUBKEY  (Variable) : 아래에 출력되는 64글자 16진수
# 비밀 키 파일은 저장소에 올리지 말고 안전한 곳에 보관하세요. 잃어버리면 이전 버전은 새 키로 서명한 업데이트를 받지 못합니다.
set -e
# 다른 사용자가 읽을 수 없게 만들고, 있던 키를 덮어쓰지 않는다
umask 077
if [ -e eve-update-key.pem ]; then
  echo "eve-update-key.pem 이 이미 있습니다. 덮어쓰지 않습니다." >&2
  exit 1
fi
openssl genpkey -algorithm ed25519 -out eve-update-key.pem
echo "공개 키 (EVE_UPDATE_PUBKEY):"
openssl pkey -in eve-update-key.pem -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n'
echo
echo
echo "다 넣었으면 이 컴퓨터의 eve-update-key.pem 은 비밀번호 관리자 같은 안전한 곳으로 옮기고 지우세요."
