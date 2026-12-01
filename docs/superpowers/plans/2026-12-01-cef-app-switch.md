# 앱을 크롬 엔진으로 옮기기 (계획 2/2) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `eve-app`을 계획 1의 엔진 중립 API(`Engine`)와 CEF로 옮기고, 0.1.0의 기능(탭 수명 주기·광고 차단·사이트 꾸미기·비밀번호·AI·Peek·타일)을 모두 크롬 엔진 위에서 다시 동작시킨 뒤 Servo를 빼고, 세 OS의 설치 파일에 CEF를 넣어 `main`에 합친다.

**Architecture:** 앱의 화면 합성을 OpenGL(`egui_glow`)에서 wgpu(`egui-wgpu`)로 바꿔, CEF가 GPU 공유 텍스처로 준 화면(`Frame::Gpu(wgpu::Texture)`)을 복사 없이 egui 텍스처로 그린다. 앱과 엔진 사이에 `Pages`(탭↔페이지, 페이지 상태, 스크립트 결과 배달)를 두어 앱 로직을 `FakeEngine`으로 시험한다. 화면은 CEF 내부 타이머 대신 앱이 모니터 주사율에 맞춰 직접 부른다(external begin frame, `FrameDriver`).

**Tech Stack:** Rust 1.97, `cef` 158.0.0+158.0.6 (`accelerated_osr`, `build-util`), wgpu 30, `egui`/`egui-wgpu`/`egui-winit` 0.37, winit 0.30.13, GitHub Actions (무료 표준 러너).

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` (만드는 순서 2·3, 설계 8·9). 앞 계획: `docs/superpowers/plans/2026-12-01-cef-engine-foundation.md`

## Global Constraints

- 작업 브랜치는 `dev`. `main`에는 마지막 Task에서만 합친다. 그동안 `main`의 0.1.0(Servo)은 그대로 동작한다
- 올리는 모든 것은 `bash tools/check-public.sh`를 통과한다 (비밀값·개인정보·라이선스)
- 일부러 실패하는 커밋을 올리지 않는다 (CI 실패 메일이 사용자에게 간다). RED는 로컬에서 보고, GREEN을 올린다
- 화면 받기는 GPU 공유 텍스처가 기본. CPU 복사는 GPU가 없을 때만 (설계 8·9)
- 측정에서 크롬보다 나쁘면 다음 Task로 넘어가지 않는다 (설계 9): 탭 10개 메모리 ≤ 크롬, 영상 끊김 ≤ 크롬 + 1%p. 판정은 Windows·macOS (Linux는 보고만, 계획 1의 결정)
- 저작권 보호를 뚫거나 속이는 방법은 쓰지 않는다 (설계 8)
- 비용이 드는 서비스·러너·서명은 쓰지 않는다
- 0.1.0의 설정·테마·즐겨찾기·공간·세션·비밀번호 보관함·AI 설정·확장 파일은 형식을 바꾸지 않고 그대로 읽는다. 쿠키·로그인만 옮기지 않는다 (설계 "0.1.0에서 옮겨 오기")
- `main`에 합치는 조건: 계획 1 Task 1·8 완료 (코덱 CEF 릴리스, H.264를 포함한 측정 전부 통과) + 이 계획의 측정 통과 + CI 전부 초록

## Review Focus

1. **로그인 팝업**: 구글·카카오·네이버 로그인 창은 `window.open`으로 열리고 `window.opener`로 결과를 돌려준다. 팝업을 막고 주소만 새 탭으로 열면 로그인이 끝나지 않는다 → Task 2의 `new_page_keeps_opener`
2. **한글 입력(IME)**: 조합 중 글자가 페이지에 보이고, 확정·취소가 맞게 가야 한다. 빈 조합은 취소다 → Task 5의 `ime_preedit_commit_and_cancel`
3. **화면 배율이 다른 모니터로 창을 옮길 때(1.0 → 2.0)**: 페이지 텍스처 크기와 마우스 좌표(CSS 픽셀)가 함께 바뀌어야 한다 → Task 5의 `mouse_position_is_css_pixels`, Task 6의 `page_size_follows_scale`
4. **창 최소화·가려짐**: 화면을 부르지 않아야 한다(CPU 0). 다시 보이면 바로 그린다 → Task 3의 `paused_driver_is_never_due`, Task 6 스모크의 최소화 단계
5. **앱 종료 때 남는 프로세스**: 불러오는 중인 탭이 있어도 끄면 렌더러·GPU 프로세스가 모두 끝나야 한다 → Task 6 스모크의 `child processes after quit: 0`

---

## File Structure

| 파일 | 책임 |
|---|---|
| `crates/eve-engine/src/api.rs` | `PageEvent`에 `LoadStarted`·`LoadFinished`·`StatusText`·`NewPage`·`PopupBlocked`, `OpenKind`, `RequestInfo.page`, `Engine::set_dark`·`begin_frame` |
| `crates/eve-engine/src/frames.rs` | `FrameDriver`: 다음 화면을 부를 때 (활성: 주사율, 한가함: 100ms, 멈춤) |
| `crates/eve-engine/src/pump.rs` | `PumpClock::next_due`·`take_due` (앱 이벤트 루프용, 막지 않는 방식) |
| `crates/eve-engine/src/headless.rs` | probe와 `eve --screenshot`·`--measure`가 같이 쓰는 "열고·기다리고·찍고·재기" |
| `crates/eve-engine/src/cef_backend/*` | 위 API를 CEF로 (팝업은 OSR 브라우저로 만들어 opener 유지, 다크는 DevTools `Emulation.setEmulatedMedia`) |
| `crates/eve-app/src/window/pages.rs` | `Pages<E, R>`: 탭↔페이지, `PageState`, 이벤트 적용, 스크립트 결과 배달 |
| `crates/eve-app/src/window/input.rs` | winit 입력 → `InputEvent` (키 코드 표, IME, 좌표 변환). `keyutils.rs`를 대신한다 |
| `crates/eve-app/src/window/compose.rs` | `Frame` → egui 텍스처, 썸네일용 화면 읽기 |
| `crates/eve-app/src/window/hooks.rs` | 페이지에 넣는 스크립트·콘솔 신호·광고 차단 필터 (0.1.0 `Delegate`를 대신한다) |
| `crates/eve-app/src/window.rs` | 창·egui-wgpu·이벤트 루프·명령 (Servo 부분을 위 모듈로 옮긴다) |
| `crates/eve-app/src/bin/eve-helper.rs` | macOS 도우미 실행 파일 (`subprocess_dispatch`만) |
| `packaging/{linux,macos,windows}/*` | CEF 파일을 넣은 tar·`.app`·설치 파일 |
| `.github/workflows/ci.yml`, `bench.yml` | 패키지 스모크(3 OS), macOS 측정 |

---

### Task 1: egui 0.37로 올리기

**Files:** Modify: `Cargo.toml` (workspace deps), `crates/eve-ui/**`, `crates/eve-app/**` (API 이름 바뀐 곳만)

**Interfaces:** Produces: workspace `egui = "0.37"`, `egui-winit = "0.37"`, `egui_glow = "0.37"` (Task 6에서 `egui-wgpu = "0.37"`로 바뀜). 동작은 그대로

- [ ] **Step 1:** workspace의 egui 계열을 0.37로 바꾸고 `cargo check --workspace --all-targets` 오류를 고친다 (이름이 바뀐 API만 바꾸고 동작은 바꾸지 않는다)
- [ ] **Step 2:** `cargo test --workspace` → Expected: 이전과 같은 수의 시험이 모두 통과. `cargo clippy --workspace --all-targets -- -D warnings` 깨끗함
- [ ] **Step 3:** 0.1.0 화면 비교: `eve --screenshot`이 아니라 eve-ui의 기존 스냅샷/레이아웃 시험이 그대로 통과하는지 확인 (없으면 새 탭 대시보드를 그리는 `eve_ui` 시험 하나를 Step 1 전에 추가해 RED 없이 기준을 잡는다)
- [ ] **Step 4:** 커밋 `ui: egui 0.37 (wgpu 30과 맞는 버전)`

### Task 2: 엔진 API — 불러오기 단계, 상태 글, 새 페이지(팝업), 요청의 페이지

**Files:** Modify: `crates/eve-engine/src/api.rs`, `fake.rs`, `cef_backend/client.rs`, `cef_backend/mod.rs`; Test: `crates/eve-engine/tests/cef_smoke.rs`, `fake.rs` 시험

**Interfaces:**
- Produces:
  - `PageEvent::LoadStarted` (주 프레임이 새 문서를 시작함, CEF `OnLoadStart`), `PageEvent::LoadFinished { status: i32 }` (주 프레임 `OnLoadEnd`, HTTP 상태), `PageEvent::StatusText(Option<String>)` (`OnStatusMessage`, 링크에 올린 마우스)
  - `PageEvent::NewPage { page: PageId, url: String, kind: OpenKind }`: 엔진이 이미 만든 새 페이지(숨김, 여는 페이지와 같은 크기). 앱이 탭으로 받거나 `close_page`. `PopupRequested`는 지운다
  - `PageEvent::PopupBlocked { url: String }`: 사용자 동작 없는 `window.open`
  - `pub enum OpenKind { ForegroundTab, BackgroundTab, Window, Popup }` ← CEF `WindowOpenDisposition`: `NEW_FOREGROUND_TAB`→ForegroundTab, `NEW_BACKGROUND_TAB`→BackgroundTab, `NEW_WINDOW`(Shift+클릭)→Window, `NEW_POPUP`→Popup, 그 밖→ForegroundTab
  - `RequestInfo { page: PageId, url, top_url, kind }` (페이지별 차단 수를 세려고)
  - `PageEvent::Download { id: u32, name: String, received: u64, total: Option<u64>, state: DownloadState }`, `pub enum DownloadState { InProgress, Done(PathBuf), Failed }`, `CefConfig.download_dir: PathBuf` (기본 OS 다운로드 폴더). 묻지 않고 그 폴더에 저장하고(같은 이름이면 `이름 (1).확장자`), 진행을 알린다. 이어받기·관리 화면은 설계 5의 다운로드 단계
- Consumes: 계획 1의 `Engine`, `FakeEngine`, `cef_smoke` 시험 틀

- [ ] **Step 1: 실패하는 시험 (cef_smoke)**
  - `load_events_bracket_the_load`: `file://…/hello.html`을 열면 `LoadStarted`가 `LoadFinished{..}`보다 먼저, 둘 다 한 번씩
  - `status_text_follows_hovered_link`: 링크 위로 `MouseMove` → `StatusText(Some(href))`, 밖으로 → `StatusText(None)`
  - `link_with_target_blank_creates_new_page`: `<a target=_blank>`를 `MouseButton` 클릭 → `NewPage{kind: ForegroundTab, url}`; 새 페이지가 `LoadFinished`를 보낸다
  - `new_page_keeps_opener`: 새 페이지에서 `eval("window.opener !== null")` → `true`, 그리고 `window.opener.postMessage`로 여는 페이지의 제목이 바뀐다 (Review Focus 1)
  - `popup_without_gesture_is_blocked`: `eval("window.open('about:blank')")` → `PopupBlocked{url:"about:blank"}`, `NewPage` 없음
  - `request_info_names_its_page`: 필터가 받은 `RequestInfo.page`가 그 페이지
  - `download_link_saves_to_download_dir`: 로컬 서버의 `Content-Disposition: attachment` 응답 링크를 클릭 → `Download{state: Done(path)}`, 파일 내용이 같다; 같은 이름을 두 번 받으면 두 번째는 `name (1).ext`
- [ ] **Step 2:** `CEF_PATH=… cargo test -p eve-engine --features cef --test cef_smoke` → Expected: 새 7개 FAIL (컴파일 오류 포함), 기존 12개 PASS
- [ ] **Step 3:** 구현. 팝업: `on_before_popup`에서 사용자 동작이 없으면 `PopupBlocked`를 보내고 1(취소). 있으면 새 `PageId`를 만들어 `window_info`를 창 없는(OSR) 설정으로, `client`를 그 페이지의 `client(...)`로 채우고 0을 돌려줘 CEF가 opener를 유지한 채 만들게 한다; `on_after_created`에서 그 브라우저를 등록하고 `NewPage`를 보낸다. `FakeEngine`에는 `push_event`로 충분하다 (새 메서드 없음)
- [ ] **Step 4:** 같은 명령 → Expected: 19개 PASS. `cargo test -p eve-engine` (fake 시험) PASS
- [ ] **Step 5:** 커밋 `engine: 불러오기 단계·상태 글·opener를 지키는 새 페이지·팝업 차단 이벤트`

### Task 3: 엔진 API — 다크, 외부 화면 박자, 화면 읽기, probe 적용과 측정

**Files:** Create: `crates/eve-engine/src/frames.rs`; Modify: `api.rs`, `fake.rs`, `pump.rs`, `cef_backend/{mod,render,eval}.rs`, `examples/probe.rs`, `tools/bench/compare.py`(필요하면); Test: `frames.rs`·`pump.rs` 단위 시험, `cef_smoke.rs`

**Interfaces:**
- Produces:
  - `Engine::set_dark(&mut self, id: PageId, dark: bool)` — `prefers-color-scheme` (DevTools `Emulation.setEmulatedMedia`, features `[{name:"prefers-color-scheme", value:"dark"|"light"}]`)
  - `Engine::begin_frame(&mut self, id: PageId)` — `send_external_begin_frame`. `CefConfig.external_begin_frame: bool` (기본 `true`); `false`면 아무것도 안 함
  - `pub fn read_rgba(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Option<(Vec<u8>, u32, u32)>` (`cef_backend::render`, 썸네일용, RGBA, 한 줄 `width*4`)
  - `frames.rs`: `pub struct FrameDriver`, `pub const ACTIVE_FOR: Duration = 1s`, `pub const IDLE_EVERY: Duration = 100ms`; `FrameDriver::new(refresh_hz: f64)`, `activity(&mut self, now: Instant)` (새 화면·입력·불러오는 중·소리), `due(&mut self, now: Instant) -> bool` (참이면 지금 부르고 다음 시각을 잡는다), `next_at(&self) -> Option<Instant>`, `set_paused(&mut self, paused: bool)`, `set_refresh(&mut self, hz: f64)`
  - `pump.rs`: `PumpClock::next_due(&self) -> Option<Instant>`, `PumpClock::take_due(&self, now: Instant) -> bool` (지금 할 일이 있으면 참, 그 요청을 지운다). 기존 `wait`와 같은 `now`/`timer` 규칙
- Consumes: Task 2의 API

- [ ] **Step 1: 실패하는 시험**
  - frames: `active_driver_ticks_at_refresh_rate` (60Hz, `activity` 직후 16.6ms마다 `due`), `idle_driver_ticks_every_100ms` (`ACTIVE_FOR` 지난 뒤), `activity_returns_to_full_rate`, `paused_driver_is_never_due` (Review Focus 4), `refresh_change_applies_next_tick` (60 → 144Hz)
  - pump: `take_due_is_false_before_the_timer`, `take_due_true_for_immediate_then_false`, `next_due_reports_earliest_of_now_and_timer`
  - cef_smoke: `set_dark_changes_prefers_color_scheme` (`eval("matchMedia('(prefers-color-scheme: dark)').matches")` → true, 다시 false), `external_begin_frame_drives_frames` (박자 없이 1초 → `FrameReady` 0개, `begin_frame` 30번 → `FrameReady` ≥ 1), `read_rgba_matches_cpu_frame` (GPU 없는 시험 환경이면 건너뛰고 이유를 출력)
- [ ] **Step 2:** 단위 시험·스모크 실행 → Expected: 새 시험 FAIL
- [ ] **Step 3:** 구현. probe는 `FrameDriver::new(60.0)`으로 보이는 페이지에 `begin_frame`을 부르고, `PumpClock` 최대 대기를 33ms(CEF 권장값)로 되돌린다 — 계획 1에서 4ms가 필요했던 이유(CEF가 알리지 않은 다음 화면)를 외부 박자가 대신하기 때문. 이 가정은 Step 5의 측정으로 확인한다
- [ ] **Step 4:** 시험 PASS
- [ ] **Step 5: 측정** `gh api -X POST repos/mugummy/eve/actions/workflows/bench.yml/dispatches -f ref=dev` → Expected: Windows·Linux 모두 VP9 끊김 ≤ 크롬 + 1%p, 탭 10개 메모리 계획 1 결과와 같은 범위. 나빠지면 최대 대기를 4ms로 되돌려 다시 재고, 결과를 ledger에 `Ruling:`으로 남긴다
- [ ] **Step 6:** 커밋 `engine: 다크(prefers-color-scheme), 외부 화면 박자(FrameDriver), 화면 읽기`

### Task 4: `Pages` — 탭과 페이지 사이

**Files:** Create: `crates/eve-app/src/window/pages.rs` (시험 포함); Modify: `crates/eve-app/src/window.rs` (`mod pages;`만)

**Interfaces:**
- Produces:
  ```rust
  pub struct PageState { pub url: String, pub title: String, pub loading: bool, pub can_back: bool, pub can_forward: bool,
      pub cursor: CursorKind, pub status: Option<String>, pub audio: bool, pub fullscreen: bool, pub crashed: bool, pub blocked: u32 }
  pub struct Pages<E: Engine, R> { pub engine: E, .. }
  impl<E: Engine, R> Pages<E, R> {
      pub fn new(engine: E) -> Self;
      pub fn open(&mut self, tab: TabId, url: &str, size: (u32, u32), scale: f32) -> PageId;
      pub fn adopt(&mut self, tab: TabId, page: PageId);       // NewPage로 온 페이지를 탭에 붙인다
      pub fn close(&mut self, tab: TabId);                      // 페이지를 닫고 상태를 지운다
      pub fn page(&self, tab: TabId) -> Option<PageId>;
      pub fn tab_of(&self, page: PageId) -> Option<TabId>;
      pub fn state(&self, tab: TabId) -> Option<&PageState>;
      pub fn eval(&mut self, tab: TabId, js: &str, tag: R) -> bool; // 페이지가 없으면 false
      pub fn update(&mut self) -> Vec<(TabId, PageEvent)>;       // pump + 이벤트를 상태에 적용, 앱이 반응할 이벤트를 돌려준다
      pub fn take_replies(&mut self) -> Vec<(R, Result<serde_json::Value, String>)>;
  }
  ```
  `update`는 `NewPage`를 여는 페이지의 탭으로 돌려주고, 아직 붙지 않은 페이지의 이벤트는 `adopt`할 때까지 모아 둔다. `LoadStarted`는 `blocked`를 0으로, `Crashed`는 `crashed=true`, 다시 `open`하면 false
- Consumes: Task 2·3의 API, `FakeEngine`, `crate::tabs::TabId`

- [ ] **Step 1: 실패하는 시험** (`FakeEngine`으로): `events_update_page_state` (Url·Title·LoadState·Cursor·StatusText·AudioPlaying·Fullscreen이 `PageState`에), `replies_return_with_their_tags` (두 `eval`의 결과가 순서가 바뀌어 와도 각 태그로), `events_before_adoption_are_kept` (`NewPage` 뒤 새 페이지의 `TitleChanged`가 `adopt` 전에 와도 `adopt` 뒤 상태에 있다), `closed_tab_drops_late_events_and_replies`, `crashed_page_marks_tab_and_reopen_clears`, `load_started_resets_blocked_count`
- [ ] **Step 2:** `cargo test -p eve-app pages` → FAIL
- [ ] **Step 3:** 구현
- [ ] **Step 4:** PASS
- [ ] **Step 5:** 커밋 `app: Pages — 탭과 엔진 페이지 사이 (상태·이벤트·스크립트 결과)`

### Task 5: 입력 변환

**Files:** Create: `crates/eve-app/src/window/input.rs` (시험 포함)

**Interfaces:**
- Produces:
  - `pub fn mods_of(m: winit::keyboard::ModifiersState) -> Mods`
  - `pub fn to_css(p: PhysicalPosition<f64>, rect: egui::Rect, scale: f32) -> (f32, f32)` (창의 물리 픽셀 → 페이지의 CSS 픽셀, `rect`는 egui 논리 좌표의 콘텐츠 영역)
  - `pub fn key_events(e: &winit::event::KeyEvent, mods: Mods) -> Vec<InputEvent>` (누름: `Key{Down}` + 글자가 있으면 `Key{Char}`; 뗌: `Key{Up}`; `windows_key_code`는 `KeyCode` → VK 표, `native_key_code`는 OS 스캔 코드)
  - `pub fn wheel(delta: MouseScrollDelta, scale: f32) -> (f32, f32)` (줄 단위 1줄 = 40 CSS px, 크롬과 같게; 픽셀 단위는 `/scale`)
  - `pub fn ime(e: &winit::event::Ime) -> Option<InputEvent>` (`Preedit("",_)`→`ImeCancel`, `Preedit(t, Some((_, end)))`→`ImeSet{text, cursor: end를 글자 수로}`, `Commit(t)`→`ImeCommit`, `Enabled`/`Disabled`→None)
- Consumes: Task 2의 `InputEvent`, `Mods`

- [ ] **Step 1: 실패하는 시험**: `mouse_position_is_css_pixels` (scale 2.0, rect.min=(0,80): 물리 (200,360) → CSS (100,100); Review Focus 3), `letter_key_makes_down_and_char` (`KeyA`+"a" → VK 0x41 Down, Char 'a'), `enter_backspace_arrows_have_vk_codes` (0x0D, 0x08, 0x25–0x28), `ctrl_c_has_no_char_event`, `ime_preedit_commit_and_cancel` ("ㅎ"→"하"→"한" 조합 커서, 확정 "한", 빈 조합 → 취소; Review Focus 2), `wheel_lines_are_40px`
- [ ] **Step 2:** FAIL 확인
- [ ] **Step 3:** 구현 (`keyutils.rs`의 키 이름 표를 옮겨 쓰되 Servo 타입은 쓰지 않는다)
- [ ] **Step 4:** PASS
- [ ] **Step 5:** 커밋 `app: winit 입력 → 엔진 입력 (VK 코드·IME·CSS 좌표)`

### Task 6: 창을 CEF + egui-wgpu로 (핵심 브라우징)

**Files:** Create: `crates/eve-app/src/window/compose.rs`; Modify: `crates/eve-app/src/window.rs`, `main.rs`, `Cargo.toml` (`egui_glow` → `egui-wgpu = "0.37"`, `eve-engine` `features = ["cef"]`), `.github/workflows/ci.yml`; Delete: `crates/eve-app/src/keyutils.rs`

**Interfaces:**
- Produces:
  - `compose.rs`: `pub struct Compose`; `Compose::accept(&mut self, page: PageId, frame: Frame, renderer: &mut egui_wgpu::Renderer, device: &wgpu::Device, queue: &wgpu::Queue)`, `texture(&self, page) -> Option<(egui::TextureId, [u32; 2])>`, `forget(&mut self, page, renderer)`, `snapshot(&self, page, device, queue) -> Option<image::RgbaImage>`; `pub fn page_size(rect: egui::Rect, scale: f32) -> (u32, u32)` (물리 픽셀, `clamp_size`)
  - `window.rs`: `enum Reply { Probe(TabId), Agent(u64), Ignore }` (`Pages<CefEngine, Reply>`의 태그; Task 7·8이 쓴다)
  - `eve --smoke <주소>`: 창을 열어 그 주소를 불러오고, 페이지 화면이 합성된 첫 프레임의 콘텐츠 영역 픽셀이 한 가지 색이 아니면 `smoke ok WxH`를 출력; 이어서 창을 최소화했다가 되돌려 다시 그려지는지 보고, 종료 뒤 `child processes after quit: N`을 출력하고 N이 0이면 코드 0
- Consumes: Task 2–5 전부, `CefEngine::start/set_gpu/shutdown`, `subprocess_dispatch`

- [ ] **Step 1: 실패하는 시험**: compose `page_size_follows_scale` (같은 rect, scale 1.0 → 2.0이면 크기 2배; 0 → 1; Review Focus 3), `cpu_frame_becomes_texture_of_same_size` (wgpu 없이: `Frame::Cpu`를 `egui::ColorImage`로 바꾸는 `cpu_image(&Frame) -> Option<egui::ColorImage>`), `forget_removes_texture`
- [ ] **Step 2:** FAIL 확인
- [ ] **Step 3: 구현** — 순서대로, 각 단계 뒤 `cargo check -p eve-app`:
  1. `main`의 맨 처음 `if let Some(code) = cef_backend::subprocess_dispatch() { return ExitCode::from(code as u8) }`
  2. 창 표면을 wgpu로 (`present_mode` Fifo, 크기 0이면 다시 만들지 않음), `CefEngine::set_gpu(device, queue)`
  3. `Pages<CefEngine, Reply>`로 탭 열기·닫기·주소·제목·불러오기·뒤로·앞으로·새로 고침·멈춤, 커서, 상태 글
  4. 그리기: 보이는 모든 페이지(보는 탭, Peek, 타일)의 텍스처를 `egui::Image` + `corner_radius`로 (`clear_corners`의 GL 가위질을 대신함). 프레임마다 보이는 페이지에 `FrameDriver::due`면 `begin_frame`, 새 화면이 오면 `activity`, 최소화·가려짐이면 `set_paused(true)`, 모니터가 바뀌면 `set_refresh(모니터 주사율)`
  5. 이벤트 루프: 엔진의 깨우기 → `EventLoopProxy` 사용자 이벤트; `about_to_wait`에서 `take_due`면 `pages.update()`, `ControlFlow::WaitUntil(min(next_due, FrameDriver::next_at, 기존 타이머))`
  6. 입력은 Task 5 함수로, 보는 페이지(또는 Peek·타일 중 마우스 아래 페이지)로
  7. `NewPage`: `Window`(Shift+클릭) → Peek, `BackgroundTab` → 뒤 탭, 그 밖 → 앞 탭으로 `adopt`. `PopupBlocked` → 주소창 옆 표시는 계획 밖(설계 3의 UI 연결), 지금은 로그만. `Download` → 진행 중이면 상태 줄에 이름·퍼센트, 끝나면 "받음: 이름" 알림 (eve-ui의 기존 알림 모양)
  8. 종료: 모든 페이지 닫기 → `CefEngine::shutdown`
  9. CI: Linux에 `xvfb`·`mesa-vulkan-drivers`, Windows는 WARP로 `eve --smoke file://$PWD/tests/pages/hello.html` 단계 추가 (Linux는 sandbox 없이 루트 아닌 사용자로, CEF는 fetch.sh로)
- [ ] **Step 4:** `cargo test -p eve-app` PASS; 로컬 `xvfb-run -a target/debug/eve --smoke file://$PWD/tests/pages/hello.html` → Expected: `smoke ok …`, `child processes after quit: 0`, 코드 0
- [ ] **Step 5:** 커밋 `app: 창을 크롬 엔진 + wgpu로 (탭·탐색·입력·Peek·타일·외부 화면 박자)`, 푸시 후 CI 스모크(Linux·Windows) 초록 확인

### Task 7: 페이지 스크립트·신호·광고 차단·비밀번호·AI (0.1.0 `Delegate` 옮기기)

**Files:** Create: `crates/eve-app/src/window/hooks.rs` (시험 포함); Modify: `window.rs`, `window/agent.rs`

**Interfaces:**
- Produces:
  - `pub fn shield_filter(shield: Arc<RwLock<Shield>>, blocked: Arc<Mutex<HashMap<PageId, u32>>>) -> RequestFilter` (`ResourceKind::Document`는 막지 않는다; 막으면 그 페이지 수 +1)
  - `pub enum ConsoleAction { Debug(String), Collected { classes: Vec<String>, ids: Vec<String> }, Login(LoginSignal), Ignore }`, `pub fn console_action(text: &str, debug: bool) -> ConsoleAction` (0.1.0 `show_console_message`와 같은 규칙: 로그인 신호는 절대 출력하지 않는다)
  - `pub fn scripts_for(url: &str, phase: LoadPhase, ctx: &HookCtx) -> Vec<String>`, `pub enum LoadPhase { Started, Finished }`, `pub struct HookCtx<'a> { shield: &'a Shield, sites: &'a Sites, web_dark: bool, watch_logins: bool, exts: &'a [Extension] }` (http(s)만; Started = 0.1.0 `HeadParsed`, Finished = `Complete` + 광고 차단 `COLLECT_JS`)
  - 다크: 탭의 `LoadStarted`와 설정이 바뀔 때 `engine.set_dark(page, dark_for(...))` + `dark_js`
  - 방문 기록: `LoadFinished`에서 (주소, 제목)
  - `agent.rs`: `js_slot`을 `Pages::eval(tab, js, Reply::Agent(n))`로, `load_status()`를 `PageState.loading`으로
- Consumes: Task 4 `Pages`, Task 2 `RequestInfo.page`, 0.1.0의 `eve_shield`·`site`·`eve_ai::ext`

- [ ] **Step 1: 실패하는 시험**: `filter_blocks_ad_but_not_document_and_counts_per_page`, `console_debug_only_when_enabled_and_login_never_printed`, `collected_message_becomes_generic_css_request`, `scripts_only_for_http_pages`, `finished_phase_adds_collect_js_when_shield_active`, `dark_follows_site_exception_over_global`
- [ ] **Step 2:** FAIL 확인
- [ ] **Step 3:** 구현하고 `window.rs`에 연결 (방패 숫자·사이트 꾸미기 창·비밀번호 저장/채우기 메뉴·AI 채팅/에이전트가 0.1.0과 같게)
- [ ] **Step 4:** `cargo test -p eve-app` PASS; 스모크에 `--smoke-hooks` 단계: `tests/pages/ads.html`(로컬 서버, 알려진 광고 주소 요청 포함)을 열어 방패 수 ≥ 1, 다크 켠 뒤 `matchMedia` 참 → 출력 `hooks ok`
- [ ] **Step 5:** 커밋 `app: 페이지 스크립트·콘솔 신호·광고 차단·다크·비밀번호·AI를 크롬 엔진으로`

### Task 8: 탭 수명 주기 (재우기·깨우기·메모리 창)

**Files:** Modify: `crates/eve-app/src/tabs.rs`, `window.rs`; Test: `tabs.rs` 시험

**Interfaces:**
- Produces:
  - `Tab.page: Option<PageId>` (0.1.0의 `wv: Option<WebView>`를 대신; 없으면 잠든 탭), `Tab::awake(id, page)`, `refresh_from(&mut self, s: &PageState)`
  - `PROBE_JS` 결과에 5번째 값 JS 힙(바이트, `performance.memory.usedJSHeapSize`, 정밀 값을 위해 CEF 스위치 `--enable-precise-memory-info`), `Probe.heap: u64`
  - `encode_thumb(img: &image::RgbaImage) -> Option<Vec<u8>>` (Servo 타입 대신 `image` 크레이트)
  - 재우기: `compose.snapshot` → `encode_thumb` → `pages.close`; 깨우기: 썸네일을 먼저 보이고 `pages.open`, `LoadFinished`에서 `scroll_js`
  - 메모리 창: 전체는 `eve_engine::procs::process_tree(현재 pid)`의 합, 탭별은 `Probe.heap` ("JS 메모리"로 표시)
  - 재우지 않는 탭: `PageState.audio`, `Probe.form`, 고정 탭, `PageState.fullscreen`
- Consumes: Task 4, 6

- [ ] **Step 1: 실패하는 시험**: `probe_parsing_reads_heap` (`"1,0,0,1200,52428800"` → heap 50MiB; 4개 값(이전 형식)도 heap 0으로 읽는다), `thumbnail_round_trip`·`blank_screens_are_not_saved`를 `image::RgbaImage`로, `audio_or_fullscreen_tab_is_never_slept` (lifecycle guards 계산 함수 `guards_of(&PageState, &Probe, pinned) -> Guards`)
- [ ] **Step 2:** FAIL 확인
- [ ] **Step 3:** 구현
- [ ] **Step 4:** PASS; 스모크 `--smoke-sleep`: 탭 2개 열고 첫 탭을 재운 뒤 프로세스 트리 메모리가 줄고(렌더러 수 감소), 깨우면 같은 주소·스크롤 → `sleep ok`
- [ ] **Step 5:** 커밋 `app: 탭 수명 주기를 크롬 엔진으로 (썸네일·스크롤 복원·메모리 창)`

### Task 9: 명령줄 도구를 CEF로, Servo 빼기

**Files:** Create: `crates/eve-engine/src/headless.rs`; Modify: `examples/probe.rs`, `crates/eve-app/src/{main,cli}.rs`, `crates/eve-engine/{Cargo.toml,src/lib.rs}`, `Cargo.toml`, `deny.toml`, `tools/third_party.py` 결과, 문서의 Servo 언급; Delete: `crates/eve-engine/src/servo_backend.rs`

**Interfaces:**
- Produces:
  - `headless.rs`: `pub fn open_and_wait(engine: &mut CefEngine, clock: &PumpClock, urls: &[String], size: (u32,u32), settle: Duration, until_title: Option<&str>) -> Vec<PageId>`, `pub fn screenshot(engine, clock, url, size, timeout) -> Result<image::RgbaImage, String>`. probe와 `eve`가 같이 쓴다
  - `eve --screenshot out.png [--size WxH] [--timeout S] 주소`, `eve --measure [--size] 주소` (프로세스 종류별 비공유 메모리, `procs::process_tree`). `--single-process`·`--lean`·`--report`는 지운다 (도움말에서도)
  - `cli::DEFAULT_URL`은 새 탭(대시보드)
  - `eve-engine`의 기본 기능 `["cef"]`; `servo`, `servo-base`, `euclid`, `rustls`, `tracing`, `dpi` 의존성과 `EngineOptions`·`ProcessModel`·`MemoryProfile`·`CaptureRequest`·`MemoryEntry`·`summarize`·`by_url` 삭제
- Consumes: Task 3 probe 코드, Task 6–8의 앱

- [ ] **Step 1: 실패하는 시험**: `cli` 시험 `removed_servo_flags_are_errors` (`--lean` → 오류 메시지), `screenshot_args_parse` (기존 시험을 새 옵션으로)
- [ ] **Step 2:** FAIL 확인
- [ ] **Step 3:** 구현하고 Servo 코드·의존성 삭제
- [ ] **Step 4:** `cargo tree -i servo` → Expected: "package ID specification `servo` did not match any packages"; `cargo test --workspace` PASS; `xvfb-run -a target/debug/eve --screenshot /tmp/x.png file://$PWD/tests/pages/hello.html` → PNG가 한 가지 색이 아님; `cargo deny check` 통과; `python3 tools/third_party.py`로 라이선스 목록 갱신(CEF BSD, Chromium `credits`)
- [ ] **Step 5:** 커밋 `engine: Servo를 빼고 명령줄 도구도 크롬 엔진으로`

### Task 10: 설치 파일에 CEF 넣기 (Windows·macOS·Linux) + 패키지 스모크

**Files:** Create: `crates/eve-app/src/bin/eve-helper.rs`, `packaging/linux/install-sandbox.sh`; Modify: `crates/eve-app/Cargo.toml` (`[package.metadata.cef.bundle] helper_name = "eve-helper"`), `packaging/macos/{Info.plist,make-dmg.sh}`, `packaging/windows/eve.iss`, `packaging/linux/make-tar.sh`, `.github/workflows/ci.yml`

**Interfaces:**
- Produces:
  - Windows: `eve.exe` 옆에 CEF_PATH의 실행 파일들(`libcef.dll`, `chrome_elf.dll`, `*.pak`, `icudtl.dat`, `v8_context_snapshot.bin`, `locales\`, `libEGL.dll`, `libGLESv2.dll`, `vk_swiftshader*`, `d3dcompiler_47.dll` 등 — 헤더·`cmake`·`libcef_dll`은 빼고 전부)
  - macOS: `Eve.app` = `cef::build_util::mac::bundle`로 `Contents/Frameworks/Chromium Embedded Framework.framework`와 도우미 4종(`Eve Helper`, `(GPU)`, `(Renderer)`, `(Plugin)`), `Info.plist`에 기존 키 + `NSAppSleepDisabled = true` (App Nap이 화면 박자·펌프를 늦추지 않게, 계획 1에서 미룬 macOS 타이머 문제)
  - Linux tar: `eve`, CEF 파일, `chrome-sandbox`, `install-sandbox.sh`(`sudo chown root:root chrome-sandbox && sudo chmod 4755 chrome-sandbox`). 샌드박스(사용자 네임스페이스 또는 setuid)를 쓸 수 없으면 Eve는 샌드박스를 끄고 돌지 않고, 이유와 `install-sandbox.sh` 안내를 출력하고 끝낸다
  - CI 작업 `패키지 (os)`: 릴리스 빌드 → 패키지 → 패키지 안의 실행 파일로 `--screenshot`(한 가지 색이 아님)과 `--smoke` → 산출물 올리기
- Consumes: Task 9의 `--screenshot`·`--smoke`

- [ ] **Step 1: 실패하는 시험**: `sandbox_message_names_install_script` (Linux에서 샌드박스 확인 결과가 불가일 때의 안내 문구 함수 `sandbox_help(dir: &Path) -> String`가 `install-sandbox.sh`의 경로를 담는다)
- [ ] **Step 2:** FAIL 확인
- [ ] **Step 3:** 구현
- [ ] **Step 4:** PASS; 로컬 `bash packaging/linux/make-tar.sh` → 풀어서 `--screenshot` 성공; 푸시 후 CI `패키지` 3 OS 초록
- [ ] **Step 5:** 커밋 `packaging: 설치 파일에 크롬 엔진 넣기 (Windows·macOS 번들·Linux 샌드박스)`

### Task 11: macOS 측정

**Files:** Modify: `.github/workflows/bench.yml`, `tools/bench/compare.py` (필요하면), `docs/bench/README.md`

**Interfaces:** Consumes: Task 10의 macOS 번들 방식(probe도 같은 방법으로 `Probe.app`으로 묶는다)

- [ ] **Step 1:** bench 행렬에 `macos-latest`(arm64, `macosarm64` CEF, Chrome for Testing `mac-arm64`) 추가, probe를 번들로 묶어 실행
- [ ] **Step 2:** 측정 실행 → Expected: macOS·Windows 판정 통과 (메모리·VP9; H.264는 계획 1 Task 1의 코덱 릴리스가 있으면 함께)
- [ ] **Step 3:** `docs/bench/README.md`에 macOS 결과와 방법 추가, 커밋 `bench: macOS도 크롬과 나란히`

### Task 12: 0.1.0에서 넘어오기, 문서, `main`에 합치기

**Files:** Modify: `crates/eve-app/src/settings.rs`, `window.rs`(한 번 보이는 안내), `CHANGELOG.md`, `README.md`, `docs/architecture.md`, 버전(`Cargo.toml` workspace `0.2.0`)

**Interfaces:**
- Produces: `Settings.engine_notice_shown: bool` (파일 키 `engine_notice=1`; 0.1.0 파일에는 없으므로 false). false면 첫 실행에 "엔진이 바뀌어 사이트에 한 번 다시 로그인해야 합니다" 띠를 한 번 보이고 저장. CEF 프로필은 `<프로필>/engine`
- Consumes: 전부

- [ ] **Step 1: 실패하는 시험**: `old_settings_file_shows_engine_notice_once` (0.1.0 형식 파일 → false, 저장 후 다시 읽으면 true), `old_files_still_load` (0.1.0의 설정·공간·세션 예시 파일이 그대로 읽힌다)
- [ ] **Step 2:** FAIL 확인 → 구현 → PASS
- [ ] **Step 3:** 문서: CHANGELOG 0.2.0(엔진 교체, 코덱, 메모리·영상 측정 결과), README의 엔진·빌드 방법, 라이선스
- [ ] **Step 4:** 합치는 조건 확인 (Global Constraints 마지막 줄): 측정 실행 결과 링크, CI 초록, `bash tools/check-public.sh` 통과
- [ ] **Step 5:** superpowers:finishing-a-development-branch로 `dev` → `main` 합치기 (사용자가 미리 허락: "메인 브랜치에 올리고 너가 알아서"), 태그는 만들지 않는다 (릴리스는 사용자가 공개로 바꾼 뒤)
