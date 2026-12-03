# DRM 사이트용 OS 엔진 탭 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 저작권 보호(DRM) 영상 사이트를 탭 하나만 OS 내장 엔진(Windows WebView2·macOS WKWebView)으로 열어, 돈 들이지 않고 합법적으로 재생한다.

**Architecture:** 새 크레이트 `eve-osweb`이 wry 0.58(Apache-2.0 OR MIT)로 Eve 창 안에 OS 웹뷰를 자식 창으로 띄운다. 크레이트는 CEF에 의존하지 않아 이 Linux 환경에서 Windows·macOS 대상으로 `cargo check`할 수 있다. 앱은 탭마다 "크롬 엔진(CEF) 또는 OS 엔진"을 갖고, OS 엔진 탭은 매 화면 페이지 자리에 웹뷰를 맞추되 떠 있는 UI가 겹치면 그만큼 비켜 준다 (설계 8: "이 탭에서는 그런 UI를 옆에 띄운다").

**Tech Stack:** Rust, wry 0.58.2 (WebView2·WKWebView), winit 0.30, egui 0.37, 기존 CEF 엔진

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` 8절 "동영상: 코덱과 저작권 보호(DRM)"

## Global Constraints

- 비용 없이: 유료 서명·계약·서비스 없음. OS 엔진은 애플·마이크로소프트의 재생 허가로 무료·합법
- 저작권 보호를 뚫거나 속이는 방법(서명 위조·보호 해제)은 쓰지 않는다
- 대상 OS: Windows·macOS. Linux는 OS 엔진 탭을 지원하지 않는다 (명령은 "이 OS에서는 쓸 수 없습니다" 알림)
- 바꾸는 것은 그 탭만. 다른 탭은 크롬 엔진 그대로
- 자동 전환: 사이트 목록(넷플릭스·디즈니+·티빙·웨이브·쿠팡플레이 등) + 크롬 엔진에서의 재생 거부 신호
- Windows WebView2에서 DRM이 안 되면 "엣지로 열기"(= 기본 브라우저로 열기) 버튼
- 사람이 직접 보지 않는다: OTT는 로그인 없이 확인할 수 있는 데까지(DRM 협상 성공 여부) 자동 확인, CI 숫자는 정보로만 기록
- 공개 저장소: `bash tools/check-public.sh` 통과, CI 실패 메일이 가지 않게 Windows·macOS 컴파일은 푸시 전에 교차 확인
- 모든 기능은 마우스와 키보드 둘 다로

## Review Focus

1. OS 엔진 탭에서 팔레트·다운로드·확장·AI 패널을 열 때 → 웹뷰가 패널을 가리지 않는다 (비켜 주거나, 남는 자리가 너무 작으면 잠시 숨김)
2. OS 엔진 탭을 닫거나 다른 탭·공간으로 갈 때 → 웹뷰가 남아 다른 탭 위에 그려지지 않는다 (숨김·해제)
3. 지원하지 않는 OS(Linux)·OS 웹뷰 생성 실패 → 앱이 멈추지 않고 크롬 엔진 탭 그대로, 알림 한 줄
4. 자동 전환이 되돌림과 싸우는 경우 → 사용자가 "크롬 엔진으로 되돌리기"를 하면 그 탭은 다시 자동 전환하지 않는다
5. 세션 복원 → OS 엔진 탭은 다음 실행에도 OS 엔진으로 열린다 (Linux에서는 크롬 엔진으로)

---

### Task 1: `eve-osweb` 크레이트

**Files:**
- Create: `crates/eve-osweb/{Cargo.toml,src/lib.rs,src/sites.rs,src/layout.rs,src/probe.rs,src/view.rs}`
- Create: `tools/check-targets.sh` (Windows·macOS 대상 `cargo check`, 가짜 C 컴파일러로 objc 도우미 처리)
- Modify: 루트 `Cargo.toml` (workspace 멤버·`wry = "0.58.2"`, Linux에서는 `default-features = false`로 webkit2gtk를 끌어오지 않는다), `docs/THIRD_PARTY.md`

**Interfaces:**
- Produces:
  - `sites::drm_site(host: &str) -> bool` — netflix.com, disneyplus.com, tving.com, wavve.com, coupangplay.com, primevideo.com, watcha.com, laftel.net, tv.apple.com, max.com, paramountplus.com와 그 하위 도메인
  - `layout::carve(page: Rect, covers: &[Rect]) -> Option<Rect>` — 겹치는 덮개를 피해 가장 넓게 남는 사각형. 남는 넓이가 페이지의 40% 미만이면 `None`(숨김). `Rect`는 이 크레이트의 `{x, y, w, h: f32}`
  - `probe::{PROBE_HTML, Probe, parse(&str) -> Option<Probe>}` — `Probe { playready: bool, widevine: bool, fairplay: bool }` (EME `requestMediaKeySystemAccess` 결과)
  - `view::supported() -> bool`, `OsView::open(window, data_dir, url, bounds) -> Result<OsView, String>`, 메서드 `load(url)`, `reload()`, `back()`, `forward()`, `set_bounds(Rect)`, `show(bool)`, `focus_parent()`, `take_events() -> Vec<OsEvent>`
  - `OsEvent { Title(String), Url(String), Loaded, NewWindow(String), Ipc(String) }`

- [ ] **Step 1: 실패하는 테스트** — `drm_site("www.netflix.com")`·`drm_site("netflix.com.evil.test") == false`; `carve`: 겹침 없음 → 그대로, 왼쪽 패널 → 패널 오른쪽 나머지, 가운데 큰 팔레트 → `None`; `parse(r#"{"playready":true,"widevine":false,"fairplay":false}"#)`
- [ ] **Step 2:** `cargo test -p eve-osweb` → 컴파일 실패
- [ ] **Step 3: 구현.** `view.rs`는 `cfg(any(windows, target_os = "macos"))`에서 wry, 그 밖은 `Err("이 OS에서는 쓸 수 없습니다")`. 사건은 `Rc<RefCell<Vec<OsEvent>>>`에 쌓는다 (wry 처리기는 주 스레드). 새 창 요청은 막고 `NewWindow`로 알린다
- [ ] **Step 4:** `cargo test -p eve-osweb` 통과, `bash tools/check-targets.sh` → Windows·macOS 둘 다 경고 없음
- [ ] **Step 5: Commit** `osweb: OS 엔진 웹뷰 크레이트 (WebView2·WKWebView)`

### Task 2: DRM 확인 모드와 CI 측정

**Files:**
- Modify: `crates/eve-app/src/cli.rs`·`main.rs` (`--os-probe`), `.github/workflows/ci.yml` (Windows·macOS 전체 빌드 잡에 단계 추가)

**Interfaces:**
- Consumes: `OsView::open`, `PROBE_HTML`, `probe::parse`, `OsEvent::Ipc`
- Produces: `eve --os-probe` → 창을 열고 OS 웹뷰에 `PROBE_HTML`을 띄워 결과를 `osweb: playready=… widevine=… fairplay=…`로 출력하고 끝낸다 (15초 안에 결과가 없으면 코드 1)

- [ ] **Step 1: 테스트** — cli 파싱 `--os-probe` → `Mode::OsProbe`, 다른 플래그와 함께 쓰면 오류
- [ ] **Step 2–4:** 구현, `cargo test -p eve-app cli`, Linux에서 `--os-probe`는 "이 OS에서는 쓸 수 없습니다"로 코드 2
- [ ] **Step 5:** CI: Windows·macOS에서 `--os-probe`를 돌려 결과를 잡 요약에 적는다. 웹뷰를 못 열면 실패, DRM 결과는 정보로만 (`continue-on-error` 아님: 웹뷰 생성 자체가 검사 대상)
- [ ] **Step 6: Commit** `app: OS 엔진 DRM 확인 모드와 CI 측정` → push dev → CI에서 결과를 읽고 ledger에 기록

### Task 3: OS 엔진 탭

**Files:**
- Create: `crates/eve-app/src/window/ostab.rs`
- Modify: `crates/eve-app/src/tabs.rs` (`Tab.os: Option<OsView>`, `Tab.no_auto_os: bool`), `window.rs` (매 화면 자리 맞추기·탭 전환·닫기·탐색 버튼·주소창·세션), `settings.rs` (세션의 `engine=os`, 설정 `os_engine_auto=true`), `hooks.rs` (재생 거부 신호), `crates/eve-ui/src/{command.rs,chrome.rs}` (명령·배지)

**Interfaces:**
- Consumes: Task 1 전부
- Produces:
  - 명령 `Command::OpenInOsEngine`, `Command::BackToChrome`, `Command::OpenInDefaultBrowser` (팔레트: "OS 엔진으로 열기 (DRM 영상)", "크롬 엔진으로 되돌리기", "기본 브라우저로 열기")
  - `Frame.os_engine: Option<&str>` — 지금 탭이 OS 엔진이면 엔진 이름("Edge"·"Safari"). 주소창 오른쪽 아이콘 줄에 작은 배지, 누르면 `BackToChrome`
  - `Browser::to_os(i)`, `Browser::to_chrome(i)`, `Browser::os_sync()` (매 화면: 보이는 OS 탭만 `carve`한 자리에 보이고 나머지는 숨김)
  - 재생 거부 신호: 크롬 엔진 페이지에 EME 거부를 콘솔로 알리는 스크립트를 넣고(`__eve:drm-denied`), 받으면 그 탭을 OS 엔진으로 (자동 켜짐, `no_auto_os`가 아닐 때)

- [ ] **Step 1: 실패하는 테스트** — `ostab::should_switch(host, auto, no_auto) -> bool`; 세션 줄 `engine=os` 읽기·쓰기; 팔레트에 세 명령(OS 엔진 탭이면 "되돌리기"만, 아니면 "열기"); 배지가 세 배치 모두에서 다른 버튼과 겹치지 않음
- [ ] **Step 2–4:** 구현·테스트 통과·`bash tools/check-targets.sh`·워크스페이스 clippy
- [ ] **Step 5: Commit** `app: DRM 사이트를 OS 엔진 탭으로`

### Task 4: 연기 시험·문서·main

**Files:**
- Modify: `window.rs` (연기 단계 `OsEngine`: 지원 OS에서만 `hello.html`을 OS 엔진 탭으로 열어 제목 사건을 10초 안에 받고 되돌리기 → "osweb ok", Linux는 "osweb skipped"), `README.md`, `CHANGELOG.md`, `docs/design.md`(배지·비켜 주기), `docs/video.md` 또는 해당 문서(DRM 확인 결과)

- [ ] **Step 1:** 연기 단계 구현, 이 환경에서 연기 시험 → "osweb skipped" 포함 모두 통과
- [ ] **Step 2:** 문서
- [ ] **Step 3: Commit** `app: OS 엔진 탭 연기 시험과 문서` → 공개 검사 → push dev → CI 녹색(Windows·macOS에서 "osweb ok") → main
