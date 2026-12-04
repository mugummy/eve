# Eve

**Rust와 크롬 엔진([CEF](https://bitbucket.org/chromiumembedded/cef))으로 만든, 가볍고 조용한 데스크톱 웹 브라우저.** Windows·macOS (Linux도 빌드됩니다)

> A lightweight desktop browser written in Rust on the Chromium engine (CEF) — low memory, glass-card UI, built-in ad blocking,
> password manager, and an AI assistant with fine-grained permissions. Korean UI. Licensed under MPL-2.0.

| 새 탭 대시보드 | 창 유리 (카드 사이로 바탕화면) | AI 도우미 |
|---|---|---|
| ![](docs/phase2b/dashboard.jpg) | ![](docs/readme/glass.png) | ![](docs/readme/ai.png) |

> **0.1.0 — 첫 공개 미리보기입니다.** 매일 쓰기 시작할 수 있지만 아직 다듬는 중입니다. 바뀐 점: [CHANGELOG.md](CHANGELOG.md)

## 무엇이 다른가

- **메모리를 덜 쓴다**: 안 보는 탭은 단계적으로 재우고(썸네일·스크롤 위치는 남김), 다시 켤 때는 잠든 채 복원하고,
  메모리 예산을 넘으면 비용이 싼 것부터 돌려받습니다. 메모리 표시로 탭마다 얼마나 쓰는지 볼 수 있습니다
- **웹 화면에 집중하는 UI**: 세로 탭(접힌 레일·펼친 사이드바) 또는 상단 탭, 왼쪽의 창 버튼, 커맨드 팔레트(Ctrl+K) 하나로
  주소·검색·탭·기록·명령, 공간(Spaces), 집중 모드, 링크 미리보기(Peek), 2~4개 타일
- **유리 카드**: 창 배경 없이 카드만 떠 있고 그 사이로 바탕화면이 보입니다. 새 탭은 테마 그림(직접 그린 6종) 위의 위젯 대시보드
- **기본으로 들어 있는 것**: 광고·추적 차단(EasyList·EasyPrivacy), 웹 페이지 다크 모드(Ctrl+Shift+D, 색을 읽어 다시 칠함),
  비밀번호 관리자(OS가 보호하는 키 + AES-256-GCM, 칸 아래 추천·강력한 비밀번호 만들기), 사이트별 복사 막기 풀기·사용자 CSS
- **꾸미기**: 설정 창(Ctrl+,)에서 테마·밝기·강조색·유리·흐림·불투명도·모서리·글자 크기·움직임을 바꾸면 바로 보입니다.
  공간마다 다른 테마, 테마 파일(`.evetheme`) 내보내기·가져오기(창에 끌어다 놓기), "벚꽃 느낌으로"처럼 말로 만드는 AI 테마.
  글자 대비는 어떻게 꾸며도 지켜집니다
- **다운로드**: 받는 동안 버튼에 진행 고리, 패널에서 멈춤·이어받기·취소·다시 받기·열기·폴더에서 보기(Ctrl+Shift+J).
  탭을 닫아도 받던 것은 끝까지 받고, 실행 파일은 바로 열지 않고 폴더에서 보여 줍니다
- **AI (켤 때만)**: Claude API 또는 OpenAI 호환 서버(Ollama 같은 로컬 LLM). 페이지를 읽고 요약하고, 대신 누르고 입력합니다.
  할 수 있는 일을 종류마다 **허용·묻기·막기**로 정하고, **결제·비밀번호는 기본으로 막고 개인정보는 매번 묻습니다**.
  말로 설명하면 확장(사용자 스크립트)을 만들어 주고, 설치 전에 권한과 코드를 보여 줍니다
- **확장**: 페이지를 고치는 코드와 함께, 브라우저 전체를 다루는 코드(탭·공간·버튼·패널·팔레트 명령·단축키·알림·예약·저장)를
  Eve 안의 작은 JavaScript 엔진(QuickJS)에서 돌립니다. 네트워크·쿠키·비밀번호·기록에는 닿을 수 없고,
  확장마다 메모리 8 MB·사건마다 50 ms로 묶어 세 번 연속 실패하면 끕니다 ([확장 API](docs/extensions.md))
- **저작권 보호 영상 (Windows·macOS)**: 넷플릭스·디즈니+·티빙·웨이브·쿠팡플레이 같은 사이트는 그 탭만
  OS에 들어 있는 엔진(Windows Edge WebView2·macOS Safari WKWebView)으로 자동으로 엽니다. 마이크로소프트·애플이 받은
  재생 허가를 그대로 쓰므로 돈이 들지 않고 보호를 뚫지 않습니다. 주소칸 옆 배지를 누르면 크롬 엔진으로 되돌리고,
  팔레트 "기본 브라우저로 열기"도 있습니다 ([OS 엔진 탭](docs/os-engine.md))
- **사이트 부스트**: 사이트 패널에서 "고르기"를 누르고 페이지의 광고·배너를 눌러 숨기고("모두 보이기"로 한 번에 되돌림),
  글꼴(고딕·명조·고정폭)과 페이지 색을 바꿉니다. "AI로 깔끔하게"는 페이지 구조만 AI에 보내 군더더기를 골라 미리 숨기고,
  "적용"해야 저장합니다. 모두 사이트별로 남고 팔레트로도 할 수 있습니다
- **읽기 도구**: 읽기 모드(F9)는 본문만 깨끗하게 다시 보여 주고(광고·스크립트·위험한 링크는 빼고), 그 위에서
  "AI 요약"으로 요점 3~5개를 받습니다. "소리 내어 읽기"는 컴퓨터의 음성으로 문단을 읽고 읽는 곳을 칠합니다.
  글자를 고르면 아래에 "검색 · 번역 · AI에게" 칩이 뜹니다(입력칸에서는 뜨지 않고, 설정 "탭과 창"에서 끌 수 있음).
  팔레트 "AI로 이 페이지 번역"은 글 마디만 바꾸고 "번역 원래대로"로 정확히 되돌립니다
- **탭 쌓기·끌어서 분할**: 탭을 끌어 순서를 바꾸고, 다른 탭 위에 놓으면 쌓기(접고 펴는 묶음)가 됩니다.
  탭을 페이지 왼쪽·오른쪽에 놓으면 지금 탭과 나란히 타일로 보고(최대 4개), 그 배치를 이름 붙여 저장했다가
  팔레트 "배치: …"로 다시 엽니다(이미 열린 탭은 다시 씀). 끌기 없이 팔레트·우클릭 메뉴로도 모두 할 수 있습니다
- **옆 패널**: 오른쪽 패널 하나에서 AI·메모·고정한 웹 패널을 칩으로 바꿔 봅니다. 메모에는 보던 페이지가 붙어
  "이 페이지만"으로 그 페이지(PDF 포함)의 메모만 모아 볼 수 있고, 이 컴퓨터에만 저장됩니다. 자주 보는 사이트는
  `+`로 고정해 패널 안에서 봅니다(최대 6개). Ctrl+J는 AI, Ctrl+Shift+M은 메모
- **끌어서 검색**: 페이지에서 고른 글을 끌어 빈 곳에 놓으면 새 탭에서 검색하고, 링크를 끌어 놓으면 새 탭에서 엽니다.
  입력칸처럼 받는 곳에 놓으면 페이지가 받습니다. 설정 "탭과 창"에서 끌 수 있습니다
- **위험한 사이트 경고**: 악성 코드·피싱으로 알려진 사이트로 가기 전에 막고 경고합니다. 공개 목록(malware-filter)을
  받아 이 컴퓨터 안에서만 확인하므로 방문 주소가 밖으로 나가지 않습니다. 설정 "탭과 창"에서 끌 수 있습니다

## 설치

[릴리스](https://github.com/mugummy/eve/releases)에서 받습니다.

| OS | 파일 | 처음 열 때 |
|---|---|---|
| Windows 10·11 (x64) | `Eve-<버전>-windows-x64-setup.exe` (설치, 관리자 권한 필요 없음) 또는 `…-windows-x64.zip` | 코드 서명 인증서가 아직 없어 "Windows의 PC 보호" 창이 뜰 수 있습니다 → **추가 정보 → 실행** |
| macOS 11 이상 (Apple Silicon) | `Eve-<버전>-macos-arm64.dmg` → Eve를 응용 프로그램 폴더로 | 공증(notarization)이 아직 없어 "확인되지 않은 개발자" 경고가 뜹니다 → Eve를 **Control+클릭 → 열기** (처음 한 번) |
| Linux (x64) | `Eve-<버전>-linux-x64.tar.gz` → 풀고 `./eve` | |

받은 파일이 릴리스와 같은지 `SHA256SUMS`로 확인할 수 있습니다 (`sha256sum -c SHA256SUMS`).

**업데이트**: 하루 한 번 새 버전을 확인하고 오른쪽 아래에 알려 줍니다. [설치]를 누르면 받은 파일의 **서명(Ed25519)과
SHA-256을 확인한 뒤에만** 설치합니다. 팔레트 "Eve 정보"에서 자동 확인을 끌 수 있습니다.

## 개인정보

- 원격 측정(telemetry)·사용 통계를 보내지 않습니다
- Eve가 스스로 하는 인터넷 요청은 이것뿐입니다: 광고 차단 목록 받기(며칠에 한 번), 업데이트 확인(하루 한 번, 끌 수 있음)
- AI는 연결해야 켜집니다. 켜면 질문과, AI가 읽기로 한 페이지 내용이 고른 AI 서비스로 갑니다. 카드 번호·주민등록번호는 가리고,
  비밀번호·카드·개인정보 칸에 적힌 값은 보내지 않습니다. 로컬 LLM을 쓰면 컴퓨터 밖으로 나가지 않습니다
- 비밀번호와 AI API 키는 OS가 보호하는 키로 암호화해 이 컴퓨터에만 저장합니다

## 단축키 (macOS는 Ctrl 대신 ⌘)

| 키 | 하는 일 | 키 | 하는 일 |
|---|---|---|---|
| Ctrl+K | 커맨드 팔레트 | Ctrl+J | AI 도우미 |
| Ctrl+L | 주소 입력 | Ctrl+Shift+D | 웹 페이지 다크 모드 |
| Ctrl+T / Ctrl+W | 새 탭 / 탭 닫기 | Ctrl+Shift+L | 저장된 로그인 채우기 |
| Ctrl+Tab | 다음 탭 | Ctrl+Shift+F | 집중 모드 |
| Ctrl+1…9 | 탭으로 가기 | Ctrl+\ | 사이드바 펼치기·접기 |
| Alt+←/→ | 뒤로·앞으로 | Shift+클릭 | 링크 미리보기 |
| Ctrl+D | 즐겨찾기 | Ctrl+R / F5 | 새로고침 |
| Ctrl+Shift+J | 다운로드 | Ctrl+, | 설정 (꾸미기) |

### 영상 (macOS는 ⌘+⌥)

페이지에서 재생 중인 영상(없으면 화면에서 가장 큰 영상)을 조작합니다. 결과는 상태 줄에 잠깐 보입니다.

| 키 | 하는 일 | 키 | 하는 일 |
|---|---|---|---|
| Ctrl+Alt+Space | 재생·멈춤 | Ctrl+Alt+P | 화면 속 화면 켜기·끄기 |
| Ctrl+Alt+← / → | 10초 뒤로·앞으로 | Ctrl+Alt+, / . | 0.25배 느리게·빠르게 (0.25~4배) |
| Ctrl+Alt+↑ / ↓ | 음량 10% 올리기·내리기 (100% 위로 300%까지) | Esc | 전체 화면 끝내기 |

- **전체 화면**: 영상의 전체 화면 버튼을 누르면 창이 전체 화면이 되고 Eve의 UI 없이 영상만 보입니다. Esc나 탭 바꾸기로 돌아옵니다
- **화면 속 화면**: 영상만 작은 창(항상 위)에 띄웁니다. 탭이나 공간을 바꾸고 Eve 창을 내려도 계속 재생되고, 그 탭은 잠들지 않습니다.
  창 가운데를 끌면 옮기고 가장자리를 끌면 크기를 바꾸며, 두 번 누르면 원래 탭으로 돌아갑니다 (Esc: 닫기, Space: 재생·멈춤).
  자리와 크기는 기억합니다
- **소리**: 소리가 나는 탭에는 스피커 아이콘이 뜨고, 누르면 그 탭만 음소거합니다. 소리를 끈 영상이 재생 중인 탭도 잠들지 않습니다

## 소스에서 빌드

Rust 1.92 이상이 필요합니다. 크롬 엔진(CEF) 파일은 `tools/cef/fetch.sh`로 받습니다 (코덱이 든 빌드가 저장소 릴리스에 있으면 그것을,
없으면 공식 배포판을). 빌드와 실행 때 `CEF_PATH`를 그 폴더로 둡니다.

- **Windows**: Visual Studio 2022 빌드 도구(C++), LLVM(clang)
- **macOS**: Xcode 명령줄 도구 (`xcode-select --install`)
- **Linux (Ubuntu)**:
  ```sh
  sudo apt-get install libfontconfig-dev libfreetype-dev libx11-dev libxkbcommon-x11-0 libnss3 libgbm1
  ```
  설치 파일로 쓸 때 샌드박스를 쓸 수 없다고 나오면 한 번 `sudo sh install-sandbox.sh

```sh
eval "$(bash tools/cef/fetch.sh linux64 ~/cef | tail -1 | sed 's/^/export /')"   # windows64·macosarm64도 같다
cargo build --release -p eve-app
./target/release/eve                  # 지난 세션을 이어서 연다
./target/release/eve example.com      # 이 주소로
./target/release/eve --help           # 창 없이 스크린샷·메모리 측정 등
```

### 시험

```sh
# 엔진 없이 빠르게 (수십 초)
cargo test -p eve-theme -p eve-memory -p eve-lifecycle -p eve-ui -p eve-shield -p eve-vault -p eve-net -p eve-ai -p eve-update
cargo test -p eve-engine --no-default-features
# 전체 (크롬 엔진 포함, CEF_PATH 필요)
cargo test --workspace
# 실제 창 연기 시험 (페이지 합성·최소화·광고 차단·다크·탭 재우기·…·사이트 부스트·읽기 도구·쌓기·배치·OS 엔진 탭)
./target/release/eve --smoke http://127.0.0.1:8765/hello.html   # tests/pages를 로컬 서버로
# OS 엔진의 저작권 보호(DRM) 지원 확인 (Windows·macOS)
./target/release/eve --os-probe
```

## 폴더 구성

| 크레이트 | 하는 일 |
|---|---|
| `crates/eve-app` | 실행 파일 `eve`: 창, 탭·공간, AI 에이전트 루프, 업데이트, 설정 저장 |
| `crates/eve-ui` | 화면 (egui): 디자인 토큰, 아이콘, 탭·사이드바, 유리 카드, 팔레트, 대시보드, Peek·타일, AI 패널, 알림 카드 |
| `crates/eve-engine` | 엔진 계층: 엔진 중립 API, 크롬 엔진(CEF) 백엔드, 화면 박자·펌프, 화면 없는 도구 |
| `crates/eve-theme` | 테마: OKLCH 색, 글자 대비 보정, 배경 색 분석 |
| `crates/eve-lifecycle` | 탭 수명 주기: 활성 → 백그라운드 → 동결 → 수면 → 보관 |
| `crates/eve-memory` | 프로세스별 메모리 측정 |
| `crates/eve-shield` | 광고·추적 차단 (Brave `adblock`) |
| `crates/eve-vault` | 비밀번호 보관함 (DPAPI·키체인 + AES-256-GCM) |
| `crates/eve-net` | HTTP 클라이언트 (프록시, 스트리밍, 취소, 넘겨주기) |
| `crates/eve-ai` | AI 백엔드 (Claude·OpenAI 호환), 브라우저 도구, 권한, 확장 만들기 |
| `crates/eve-update` | 자동 업데이트: 릴리스 확인, 서명·해시 검증, 설치 시작 |
| `crates/eve-osweb` | OS 엔진 탭: Windows WebView2·macOS WKWebView 웹뷰 (wry), 저작권 보호 영상 사이트 목록, DRM 확인 |

설계와 진행 기록: [계획](docs/plan.md) · [구조](docs/architecture.md) · [디자인](docs/design.md) ·
단계별 결과 [0](docs/phase0.md) [1](docs/phase1.md) [2A](docs/phase2.md) [2B](docs/phase2b.md) [3](docs/phase3.md)
[4](docs/phase4.md) [5](docs/phase5.md) [6](docs/phase6.md) · 앞으로 할 일: [로드맵](docs/roadmap.md)

## 릴리스 만들기 (관리자)

0. 저장소 보안 설정을 한 번 켠다: `sh tools/secure-repo.sh` (GitHub CLI로 로그인한 관리자 컴퓨터에서)
1. 업데이트 서명 키를 한 번 만든다: `sh tools/make-update-key.sh` → 비밀 키(`eve-update-key.pem` 내용)를
   **Settings → Environments → release → Secrets**의 `EVE_UPDATE_KEY`에, 출력된 공개 키(16진수)를 저장소 **Variables**의 `EVE_UPDATE_PUBKEY`에 넣는다
2. `Cargo.toml`의 버전과 `CHANGELOG.md`를 올리고 커밋
3. `git tag v0.1.0 && git push origin v0.1.0` → CI가 세 OS의 설치 파일, `SHA256SUMS`, 서명을 만들어 릴리스로 올린다

## 기여·보안

- 기여 방법: [CONTRIBUTING.md](CONTRIBUTING.md)
- 보안 문제는 공개 이슈 대신 [SECURITY.md](SECURITY.md)의 방법으로 알려 주세요

## 라이선스

[MPL-2.0](LICENSE). 크롬 엔진(CEF·Chromium)의 라이선스는 [THIRD_PARTY](docs/THIRD_PARTY.md)에. 배경 그림과 아이콘은 이 저장소에서 직접 그렸습니다.
사용한 라이브러리의 라이선스: [docs/THIRD_PARTY.md](docs/THIRD_PARTY.md)
