# Eve 브라우저 — 사전 조사 (2026-11)

## 1. 목표
- Rust로 작성한 데스크톱 브라우저
- Chrome보다 훨씬 적은 메모리 사용
- 기존 Chrome 확장 프로그램(Chrome Web Store, Manifest V3) 호환
- 혁신적이고 사용자 친화적인 디자인

## 2. 핵심 사실
- 렌더링 엔진(HTML/CSS/JS/네트워크/보안)을 처음부터 만드는 것은 현실적이지 않다.
  - Ladybird는 전담 팀과 후원금으로 수년째 개발 중이며, 2026년 10월 기준 아직 알파 전 단계다.
  - Servo(Rust)도 2026년 4월에야 임베딩용 `servo` 크레이트(0.1)를 냈고, 스스로를 "실험적/프로토타입"이라고 부른다.
- 그래서 브라우저 프로젝트는 대부분 **기존 엔진 + 자체 셸(UI, 탭/메모리 관리, 기능)** 구조로 만든다.

## 3. 엔진 선택지

| 선택지 | 사이트 호환성 | Chrome 확장 호환 | 메모리 | 언어/생태계 |
|---|---|---|---|---|
| **A. Chromium (CEF + `cef` 크레이트)** | 최상 (Chrome과 같음) | Chrome-style 창에서 Chrome 확장 API 지원 (Alloy 방식은 CEF 128 무렵 제거됨). 단, 화면 밖 렌더링(OSR)에서는 미지원 | 엔진은 Chrome과 같으니, 절약은 셸 정책으로 얻어야 함 | Rust 바인딩 성숙, Chromium 버전 따라 업데이트됨 |
| **B. Servo** | 부족함 (실사용 사이트 일부 깨짐) | 없음. WebExtensions API를 직접 구현해야 함 (매우 큰 작업) | 가벼움, 순수 Rust | 임베딩 API 초기 단계, 월간 릴리스 |
| **C. 하이브리드 (Servo 기본 + Chromium 대체)** | 높음 | Chromium 쪽에서만 | 이론상 최고 | 복잡도 가장 높음, 두 엔진 유지보수 |

## 4. Chrome이 메모리를 많이 쓰는 이유 → 우리가 개선할 수 있는 부분
- 멀티 프로세스 구조: 탭·확장마다 프로세스가 따로 있고, 프로세스마다 기본 비용이 든다.
- 사이트 격리(Spectre 대응, Chrome 67부터): 교차 사이트 iframe도 별도 프로세스로 분리 → RAM 10~13% 증가.
- 비활성 탭도 빠른 복귀를 위해 자원을 계속 잡고 있다.

Chromium 엔진을 쓰더라도 셸에서 줄일 수 있는 것:
1. 공격적인 탭 동결(freeze)·폐기(discard), 스냅샷 이미지 + 스크롤/폼 상태만 남겨두기
2. 같은 사이트 탭끼리 프로세스 공유, 렌더러 프로세스 수 제한
3. 확장 서비스 워커를 오래 쉬게 하고, 사이트별로 확장 활성화
4. 브라우저 UI를 WebUI가 아니라 Rust 네이티브 GPU UI로 만들기 (UI 자체 메모리 최소화)
5. 시작할 때 탭 지연 로딩, 메모리 압박을 감지해 자동으로 회수
6. 탭별 메모리 대시보드로 사용자에게 투명하게 보여주기

주의: 같은 엔진을 쓰면 "열린 페이지 하나"의 메모리는 Chrome과 거의 같다.
절약 효과는 주로 **탭이 많을 때 / 오래 켜둘 때 / 확장이 많을 때** 나타난다.

## 5. 권장 방향 (초안)
- 엔진: **A. CEF(Chromium)** — 확장 호환이 필수 조건이라면 사실상 유일한 현실적 선택
- 셸: Rust (윈도우: `winit`, UI: 네이티브 GPU UI — 예: `iced` / `egui` / `slint` 중에서 선택)
- 엔진 계층을 추상화해 두고, 나중에 Servo 백엔드를 실험적으로 추가할 수 있게 설계

## 출처
- Servo 2026 동향: https://phoronix.com/news/servo-january-2026 , https://simonwillison.net/2026/Apr/13/servo-crate-exploration/ , https://lwn.net/Articles/1086555/
- Ladybird 현황: https://ladybird.org/ , https://buttondown.com/ladybird/archive/this-month-in-ladybird-october-2026/
- Verso / Tauri: https://v2.tauri.app/blog/tauri-verso-integration/ , https://github.com/versotile-org/verso
- CEF 확장 / Alloy 제거: https://groups.google.com/g/cef-announce/c/s1WaovAopFo , https://github.com/chromiumembedded/cef/issues/1947
- cef-rs: https://github.com/tauri-apps/cef-rs
- Chrome 메모리 구조: https://developer.chrome.com/blog/inside-browser-part1 , https://www.pcworld.com/article/3289749/browsers/chrome-more-ram-google-site-isolation-spectre-cpu-flaws.html
- 확장 API 호환 참고: https://developer.mozilla.org/en-US/Add-ons/WebExtensions/Chrome_incompatibilities
