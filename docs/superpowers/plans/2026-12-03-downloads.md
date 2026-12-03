# 다운로드 관리 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 받는 파일을 한눈에 보고 다루는 다운로드 버튼·패널 (진행률, 일시정지·계속·취소, 다시 받기, 열기·폴더에서 보기, 기록, 위험한 파일 안내).

**Architecture:** 엔진(`eve-engine`)은 다운로드 이벤트에 주소·속도·일시정지/취소 상태를 더하고, 앱이 보낸 일시정지·계속·취소·다시 받기를 CEF에 전한다.
앱(`eve-app`)은 순수한 목록 모델(`downloads.rs`)에 이벤트를 쌓고 프로필 폴더에 기록을 저장한다.
UI(`eve-ui`)는 세 가지 탭 배치(레일·사이드바·상단) 모두에 진행 고리가 있는 다운로드 버튼과, 그 버튼에 붙어 뜨는 패널을 그린다.

**Tech Stack:** Rust, CEF 158 (`DownloadHandler`, `DownloadItemCallback`, `BrowserHost::start_download`), egui 0.37.

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` (만드는 순서 5: 다운로드). 명세는 한 줄이라 아래 Global Constraints가 이 계획의 요구 사항이다.

## Global Constraints

- 묻지 않고 OS 다운로드 폴더에 저장하는 지금 동작을 유지한다 (`unique_path`로 이름 겹침 방지, 폴더 부분 버림)
- 패널은 버튼 근처에 붙고 화면 밖으로 나가지 않는다. 바깥을 누르거나 Esc를 누르면 닫힌다 (메모리 패널과 같은 규칙)
- 다운로드 버튼은 이번 실행에서 다운로드가 하나라도 있었을 때만 보인다 (기록만 있으면 숨김). Ctrl+J(macOS ⌘+J)와 팔레트 "다운로드"는 언제나 패널을 연다
- 위험할 수 있는 파일(실행·설치·스크립트: exe msi bat cmd com scr ps1 vbs js jar apk dmg pkg app sh deb rpm appimage)은 노란 안내 줄을 보이고, 패널에서 바로 열지 않는다 (폴더에서 보기만)
- 기록: 프로필 폴더 `downloads.txt`, 끝난 항목 최근 100개. 지난 실행에서 받는 중이던 항목은 "중단됨"으로 읽는다
- 외부 서비스 없음, 새 의존성 없음 (파일 열기는 OS 명령: Windows `explorer`, macOS `open`, Linux `xdg-open`)
- 공개 안전 검사(`bash tools/check-public.sh`) 통과, 실패할 커밋을 올리지 않는다

## Review Focus

1. 받는 중에 탭을 닫음 → 다운로드는 계속되고 패널에서 일시정지·취소가 된다 (CEF 콜백은 페이지가 아니라 다운로드 번호로 보관)
2. 받은 파일을 사용자가 지움 → "파일 없음"으로 보이고 열기·폴더에서 보기는 막힌다. 다시 받기는 된다
3. 크기를 모르는 다운로드(total 없음) → 진행 막대 대신 받은 양만, 남은 시간은 표시하지 않는다
4. 다운로드 수십 개 → 패널은 최근 8개만, 나머지는 "외 N개", 패널 높이가 화면을 넘지 않는다
5. 이름에 탭·줄바꿈이 든 파일 → 기록 파일 한 줄이 깨지지 않는다 (저장할 때 공백으로 바꾼다)

---

### Task 1: 엔진 — 다운로드 상태·주소·속도, 조작

**Files:**
- Modify: `crates/eve-engine/src/api.rs`, `crates/eve-engine/src/cef_backend/client.rs`, `crates/eve-engine/src/cef_backend/mod.rs`, `crates/eve-engine/src/fake.rs`
- Test: `crates/eve-engine/src/cef_backend/client.rs` (단위), `crates/eve-engine/tests/cef_smoke.rs`

**Interfaces:**
- Produces:
  - `PageEvent::Download { id: u32, name: String, url: String, received: u64, total: Option<u64>, speed: u64, state: DownloadState }`
  - `enum DownloadState { InProgress, Paused, Done(PathBuf), Canceled, Failed }`
  - `enum DownloadAction { Pause, Resume, Cancel }`
  - `Engine::download_action(&mut self, id: u32, action: DownloadAction)`
  - `Engine::start_download(&mut self, page: PageId, url: &str)` (다시 받기; 그 페이지에서 내려받기 시작)
  - `pub(crate) fn download_state(complete: bool, canceled: bool, interrupted: bool, paused: bool, path: &Path) -> DownloadState`

- [ ] **Step 1: 실패하는 시험** `download_state_prefers_finished_states`: complete → Done(path); canceled → Canceled; interrupted → Failed; paused → Paused; 나머지 InProgress; complete와 canceled가 같이 오면 Done. FakeEngine 시험 `fake_records_download_calls`: `download_action(7, Pause)`, `start_download(p, "http://x/a")` → `calls`에 `"download 7 Pause"`, `"start_download http://x/a"`.
- [ ] **Step 2: 실행해 실패 확인** `cargo test -p eve-engine --lib download` → 컴파일 오류(없는 이름)
- [ ] **Step 3: 구현.** `Shared`에 `download_callbacks: HashMap<u32, DownloadItemCallback>`; `on_download_updated`에서 받는 중이면 콜백 보관, 끝나면 지움. `download_action`은 보관한 콜백의 `pause`/`resume`/`cancel`. `start_download`는 그 페이지 호스트의 `start_download`. 속도는 `current_speed().max(0)`.
- [ ] **Step 4: 시험 통과** `cargo test -p eve-engine --lib` → ok
- [ ] **Step 5: CEF 시험 확장** `download_link_saves_to_download_dir`가 `url`이 `/dl.bin`으로 끝나는지 확인. 새 시험 `download_can_be_retried_from_page`: 받은 뒤 `start_download(p, url)` → 두 번째 Done, 이름 `eve-dl (1).txt`. 실행: `cargo test -p eve-engine --test cef_smoke` → ok
- [ ] **Step 6: Commit** `engine: 다운로드 주소·속도·일시정지 상태, 일시정지·계속·취소·다시 받기`

### Task 2: 앱 — 다운로드 목록 모델과 기록

**Files:**
- Create: `crates/eve-app/src/downloads.rs`
- Modify: `crates/eve-app/src/main.rs` (`mod downloads;`)

**Interfaces:**
- Consumes: Task 1의 `DownloadState`
- Produces:
  - `enum Status { Running, Paused, Done, Canceled, Failed, Interrupted }`
  - `struct Item { pub id: Option<u32>, pub page: Option<PageId>, pub name: String, pub url: String, pub path: Option<PathBuf>, pub received: u64, pub total: Option<u64>, pub speed: u64, pub status: Status, pub finished: u64 }`
  - `struct Downloads { pub items: Vec<Item> /* 최근 것이 앞 */, pub this_run: bool }`
  - `fn apply(&mut self, page: PageId, id: u32, name: String, url: String, received: u64, total: Option<u64>, speed: u64, state: DownloadState, now: u64) -> Option<Status>` (상태가 끝 상태로 바뀐 때만 Some)
  - `fn remove(&mut self, i: usize)`, `fn clear_finished(&mut self)`, `fn progress(&self) -> Option<f32>` (받는 중 전체 진행 0..1, 크기 모르면 None), `fn running(&self) -> usize`
  - `fn to_text(&self) -> String`, `fn from_text(s: &str) -> Downloads`
  - `pub fn risky(name: &str) -> bool`, `pub fn eta_secs(it: &Item) -> Option<u64>`

- [ ] **Step 1: 실패하는 시험**
  - `apply_tracks_progress_and_finishes`: 같은 id의 InProgress 두 번 → 항목 1개, received 갱신; Done → status Done, path 채움, id None, 반환 Some(Done)
  - `new_download_goes_first`
  - `history_round_trips_finished_only_and_marks_running_interrupted`: Running 항목은 from_text 뒤 Interrupted; Paused도 Interrupted
  - `history_keeps_100_latest_and_survives_tabs_in_names`: 이름 `"a\tb\nc.txt"` → `"a b c.txt"`
  - `risky_matches_case_insensitively`: `"Setup.EXE"` true, `"a.tar.gz"` false, `"x.AppImage"` true
  - `eta_needs_total_and_speed`: total None → None; speed 0 → None; 100/1000 받음, 속도 100 → Some(9)
  - `progress_sums_running_items`
- [ ] **Step 2: 실행해 실패 확인** `cargo test -p eve-app downloads` → 컴파일 오류
- [ ] **Step 3: 구현.** 기록 한 줄: `status\tfinished\ttotal\treceived\tname\tpath\turl` (알 수 없는 줄은 건너뜀)
- [ ] **Step 4: 시험 통과** `cargo test -p eve-app downloads` → ok
- [ ] **Step 5: Commit** `app: 다운로드 목록 모델과 기록`

### Task 3: 앱 — 파일 열기·폴더에서 보기 명령

**Files:**
- Create: `crates/eve-app/src/reveal.rs`

**Interfaces:**
- Produces: `enum Os { Windows, Mac, Linux }`, `fn open_cmd(os: Os, path: &Path) -> (String, Vec<String>)`, `fn reveal_cmd(os: Os, path: &Path) -> (String, Vec<String>)`, `pub fn open(path: &Path) -> std::io::Result<()>`, `pub fn reveal(path: &Path) -> std::io::Result<()>`
- [ ] **Step 1: 실패하는 시험** `commands_per_os`: Windows open → `("explorer", [path])`, reveal → `("explorer", ["/select,<path>"])`; Mac open → `("open", [path])`, reveal → `("open", ["-R", path])`; Linux open → `("xdg-open", [path])`, reveal → `("xdg-open", [부모 폴더])`
- [ ] **Step 2: 실패 확인** → 컴파일 오류
- [ ] **Step 3: 구현** (`Command::spawn`, 기다리지 않음)
- [ ] **Step 4: 통과** `cargo test -p eve-app reveal` → ok
- [ ] **Step 5: Commit** `app: 파일 열기·폴더에서 보기 (OS 명령)`

### Task 4: UI — 다운로드 버튼과 패널

**Files:**
- Create: `crates/eve-ui/src/downloads.rs`
- Modify: `crates/eve-ui/src/icons.rs` (Download, Folder, Pause, Play, Retry), `crates/eve-ui/src/chrome.rs`, `crates/eve-ui/src/command.rs`, `crates/eve-ui/src/lib.rs`

**Interfaces:**
- Produces:
  - `enum DlStatus { Running, Paused, Done, Canceled, Failed, Interrupted }`
  - `struct DownloadView { pub name: String, pub status: DlStatus, pub received: u64, pub total: Option<u64>, pub speed: u64, pub eta: Option<u64>, pub risky: bool, pub file_exists: bool }`
  - `struct DownloadsView { pub items: Vec<DownloadView>, pub more: usize, pub progress: Option<f32>, pub running: usize, pub show_button: bool, pub folder: String }`
  - `Frame::downloads: Option<DownloadsView>`; `ChromeState::downloads_panel: bool`
  - `Command::ToggleDownloads`, `Command::Download(usize, DlOp)`, `Command::ClearDownloads`, `Command::OpenDownloadFolder`; `enum DlOp { Pause, Resume, Cancel, Retry, Open, Reveal, Remove }`
  - `pub fn fmt_speed(b: u64) -> String` ("1.2 MB/s", "340 KB/s"), `pub fn fmt_eta(s: u64) -> String` ("14초", "3분", "1시간 5분"), `pub fn subline(v: &DownloadView) -> String`
- 배치: 버튼은 AI 버튼 옆(레일: AI 아래, 사이드바 아래 줄: AI 왼쪽, 상단: AI 왼쪽). 32×32, 아래 화살표 아이콘, 받는 중이면 둘레에 강조색 진행 고리(크기 모르면 도는 호). 패널 폭 380, 행 높이 52: 확장자 배지 · 이름 · 부제(진행/상태) · 진행 막대, 마우스를 올리면 오른쪽에 동작 버튼. 아래 줄: "폴더 열기", "끝난 항목 지우기"
- [ ] **Step 1: 실패하는 시험** `fmt_helpers` (`fmt_speed(1_258_291)=="1.2 MB/s"`, `fmt_speed(348_160)=="340 KB/s"`, `fmt_eta(14)=="14초"`, `fmt_eta(180)=="3분"`, `fmt_eta(3900)=="1시간 5분"`), `subline_states` (받는 중 크기 앎: `"12 MB / 40 MB · 1.2 MB/s · 14초 남음"`; 크기 모름: `"12 MB · 1.2 MB/s"`; Paused: `"일시정지 · 12 MB / 40 MB"`; Done: `"40 MB"`; Done+파일 없음: `"파일 없음"`; Failed: `"받지 못함"`; Interrupted: `"중단됨"`; Canceled: `"취소함"`), `downloads_panel_draws_rows_and_stays_on_screen` (chrome 시험의 `draw_once` 방식으로 패널을 연 채 그려 이름·"폴더 열기" 글자가 보이고 카드가 화면 안)
- [ ] **Step 2: 실패 확인** `cargo test -p eve-ui downloads` → 컴파일 오류
- [ ] **Step 3: 구현** (아이콘·버튼·패널·명령·팔레트 항목 "다운로드" `downloads 다운로드 받은 파일`, "다운로드 폴더 열기")
- [ ] **Step 4: 통과** `cargo test -p eve-ui` → ok (기존 레이아웃 기준선 시험 포함)
- [ ] **Step 5: Commit** `ui: 다운로드 버튼(진행 고리)과 패널`

### Task 5: 앱 연결, 확인, 문서

**Files:**
- Modify: `crates/eve-app/src/window.rs`, `crates/eve-app/src/window/input.rs` (Ctrl+J), `tests/pages/` (새 `download.html` + 받을 파일), `README.md`, `CHANGELOG.md`

**Interfaces:** Task 1~4 전부를 쓴다.

- [ ] **Step 1: 실패하는 시험** `shortcut_ctrl_j_toggles_downloads` (input.rs의 단축키 표 시험 방식). 실행 → 실패
- [ ] **Step 2: 연결.** 이벤트 → `Downloads::apply`, 끝나면 상태 줄 알림("받음: 이름" / "받지 못함: 이름") 그대로, 기록 저장(끝난 때와 지울 때). 상태 줄의 "받는 중" 글은 버튼 고리로 옮기고 지운다. 명령: Pause/Resume/Cancel → `download_action`; Retry → 그 항목의 페이지(없으면 지금 탭 페이지)에서 `start_download`; Open/Reveal → `reveal`(위험한 파일은 Open 대신 Reveal); Remove/Clear → 목록 + 기록. 패널을 열 때만 `file_exists`를 확인한다
- [ ] **Step 3: 스모크 단계.** `tests/pages/download.html`이 스스로 `<a download>`를 눌러 받는다. `--smoke` 흐름 끝에 `DlLoad → DlDone` 단계: Done 이벤트, 파일 내용, 프로필 `downloads.txt`에 그 이름이 있는지. 출력 `download ok`
- [ ] **Step 4: 확인.** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, Xvfb 스모크 (`download ok` 포함), 손으로: 느린 서버로 큰 파일 받기 → 버튼 고리·일시정지·계속·취소·다시 받기·폴더에서 보기, 세 가지 탭 배치에서 버튼 자리 스크린샷
- [ ] **Step 5: 문서.** README 단축키 표에 Ctrl+J, 기능 설명 한 줄. CHANGELOG에 `## [아직 내지 않음] — 다운로드` 절
- [ ] **Step 6: Commit, push dev, CI 녹색 확인, main에 합치기**
