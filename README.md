# Eve

Rust로 만드는 데스크톱 웹 브라우저입니다. 엔진은 [Servo](https://servo.org)를 씁니다.

- **메모리를 덜 쓰는 구조**: 브라우저 기능은 프로세스 하나에 모으고, 안 보는 탭은 단계적으로 재우고, 메모리 예산을 넘으면 비용이 싼 것부터 돌려받습니다 ([docs/architecture.md](docs/architecture.md))
- **유리 카드 UI**: 배경 그림 위에 떠 있는 반투명 카드, 배경에 맞춰 자동으로 바뀌는 색, 위젯 대시보드 ([docs/design.md](docs/design.md), [화면 시안](docs/mockup/eve-ui.html))
- **AI**: 페이지를 읽고 대신 조작하는 도우미, 말로 설명하면 만들어 주는 확장. Claude API 또는 로컬 LLM(Ollama 등). 할 수 있는 일을 종류별로 허용·묻기·막기로 정하고, 결제·비밀번호·개인정보는 늘 묻거나 막는다

> 지금은 **5단계**까지 됐습니다. 탭, 주소 입력, 세로·상단 탭, 배경 그림과 유리 카드, 커맨드 팔레트(Ctrl+K), 집중 모드, 공간, 새 탭 대시보드, Peek·타일, 잠자는 탭·메모리 표시·보관함, 광고·추적 차단, 사이트별 다크 모드·복사 막기 풀기, 비밀번호 관리자(칸 아래 추천·강력한 비밀번호 만들기), 웹 페이지 다크 모드(Ctrl+Shift+D), AI 도우미(Ctrl+J)와 AI 확장 만들기가 동작합니다. 다음은 6단계(공개 준비). 결과: [0단계](docs/phase0.md), [1단계](docs/phase1.md), [2단계 A](docs/phase2.md), [2단계 B](docs/phase2b.md), [3단계](docs/phase3.md), [4단계](docs/phase4.md), [5단계](docs/phase5.md)

## 폴더 구성

| 크레이트 | 하는 일 |
|---|---|
| `crates/eve-app` | 실행 파일 `eve`. 창 모드, 창 없이 렌더링, 메모리 측정 |
| `crates/eve-ui` | 브라우저 화면 (egui): 디자인 토큰, 선 아이콘, 창 버튼, 탭, 배경 그림·유리 카드, 커맨드 팔레트, 집중 모드, 공간, 새 탭 대시보드, Peek·타일 |
| `crates/eve-engine` | 엔진 계층. 앱은 이 크레이트만 알고, Servo는 `servo` 기능 뒤에 숨긴다 |
| `crates/eve-theme` | 테마 엔진: OKLCH 색 생성, 글자 대비 보정, 배경 색 분석, 유리 불투명도 |
| `crates/eve-shield` | 광고·추적 차단: 필터 엔진(Brave `adblock`), 요소 숨기기, 필터 목록 받기 |
| `crates/eve-vault` | 비밀번호 보관함: OS가 보호하는 키(DPAPI·키체인) + AES-256-GCM. AI API 키도 여기에 |
| `crates/eve-net` | HTTP 클라이언트: 필터 목록 받기·AI 스트리밍 (프록시, 취소, 로컬 `http://`) |
| `crates/eve-ai` | AI 백엔드: Claude API·OpenAI 호환(로컬 LLM) 스트리밍, 브라우저 도구·위험 판단, 확장 만들기·권한 분석 |
| `crates/eve-memory` | 프로세스별 비공유 메모리 측정 (Linux·Windows·macOS) |
| `crates/eve-lifecycle` | 탭 수명 주기: 활성 → 백그라운드 → 동결 → 수면 → 보관. 앱이 실제 웹뷰에 적용 (잠든 탭은 웹뷰를 내림) |

## 빌드

Rust 1.92 이상이 필요합니다. 처음 빌드는 Servo 때문에 20~40분 걸립니다.

**Windows**: Visual Studio 2022 빌드 도구(C++), LLVM(clang)

**macOS**: Xcode 명령줄 도구 (`xcode-select --install`)

**Linux (Ubuntu)**:
```sh
sudo apt-get install clang libclang-dev libfontconfig-dev libfreetype-dev libx11-dev \
  libegl1 libegl-mesa0 libgbm1 libxkbcommon-x11-0
```

```sh
cargo build --release -p eve-app
```

## 실행

```sh
eve                                   # 브라우저를 연다 (지난 세션을 이어서, 처음이면 https://servo.org)
eve example.com                       # 주소를 주면 그 페이지를 연다
eve --screenshot out.png example.com  # 창 없이 그려서 PNG로 저장
eve --measure example.com             # 창 없이 열고 프로세스별 메모리를 잰다
eve --measure --report example.com    # Servo가 잰 메모리 내역(항목별·페이지별)까지
eve --help
```

옵션: `--profile <폴더>` (설정·세션 저장 위치), `--size 1280x800`, `--timeout 30`, `--single-process` (웹 콘텐츠를 별도 프로세스 없이 실행), `--lean` (스레드·캐시 절약)

주요 단축키: Ctrl+K 커맨드 팔레트, Ctrl+Shift+F 집중 모드, Shift+클릭 링크 미리보기, Ctrl+D 즐겨찾기, Ctrl+T 새 탭, Ctrl+W 탭 닫기, Ctrl+L 주소 입력, Ctrl+Tab 다음 탭, Alt+←/→ 뒤로·앞으로 (macOS는 ⌘). 전체 목록은 [docs/phase1.md](docs/phase1.md) 3장

## 테스트

```sh
# 엔진 없이 빠르게 (수십 초)
cargo test -p eve-theme -p eve-memory -p eve-lifecycle -p eve-ui -p eve-shield -p eve-vault -p eve-net -p eve-ai
cargo test -p eve-engine --no-default-features

# 전체 (Servo 포함)
cargo test -p eve-app
```

## 라이선스

[MPL-2.0](https://www.mozilla.org/MPL/2.0/) (Servo와 같음)
