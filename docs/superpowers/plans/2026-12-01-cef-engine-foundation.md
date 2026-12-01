# 크롬 엔진 기반 (계획 1/2) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 코덱이 들어간 크롬 엔진(CEF)을 우리 CI에서 직접 빌드하고, `eve-engine`에 엔진 중립 API와 CEF 백엔드를 만들어, 화면 없이 페이지를 열고·그리고·측정할 수 있게 한다. 크롬과 나란히 메모리·영상 성능을 재는 측정 도구까지.

**Architecture:** `eve-engine`이 엔진 중립 API(`Engine` 트레이트, `PageEvent`, `InputEvent`, `Frame`)를 정의하고, `cef_backend`가 `cef` 크레이트로 그것을 구현한다. 화면은 CEF 가속 오프스크린 렌더링(GPU 공유 텍스처 → wgpu 텍스처)으로 받고, GPU가 없으면 소프트웨어 프레임(RGBA)으로 받는다. 시험용 `FakeEngine`으로 앱 쪽 로직을 엔진 없이 시험한다. 이 계획은 `eve-app`을 건드리지 않는다 (계획 2에서 옮긴다).

**Tech Stack:** Rust 1.97, `cef` 158.0.0+158.0.6 (`accelerated_osr` 기능, wgpu 30), `egui`/`egui-wgpu` 0.36 (wgpu 30), `serde_json`, `sysinfo`, GitHub Actions (무료 표준 러너, 공개 저장소).

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md`

## Global Constraints

- 작업 브랜치는 `dev`. `main`의 0.1.0(Servo)은 이 계획 동안 건드리지 않는다
- 올리는 모든 것은 `bash tools/check-public.sh`를 통과한다 (비밀값·개인정보·라이선스)
- 외부 GitHub 액션은 커밋 해시로 고정, `persist-credentials: false`, 기본 권한 `contents: read` (현재 `ci.yml`과 같은 규칙)
- CEF 버전은 `cef` 크레이트 158.0.0+158.0.6에 맞춘다: CEF `158.0.6`, Chromium `158.0.8127.89` 계열
- 코덱 빌드의 GN 인자: `is_official_build=true proprietary_codecs=true ffmpeg_branding=Chrome symbol_level=0`
- 화면 받기는 GPU 공유 텍스처가 기본. CPU 복사(소프트웨어 OSR)는 GPU가 없을 때만 (설계 8·9: 4K60 렉 방지)
- 비용이 드는 서비스·러너는 쓰지 않는다 (사용자: "난 돈 안 쓸거고")
- 크롬 내장 기능 끄기 (설계 2-4): `CefConfig::extra_switches` 기본값 `--disable-features=OptimizationHints,Translate,MediaRouter,SpareRendererForSitePerProcess,Prerender2,SpeculationRulesPrefetchFuture` 와 `--disable-background-networking`. 단 `--disable-component-update`는 넣지 않는다 (Widevine이 컴포넌트로 온다)
- 측정 결과에서 "크롬보다 나쁨"이면 계획 2로 넘어가지 않는다 (설계 9)

## Review Focus

1. **CEF 하위 프로세스**: CEF는 같은 실행 파일을 렌더러·GPU 프로세스로 다시 실행한다. `main`의 맨 처음에 하위 프로세스 분기를 하지 않으면 창이 무한히 뜨거나 바로 죽는다 → Task 4의 `subprocess_dispatch_returns_none_for_browser_process` 시험
2. **같은 페이지에 겹친 평가 요청**: 스크립트 실행을 여러 개 동시에 보내면 결과가 뒤섞이면 안 된다 → Task 4의 `eval_results_match_their_tickets`
3. **창 크기가 0이 될 때(최소화)**: CEF에 0×0을 주면 멈추거나 경고를 쏟는다 → Task 3의 `resize_clamps_zero_to_one`, Task 4에서 같은 값 사용
4. **GPU가 없는 컴퓨터·CI**: 가속 화면이 실패하면 소프트웨어 화면으로 내려가야 하고, 검은 화면이면 안 된다 → Task 5의 `software_fallback_frame_is_not_blank`
5. **엔진이 종료되지 않는 하위 프로세스**: 탭을 닫거나 앱을 끌 때 렌더러 프로세스가 남으면 메모리 측정이 틀어지고 사용자 메모리가 샌다 → Task 6의 `closing_page_ends_its_renderer`

---

## File Structure

| 파일 | 책임 |
|---|---|
| `.github/workflows/cef-codecs.yml` | 코덱 CEF를 OS별로 여러 작업에 이어서 빌드, 저장소 릴리스로 올림 (수동 실행) |
| `tools/cef/cef-build.sh` | 빌드 단계(준비·받기·ninja 이어서·묶기). bottreas-cef(MIT)를 고쳐 씀, 머리글에 출처 |
| `tools/cef/fetch.sh` | 우리 릴리스에서 코덱 CEF를 받아 SHA-256 확인 후 풀고 `archive.json`을 만들어 `CEF_PATH`로 쓰게 함 |
| `crates/eve-engine/src/api.rs` | 엔진 중립 API: `PageId`, `InputEvent`, `PageEvent`, `Frame`, `EvalTicket`, `RequestInfo`, `RequestVerdict`, `Engine` 트레이트 |
| `crates/eve-engine/src/fake.rs` | `FakeEngine`: 시험용 엔진 (명령 기록, 이벤트 주입) |
| `crates/eve-engine/src/cef_backend/mod.rs` | 초기화·종료·하위 프로세스 분기·메시지 펌프·`CefEngine` |
| `crates/eve-engine/src/cef_backend/client.rs` | CEF 핸들러들(표시·로드·생명주기·리소스 요청·콘솔·커서) → `PageEvent` |
| `crates/eve-engine/src/cef_backend/render.rs` | `on_paint`·`on_accelerated_paint` → `Frame` |
| `crates/eve-engine/src/cef_backend/eval.rs` | DevTools `Runtime.evaluate`로 스크립트 실행·결과 |
| `crates/eve-engine/src/cef_backend/input.rs` | `InputEvent` → CEF 마우스·키·IME 이벤트 |
| `crates/eve-engine/src/procs.rs` | 하위 프로세스 목록과 메모리(PSS/사설 메모리) |
| `crates/eve-engine/examples/probe.rs` | 화면 없는 도구: 스크린샷, 메모리, 영상 지표 (CI 측정용) |
| `tests/pages/video.html` | 영상 지표 페이지 (`getVideoPlaybackQuality`, 첫 프레임 시간) |
| `tools/bench/compare.py` | 크롬과 Eve(CEF)와 0.1.0을 같은 페이지로 재서 표로 |
| `.github/workflows/bench.yml` | 측정 (수동·매주), 결과를 `docs/bench/`에 남김 |

`servo_backend.rs`와 Servo 의존성은 계획 2에서 앱을 옮긴 뒤 뺀다. 이 계획 동안 `eve-engine`은 `servo`(기존)와 `cef`(새) 두 기능을 갖는다.

---

### Task 1: 코덱 CEF를 우리 CI에서 빌드

**Files:**
- Create: `.github/workflows/cef-codecs.yml`, `tools/cef/cef-build.sh`
- Modify: `docs/THIRD_PARTY.md` (맨 아래 "빌드 도구" 절: bottreas-cef MIT, 저작권 줄 그대로)

**Interfaces:**
- Produces: 저장소 릴리스 태그 `cef-158.0.6-codecs`, 자산 이름 `cef-158.0.6-{linux64,windows64,macosarm64}-minimal-codecs.tar.bz2` 와 각각의 `.sha256`, `args.gn`

- [ ] **Step 1: `tools/cef/cef-build.sh` 작성**: bottreas-cef `scripts/cef-build.sh`(MIT)를 가져와 플랫폼에 `linux64`(`--x64-build`, `Release_GN_x64`) 추가. 하위 명령 `prepare | fetch | build | distrib | save | restore` 유지. 머리글 3줄: 원본 주소, MIT, 바꾼 점
- [ ] **Step 2: `cef-codecs.yml` 작성**: `workflow_dispatch` 입력 `cef_version`(기본 `158.0.6+g23f1736+chromium-158.0.8127.89`), `platforms`(기본 `linux64,windows64,macosarm64`). 플랫폼마다 `build-01`…`build-08` 이어 달리기(각 360분, 앞 작업의 상태를 아티팩트로 넘김), 마지막에 `publish` 작업이 `contents: write`로 릴리스를 만든다. 러너: `ubuntu-24.04`, `windows-2025`, `macos-15`
- [ ] **Step 3: 로컬 검사**: `bash -n tools/cef/cef-build.sh` 와 `python3 -c "import yaml;yaml.safe_load(open('.github/workflows/cef-codecs.yml'))"` → 오류 없음
- [ ] **Step 4: CI에서 실행**: `gh api -X POST repos/mugummy/eve/actions/workflows/cef-codecs.yml/dispatches -f ref=dev` → 작업 이어 달리기 확인. 기대: 플랫폼마다 2~3개 작업 안에 끝나고 릴리스 `cef-158.0.6-codecs`에 자산 3×3개
- [ ] **Step 5: 결과 확인**: 받은 `args.gn`에 `proprietary_codecs = true`, `ffmpeg_branding = "Chrome"` 이 있다
- [ ] **Step 6: 커밋** `ci: 코덱 포함 CEF 빌드 (bottreas-cef 방식, MIT)`

### Task 2: 코덱 CEF 받기와 `CEF_PATH`

**Files:**
- Create: `tools/cef/fetch.sh`
- Modify: `.github/workflows/ci.yml` (CEF 캐시 단계: 키 `cef-158.0.6-<platform>-codecs`)

**Interfaces:**
- Consumes: Task 1의 릴리스 자산 이름
- Produces: `tools/cef/fetch.sh <platform> <dest>` → `<dest>/cef-158.0.6-<platform>/` (풀린 배포판 + `archive.json`), 표준 출력 마지막 줄 `CEF_PATH=<경로>`. 환경 `EVE_CEF_OFFICIAL=1`이면 공식(코덱 없음) 배포판을 쓰도록 `CEF_PATH`를 비워 출력

- [ ] **Step 1: 실패하는 확인 만들기**: `tools/cef/fetch.sh linux64 /tmp/cefx` 를 `.sha256`을 일부러 틀린 값으로 바꾼 가짜 릴리스 주소(`EVE_CEF_URL`로 바꿀 수 있게)로 돌리면 종료 코드 1, 메시지 `SHA-256이 맞지 않습니다`
- [ ] **Step 2: `fetch.sh` 작성**: 받기 → `sha256sum -c`(macOS는 `shasum -a 256 -c`) → 풀기 → `archive.json` 작성 `{"type":"minimal","name":"cef_binary_158.0.6+g23f1736+chromium-158.0.8127.89_<platform>_minimal.tar.bz2","sha1":""}` (cef-dll-sys `check_archive_json`가 이름의 버전만 본다)
- [ ] **Step 3: 확인**: 진짜 릴리스로 `fetch.sh linux64 /tmp/cefx` → 마지막 줄 `CEF_PATH=/tmp/cefx/cef-158.0.6-linux64`, 그 폴더에 `Release/libcef.so`, `archive.json`
- [ ] **Step 4: 커밋** `tools: 코덱 CEF 받기 (SHA-256 확인)`

### Task 3: 엔진 중립 API와 `FakeEngine`

**Files:**
- Create: `crates/eve-engine/src/api.rs`, `crates/eve-engine/src/fake.rs`
- Modify: `crates/eve-engine/src/lib.rs` (`pub mod api; pub mod fake;` 와 `pub use api::*;`), `crates/eve-engine/Cargo.toml` (`serde_json` 추가)
- Test: `crates/eve-engine/src/fake.rs` 안의 `#[cfg(test)]`

**Interfaces:**
- Produces (`api.rs`):
  - `pub struct PageId(pub u64)` (Copy, Eq, Hash, Debug)
  - `pub struct EvalTicket(pub u64)` (Copy, Eq, Hash, Debug)
  - `pub struct Mods { pub shift: bool, pub ctrl: bool, pub alt: bool, pub meta: bool }` (Default)
  - `pub enum MouseButton { Left, Middle, Right }`
  - `pub enum KeyKind { Down, Up, Char }`
  - `pub enum InputEvent { MouseMove { x: f32, y: f32, mods: Mods }, MouseLeave, MouseButton { x: f32, y: f32, button: MouseButton, down: bool, clicks: u8, mods: Mods }, Wheel { x: f32, y: f32, dx: f32, dy: f32, mods: Mods }, Key { kind: KeyKind, windows_key_code: i32, native_key_code: i32, character: Option<char>, mods: Mods }, ImeSet { text: String, cursor: u32 }, ImeCommit(String), ImeCancel, Focus(bool) }`
  - `pub enum CursorKind { Default, Pointer, Text, Wait, Move, ResizeEw, ResizeNs, NotAllowed, Grab, Grabbing, Crosshair, Help }`
  - `pub enum ConsoleLevel { Debug, Info, Warn, Error }`
  - `pub enum PageEvent { UrlChanged(String), TitleChanged(String), LoadState { loading: bool, can_back: bool, can_forward: bool }, Cursor(CursorKind), Console { level: ConsoleLevel, text: String }, PopupRequested { url: String, user_gesture: bool }, AudioPlaying(bool), Fullscreen(bool), Crashed, Closed, FrameReady }`
  - `pub enum Frame { Gpu(wgpu::Texture), Cpu { rgba: Vec<u8>, width: u32, height: u32 } }` (cef 기능일 때만 `Gpu`, `#[cfg(feature = "cef")]`)
  - `pub struct RequestInfo { pub url: String, pub top_url: String, pub kind: ResourceKind }`, `pub enum ResourceKind { Document, Script, Image, Stylesheet, Media, Xhr, Font, Other }`, `pub enum RequestVerdict { Allow, Block }`
  - `pub type RequestFilter = std::sync::Arc<dyn Fn(&RequestInfo) -> RequestVerdict + Send + Sync>`
  - `pub fn clamp_size(w: u32, h: u32) -> (u32, u32)` → 각각 최소 1
  - `pub trait Engine { fn create_page(&mut self, url: &str, size: (u32, u32), scale: f32) -> PageId; fn close_page(&mut self, id: PageId); fn load(&mut self, id: PageId, url: &str); fn back(&mut self, id: PageId); fn forward(&mut self, id: PageId); fn reload(&mut self, id: PageId); fn stop(&mut self, id: PageId); fn resize(&mut self, id: PageId, size: (u32, u32), scale: f32); fn set_visible(&mut self, id: PageId, visible: bool); fn set_muted(&mut self, id: PageId, muted: bool); fn send_input(&mut self, id: PageId, ev: InputEvent); fn eval(&mut self, id: PageId, js: &str) -> EvalTicket; fn set_request_filter(&mut self, f: RequestFilter); fn pump(&mut self); fn drain_events(&mut self) -> Vec<(PageId, PageEvent)>; fn drain_evals(&mut self) -> Vec<(EvalTicket, Result<serde_json::Value, String>)>; fn take_frame(&mut self, id: PageId) -> Option<Frame>; }`
- Produces (`fake.rs`): `pub struct FakeEngine { pub calls: Vec<String> }`, `impl Engine for FakeEngine`, `pub fn push_event(&mut self, id: PageId, ev: PageEvent)`, `pub fn resolve_eval(&mut self, t: EvalTicket, v: Result<serde_json::Value, String>)`

- [ ] **Step 1: 실패하는 시험 쓰기**

```rust
#[test] fn create_page_returns_distinct_ids() { let mut e = FakeEngine::default(); let a = e.create_page("about:blank", (800, 600), 1.0); let b = e.create_page("about:blank", (800, 600), 1.0); assert_ne!(a, b); }
#[test] fn resize_clamps_zero_to_one() { assert_eq!(clamp_size(0, 0), (1, 1)); assert_eq!(clamp_size(1280, 0), (1280, 1)); }
#[test] fn events_drain_once() { let mut e = FakeEngine::default(); let p = e.create_page("x", (1, 1), 1.0); e.push_event(p, PageEvent::TitleChanged("t".into())); assert_eq!(e.drain_events().len(), 1); assert!(e.drain_events().is_empty()); }
#[test] fn eval_tickets_are_unique_and_resolve() { let mut e = FakeEngine::default(); let p = e.create_page("x", (1, 1), 1.0); let t1 = e.eval(p, "1"); let t2 = e.eval(p, "2"); assert_ne!(t1, t2); e.resolve_eval(t2, Ok(serde_json::json!(2))); let r = e.drain_evals(); assert_eq!(r, vec![(t2, Ok(serde_json::json!(2)))]); }
#[test] fn calls_are_recorded_in_order() { let mut e = FakeEngine::default(); let p = e.create_page("a", (1, 1), 1.0); e.load(p, "b"); e.back(p); assert_eq!(e.calls, vec!["create a", "load b", "back"]); }
```

- [ ] **Step 2: 실행해 실패 확인**: `cargo test -p eve-engine --no-default-features fake` → 컴파일 오류(`FakeEngine` 없음)
- [ ] **Step 3: `api.rs`·`fake.rs` 구현** (`calls` 문자열 형식은 시험 그대로: `"create <url>"`, `"load <url>"`, `"back"`)
- [ ] **Step 4: 통과 확인**: `cargo test -p eve-engine --no-default-features` → 모두 PASS
- [ ] **Step 5: 커밋** `eve-engine: 엔진 중립 API와 FakeEngine`

### Task 4: CEF 백엔드 — 초기화, 페이지, 이벤트, 스크립트

**Files:**
- Create: `crates/eve-engine/src/cef_backend/{mod.rs,client.rs,eval.rs,input.rs}`
- Modify: `crates/eve-engine/Cargo.toml` (기능 `cef = ["dep:cef", "dep:wgpu"]`, `cef = { version = "=158.0.0", default-features = false, features = ["sandbox", "accelerated_osr"] }`, `wgpu = "30"`), 루트 `Cargo.toml` workspace 의존성
- Test: `crates/eve-engine/tests/cef_smoke.rs` (`#![cfg(feature = "cef")]`, Linux CI에서 `xvfb-run` 없이 돈다: 창 없음)

**Interfaces:**
- Consumes: Task 3의 `Engine` 등, Task 2의 `CEF_PATH`
- Produces:
  - `pub fn subprocess_dispatch() -> Option<i32>`: CEF 하위 프로세스면 `Some(종료코드)`, 브라우저 프로세스면 `None`. 모든 실행 파일의 `main` 첫 줄에서 부른다
  - `pub struct CefConfig { pub cache_dir: PathBuf, pub frame_rate: u32, pub gpu: bool, pub extra_switches: Vec<String> }` (기본 `frame_rate` 60, `gpu` true)
  - `pub struct CefEngine` + `impl Engine for CefEngine`, `CefEngine::start(cfg: CefConfig, waker: Box<dyn Fn(std::time::Duration) + Send + Sync>) -> Result<CefEngine, EngineError>`: `waker(지연)`은 CEF가 메시지 펌프 작업을 요청할 때(`on_schedule_message_pump_work`) 불린다 → 앱이 그 시간 뒤에 `pump()`를 부른다
  - `CefEngine::shutdown(self)`

- [ ] **Step 1: 실패하는 시험 쓰기** (`tests/cef_smoke.rs`, 모든 시험은 `fn engine() -> CefEngine`을 공유하고 `pump_until(|e| 조건, 20초)`로 기다린다)

```rust
#[test] fn subprocess_dispatch_returns_none_for_browser_process() { assert_eq!(subprocess_dispatch(), None); }
#[test] fn loads_local_page_and_reports_title() { /* file://…/tests/pages/hello.html → TitleChanged("Eve 렌더링 확인") 과 LoadState{loading:false,..} */ }
#[test] fn eval_returns_json() { /* eval("1+2") → Ok(json!(3)); eval("document.title") → Ok(json!("Eve 렌더링 확인")) */ }
#[test] fn eval_error_is_err() { /* eval("throw new Error('x')") → Err(문자열에 "x" 포함) */ }
#[test] fn eval_results_match_their_tickets() { /* 같은 페이지에 eval("1"), eval("new Promise(r=>setTimeout(()=>r(2),300))"), eval("3")을 연달아 → 세 티켓이 각각 1,2,3 */ }
#[test] fn request_filter_blocks() { /* 필터가 url에 "blocked.png"가 있으면 Block → 페이지의 <img src=blocked.png>의 naturalWidth가 eval로 0 */ }
#[test] fn console_message_arrives() { /* eval("console.warn('eve-test')") → Console{level:Warn, text:"eve-test"} */ }
```

- [ ] **Step 2: 실행해 실패 확인**: `CEF_PATH=… cargo test -p eve-engine --features cef --test cef_smoke` → 컴파일 오류
- [ ] **Step 3: `mod.rs` 구현**: `cef::api_hash` 확인 → `execute_process` (`subprocess_dispatch`), `Settings { windowless_rendering_enabled: 1, external_message_pump: 1, multi_threaded_message_loop: 0, no_sandbox: 0, root_cache_path/cache_path: cfg.cache_dir, background_color: 0 }`, `BrowserSettings { windowless_frame_rate: cfg.frame_rate }`, `WindowInfo { windowless_rendering_enabled: 1, shared_texture_enabled: cfg.gpu as i32 }`. `ImplBrowserProcessHandler::on_schedule_message_pump_work(delay_ms)` → `waker(Duration::from_millis(delay_ms.max(0)))`. `pump()` = `do_message_loop_work()`. 페이지는 `browser_host_create_browser_sync`. `PageId` ↔ CEF 브라우저 식별자 표
- [ ] **Step 4: `client.rs` 구현**: `ImplDisplayHandler`(`on_address_change`→UrlChanged, `on_title_change`→TitleChanged, `on_console_message`→Console, `on_cursor_change`→Cursor), `ImplLoadHandler::on_loading_state_change`→LoadState, `ImplLifeSpanHandler`(`on_before_popup`→PopupRequested 후 팝업 취소: 앱이 새 탭으로 열지 정한다, `on_before_close`→Closed), `ImplRequestHandler::resource_request_handler`→`ImplResourceRequestHandler::on_before_resource_load`에서 `RequestFilter`가 Block이면 `RV_CANCEL`. 이벤트는 `Arc<Mutex<Vec<(PageId, PageEvent)>>>`에 쌓는다
- [ ] **Step 5: `eval.rs` 구현**: 페이지마다 DevTools 관찰자(`add_dev_tools_message_observer`) 하나. `eval`은 `execute_dev_tools_method(msg_id, "Runtime.evaluate", {expression, returnByValue: true, awaitPromise: true})`, `msg_id`↔`EvalTicket` 표. `on_dev_tools_method_result`에서 `result.result.value`→Ok, `exceptionDetails.exception.description`→Err
- [ ] **Step 6: `input.rs` 구현**: `InputEvent`→`send_mouse_move_event`·`send_mouse_click_event`(clicks)·`send_mouse_wheel_event`(dx,dy 픽셀)·`send_key_event`(KEYEVENT_RAWKEYDOWN/KEYUP/CHAR)·`ime_set_composition`·`ime_commit_text`·`ime_cancel_composition`·`set_focus`. 좌표는 CSS 픽셀(=물리 픽셀/scale)
- [ ] **Step 7: 통과 확인**: 같은 명령 → 7개 PASS
- [ ] **Step 8: CI 추가**: `ci.yml`의 `logic` 작업(ubuntu)에 `tools/cef/fetch.sh linux64` 후 `cargo test -p eve-engine --features cef --test cef_smoke`
- [ ] **Step 9: 커밋** `eve-engine: CEF 백엔드 (페이지·이벤트·스크립트·요청 필터)`

### Task 5: 화면 받기 — GPU 공유 텍스처와 소프트웨어 대체

**Files:**
- Create: `crates/eve-engine/src/cef_backend/render.rs`
- Modify: `crates/eve-engine/src/cef_backend/mod.rs` (`CefEngine::set_gpu(device: wgpu::Device, queue: wgpu::Queue)`)
- Test: `crates/eve-engine/tests/cef_smoke.rs`

**Interfaces:**
- Consumes: Task 4
- Produces: `CefEngine::set_gpu(&mut self, device: wgpu::Device, queue: wgpu::Queue)`, `take_frame` 구현, `CefEngine::frame_stats(&self, id: PageId) -> FrameStats` (`pub struct FrameStats { pub gpu_frames: u64, pub cpu_frames: u64, pub import_failures: u64, pub last_import_us: u64 }`)

- [ ] **Step 1: 실패하는 시험 쓰기**

```rust
#[test] fn software_fallback_frame_is_not_blank() { /* gpu:false 로 hello.html → take_frame 이 Frame::Cpu, 크기 = 요청 크기, 픽셀 중 배경(흰색 아님) 비율 > 1% */ }
#[test] fn frame_size_follows_resize() { /* resize((640,360),1.0) 뒤 다음 Cpu 프레임 크기 640x360 */ }
#[test] fn zero_size_does_not_hang() { /* resize((0,0),1.0) 뒤 pump 2초 동안 패닉·멈춤 없음, 다음 프레임 크기 1x1 이상 */ }
```

- [ ] **Step 2: 실패 확인** (`take_frame`이 None)
- [ ] **Step 3: `render.rs` 구현**: `ImplRenderHandler::view_rect`→페이지 크기(CSS 픽셀), `screen_info`→`device_scale_factor`. `on_accelerated_paint`: `PaintElementType::VIEW`만, `SharedTextureHandle::new(info)` → wgpu 장치가 있고 `supports_hardware_acceleration`이면 `import_to_wgpu`→`Frame::Gpu`, 실패하면 `import_failures += 1` 후 그 페이지를 소프트웨어로 전환(`was_resized`로 다시 그리게). `on_paint`: BGRA→RGBA 변환 후 `Frame::Cpu`. 페이지마다 최신 프레임 1장만 보관(이전 것은 버림)
- [ ] **Step 4: 통과 확인**
- [ ] **Step 5: 커밋** `eve-engine: GPU 공유 텍스처 화면, 소프트웨어 대체`

### Task 6: 하위 프로세스와 메모리 측정

**Files:**
- Create: `crates/eve-engine/src/procs.rs`
- Modify: `crates/eve-engine/Cargo.toml` (`sysinfo`), `crates/eve-engine/src/lib.rs`
- Test: `procs.rs` 단위 시험 + `cef_smoke.rs`

**Interfaces:**
- Produces: `pub struct ProcInfo { pub pid: u32, pub kind: ProcKind, pub private_bytes: u64 }`, `pub enum ProcKind { Browser, Renderer, Gpu, Utility, Other }`, `pub fn process_tree(root: u32) -> Vec<ProcInfo>` (명령줄 `--type=renderer|gpu-process|utility`로 종류 판별, 메모리는 Linux `/proc/<pid>/smaps_rollup`의 `Private_Clean+Private_Dirty`, Windows·macOS는 `sysinfo`의 메모리), `pub fn total_private(procs: &[ProcInfo]) -> u64`, `pub fn kind_of(cmdline: &[&str]) -> ProcKind`

- [ ] **Step 1: 실패하는 시험 쓰기**

```rust
#[test] fn kind_from_cmdline() { assert_eq!(kind_of(&["eve", "--type=renderer", "--x"]), ProcKind::Renderer); assert_eq!(kind_of(&["eve", "--type=gpu-process"]), ProcKind::Gpu); assert_eq!(kind_of(&["eve"]), ProcKind::Browser); }
#[test] fn total_sums() { assert_eq!(total_private(&[ProcInfo{pid:1,kind:ProcKind::Browser,private_bytes:10}, ProcInfo{pid:2,kind:ProcKind::Renderer,private_bytes:5}]), 15); }
// cef_smoke.rs
#[test] fn closing_page_ends_its_renderer() { /* 서로 다른 사이트 2페이지(file:// 두 개는 같은 사이트라 http 테스트 서버 두 포트) → Renderer ≥2 → 하나 close_page → 5초 안에 Renderer 수 감소 */ }
```

- [ ] **Step 2: 실패 확인** → **Step 3: 구현** → **Step 4: 통과 확인**
- [ ] **Step 5: 커밋** `eve-engine: 하위 프로세스 목록과 메모리`

### Task 7: 측정 도구 `probe`와 영상 지표 페이지

**Files:**
- Create: `crates/eve-engine/examples/probe.rs`, `tests/pages/video.html`

**Interfaces:**
- Consumes: Task 4~6
- Produces: `cargo run --release -p eve-engine --features cef --example probe -- <명령>`
  - `screenshot <url> <out.png> [--size WxH] [--wait-ms N]`
  - `memory <url>... [--settle-ms N]` → JSON `{"tabs":N,"total_private_mb":…, "by_kind":{"Browser":…,"Renderer":…,"Gpu":…}}`
  - `video <page-url> [--seconds N]` → JSON `{"first_frame_ms":…, "dropped":…, "total":…, "decoder":"…"}` (페이지가 `window.__eveVideo`에 채운 값을 eval로 읽음)
- `video.html?src=<파일>`: `<video autoplay muted>`, `requestVideoFrameCallback`로 첫 프레임 시각, 끝에 `getVideoPlaybackQuality()`의 `droppedVideoFrames`/`totalVideoFrames`

- [ ] **Step 1: 실패하는 확인**: `probe memory file://…/hello.html` → 아직 없는 예제라 빌드 실패
- [ ] **Step 2: 구현** (main 첫 줄 `subprocess_dispatch()`)
- [ ] **Step 3: 확인**: Linux에서 `probe screenshot file://…/hello.html /tmp/h.png` → PNG 960×540, 빈 화면 아님. `probe memory` → JSON, `total_private_mb > 0`. `ffmpeg -f lavfi -i testsrc2=size=1920x1080:rate=60 -t 10 -c:v libx264 /tmp/t264.mp4` 후 `probe video "file://…/video.html?src=/tmp/t264.mp4" --seconds 8` → `total > 400`, `decoder` 값이 비어 있지 않음 (H.264 재생 = 코덱 빌드 확인)
- [ ] **Step 4: 커밋** `eve-engine: 측정 도구 probe, 영상 지표 페이지`

### Task 8: 크롬과 나란히 재는 측정 (진입 조건)

**Files:**
- Create: `tools/bench/compare.py`, `.github/workflows/bench.yml`, `docs/bench/README.md`

**Interfaces:**
- Consumes: Task 7의 `probe`, 크롬은 Chrome for Testing 158 (`storage.googleapis.com/chrome-for-testing-public`)을 `--headless=new`로, 0.1.0은 `main`의 `eve --measure`
- Produces: `docs/bench/<날짜>-<os>.md` 표: 페이지(위키백과·네이버·유튜브 첫 화면·hello) × {탭 1개, 탭 10개} 메모리, 영상(H.264 1080p60, VP9 4K60 합성 영상) 끊긴 프레임·첫 프레임 시간

- [ ] **Step 1: `compare.py` 작성**: 각 대상을 같은 페이지 목록으로 돌려 JSON을 모아 표로. 크롬 메모리는 같은 방식(`procs.rs`와 같은 규칙)으로 프로세스 트리에서 재도록 `probe`에 `memory-of <pid>` 하위 명령 추가
- [ ] **Step 2: `bench.yml`**: `workflow_dispatch` + 매주 월요일. ubuntu·windows·macos에서 Task 2로 CEF 받기 → 빌드 → `compare.py` → 결과 표를 아티팩트와 작업 요약으로
- [ ] **Step 3: CI에서 실행하고 결과 확인**: 표가 만들어지고, Eve(CEF) 탭 10개 메모리 ≤ 크롬, 영상 끊긴 프레임 ≤ 크롬 + 1%. 나쁘면 원인을 `docs/bench/README.md`에 적고 계획 2 전에 고친다
- [ ] **Step 4: 커밋** `bench: 크롬·0.1.0과 나란히 메모리·영상 측정`

---

## 계획 2 (다음, 이 계획이 끝나고 측정을 통과하면 따로 쓴다)

`eve-app`을 새 엔진 API로 옮기고 Servo를 뺀다:
egui 0.34→0.36과 `egui_glow`→`egui-wgpu`(유리·바탕화면 카드·모서리 지우기 포함), `window.rs`의 Servo 사용 135곳을 `Engine` API로,
하위 프로세스 분기(`main`), 탭·입력·IME·Peek·타일·광고 차단·사이트 꾸미기·비밀번호·AI 에이전트(`eval`)·화면 없는 CLI,
설치 파일에 CEF 넣기(Windows: `libcef.dll`과 리소스, macOS: `bundle-cef-app`로 도우미 앱 포함 번들, Linux: tar), 0.1.0 설정 옮겨 오기,
`servo_backend.rs`와 Servo 의존성 제거 → 0.1.0 기능을 모두 따라잡으면 `main`에 합친다.
그다음 계획들: 탭 4단계와 메모리 절약, 웹 기본기(설계 3), 영상 기능·HDR, 다운로드, 브라우저 확장, 꾸미기, DRM용 OS 엔진 탭, 다른 브라우저 장점.
