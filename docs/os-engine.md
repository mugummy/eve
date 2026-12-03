# OS 엔진 탭 (저작권 보호 영상)

Eve의 기본 엔진은 크롬 엔진(CEF)입니다. 넷플릭스 같은 저작권 보호(DRM) 영상은 브라우저 회사가 Google과 맺은 계약과
서명이 있어야 재생되는데, Eve는 돈이 드는 그 길을 쓰지 않습니다. 대신 **그 탭만** OS에 들어 있는 엔진으로 엽니다.

| OS | 엔진 | 보호 방식 |
|---|---|---|
| Windows 10·11 | Microsoft Edge WebView2 | Widevine, PlayReady(하드웨어에 따라) |
| macOS | Safari WKWebView | FairPlay |
| Linux | 없음 | OS 엔진 탭을 쓸 수 없습니다. "기본 브라우저로 열기"를 쓰세요 |

마이크로소프트·애플이 이미 받은 재생 허가를 그대로 쓰는 것이라 비용이 없고, 보호를 뚫거나 속이지 않습니다.

## 언제 바뀌나

- 아래 사이트를 열면 자동으로: netflix.com, disneyplus.com, tving.com, wavve.com, coupangplay.com, primevideo.com,
  watcha.com, laftel.net, tv.apple.com, max.com, paramountplus.com (하위 도메인 포함)
- 다른 사이트라도 크롬 엔진이 Widevine을 거절당하면 자동으로
- 팔레트(Ctrl+K) "OS 엔진으로 열기 (DRM 영상)"
- 자동 전환을 끄려면 설정 파일의 `os_engine_auto=false`

## 되돌리기

- 주소칸 옆(세로 탭)·도구 줄(위쪽 탭)·레일의 엔진 배지("Edge"·"Safari")를 누르거나, 팔레트 "크롬 엔진으로 되돌리기"
- 되돌린 탭은 다시 자동으로 바꾸지 않습니다
- 팔레트 "기본 브라우저로 열기"는 지금 주소를 OS의 기본 브라우저로 엽니다

## OS 엔진 탭에서 다른 점

- 로그인·쿠키는 크롬 엔진과 따로 (프로필의 `osweb` 폴더). 처음 한 번은 다시 로그인해야 합니다
- 광고 차단·웹 다크 모드·비밀번호 채우기·확장·AI의 페이지 읽기는 크롬 엔진의 기능이라 이 탭에서는 동작하지 않습니다
- 웹 화면이 키보드를 가진 동안 Eve 단축키(Ctrl+K 등)는 듣지 않습니다. Eve의 탭 목록이나 버튼을 한 번 누르면 돌아옵니다
- 다운로드·확장·사이트 패널이 열리면 웹 화면이 그만큼 비켜 줍니다. 팔레트·링크 미리보기가 열리면 잠시 숨습니다
- 탭을 재우지 않고, 타일에 넣지 않습니다. 다음 실행에도 OS 엔진으로 열립니다

## 확인한 것

`eve --os-probe`는 OS 엔진에 보안 페이지를 띄워 `requestMediaKeySystemAccess`로 보호 방식마다 되는지 묻고 한 줄로 출력합니다.
CI(가상 머신, GPU 없음)에서 잰 값은 정보로만 적습니다. 실제 재생은 로그인과 계정이 있어야 해서 자동으로 확인하지 않습니다.

| 날짜 | 환경 | 결과 |
|---|---|---|
| 2026-12-03 | GitHub Actions windows-latest | `playready=no widevine=yes fairplay=no secure=yes` |
| 2026-12-03 | GitHub Actions macos-latest | `playready=no widevine=no fairplay=yes secure=yes` |

두 OS 모두 연기 시험에서 OS 엔진 탭을 열고 제목을 받은 뒤 크롬 엔진으로 되돌렸습니다 (`osweb ok`).
