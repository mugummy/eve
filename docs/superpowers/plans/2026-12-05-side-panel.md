# 옆 패널 (사이드바) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 웨일의 사이드바·엣지의 PDF 메모를 Eve에 더 낫게 가져온다: 오른쪽 옆 패널 하나에 AI·메모·고정한 웹 패널을 칩으로 바꿔 보고, 페이지(PDF 포함)마다 메모를 남긴다.

**Architecture:** 지금의 AI 패널 자리(오른쪽, `ai::PANEL_W`)를 "옆 패널"로 넓힌다. 패널 맨 위 칩 줄 `[✦ AI][메모][웹 패널…][+] … [×]`로 내용을 바꾼다. 항상 자리를 차지하는 아이콘 줄은 두지 않는다 (패널을 닫으면 페이지가 그만큼 넓어진다). 메모는 앱이 `notes.txt`에 저장하고, 웹 패널은 Peek처럼 탭 목록 밖의 엔진 페이지 하나(`PANEL_TAB`)로 그린다.

**Tech Stack:** Rust, egui 0.37, 기존 eve-ui·eve-app·eve-engine

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` 6절 표 (웨일: 사이드바에 AI·메모·번역 / 엣지: PDF 메모), 만드는 순서 6

## Global Constraints

- 공개 저장소: `bash tools/check-public.sh`, `cargo fmt --all -- --check`, 워크스페이스 clippy `-D warnings`
- 모든 기능은 마우스와 키보드 둘 다로 (칩 + 팔레트·단축키)
- 옛 설정 파일은 그대로 읽는다 (새 줄이 없으면 웹 패널 없음, 메모 없음)
- 패널 폭은 지금 AI 패널과 같게 (`ai::PANEL_W` = 372, 창 폭의 절반을 넘지 않음)
- 메모는 이 컴퓨터에만 둔다 (AI에 보내지 않음, 사용자가 AI 패널에 붙여 넣을 때만)

## Review Focus

1. 웹 패널 페이지를 누른 뒤 글을 치면 → 글은 웹 패널로 가야 한다 (지금 탭이 아니라). 페이지를 다시 누르면 다시 지금 탭으로
2. 패널을 닫거나 다른 칩으로 바꾸면 → 웹 패널 페이지를 닫아 메모리를 돌려준다 (다시 열면 새로 불러온다)
3. 메모를 쓰는 중에 창을 닫음 → 마지막 글까지 저장된다 (쓰는 동안 1초마다, 닫을 때 한 번 더)
4. 같은 사이트를 두 번 고정 → 하나만. 8개가 넘으면 "웹 패널은 8개까지"
5. 웹 패널에서 새 창을 열려는 링크 → 패널 안이 아니라 새 탭으로

---

### Task 1: 옆 패널 틀 (칩 줄)

**Files:** Create `crates/eve-ui/src/side.rs`; Modify `crates/eve-ui/src/ai.rs` (카드·닫기 단추를 옆 패널로), `chrome.rs`, `command.rs`, `crates/eve-app/src/window.rs`

**Interfaces:**
- Produces:
  - `pub enum SidePane { Ai, Notes, Web(usize) }`, `ChromeState.side: Option<SidePane>` (None = 닫힘, `ai.open`을 대신한다)
  - `Frame.web_panels: &[WebPanelView { title: String, url: String }]`
  - 명령 `ShowSide(SidePane)` (같은 칩을 다시 누르면 닫기), `CloseSide`, `PinWebPanel` (지금 페이지를 고정), `UnpinWebPanel(usize)`
  - 칩 줄 높이 44, 칩 32×32: AI(✦)·메모(Note 아이콘)·웹 패널(사이트 이름 첫 글자 원)·`+`(지금 사이트 고정, 마우스를 올리면 "이 사이트를 옆 패널에"). 고른 칩은 강조색 바탕. 오른쪽 끝 닫기 ×. 웹 패널 칩 우클릭 → "옆 패널에서 빼기"
  - Ctrl+J는 그대로 AI, Ctrl+Shift+M은 메모. 팔레트 "옆 패널: AI/메모/<사이트>", "이 사이트를 옆 패널에", "옆 패널에서 빼기: <사이트>"
- 앱: 설정 줄 `web_panel=<주소>\t<제목>` (최대 8개, http·https만), `side=ai|notes|web:<n>|off`(마지막 상태)

- [ ] **Step 1: 실패하는 테스트** — 옆 패널을 열면 페이지가 그만큼 좁아짐 (AI와 같게), 칩 누르기 → `ShowSide(Notes)`, 같은 칩 다시 → 닫기, `+` → `PinWebPanel`, 팔레트 항목, 설정 왕복·잘못된 줄·8개 제한·같은 주소 하나
- [ ] **Step 2–4:** 구현·통과 (`cargo test -p eve-ui`, `cargo test -p eve-app --bin eve`)
- [ ] **Step 5: Commit** `ui: 옆 패널 칩 줄`

### Task 2: 메모

**Files:** Create `crates/eve-ui/src/notes.rs`, `crates/eve-app/src/notes.rs`; Modify `window.rs`, `reader.rs` (고르기 칩에 "메모")

**Interfaces:**
- Produces:
  - `pub struct Note { id: u64, text: String, url: String, title: String, at: i64 }`, 파일 `notes.txt` (한 줄에 메모 하나, 글 안의 줄바꿈은 `\n` 이스케이프), 최대 1,000개·메모 하나 4,000자
  - `NotesView { notes: Vec<NoteView>, page_url: String, only_page: bool }`. 패널: 위에 입력칸(여러 줄, Ctrl+Enter로 더하기) + "이 페이지만" 스위치, 아래 카드 목록(새것이 위, 글·출처 제목 한 줄·시간, 마우스를 올리면 "열기"·"복사"·"지우기")
  - 명령 `AddNote(String)` (지금 페이지 주소·제목을 붙인다), `EditNote(u64, String)`, `DeleteNote(u64)`, `OpenNoteSource(u64)`, `NotesOnlyPage(bool)`
  - 페이지 메모 = PDF 메모: PDF를 포함한 어느 페이지든 "이 페이지만"을 켜면 그 주소(# 뒤는 무시)의 메모만. 탭 줄·주소창 옆에 그 페이지 메모 수 점(1 이상일 때)
  - 고르기 칩에 "메모" 단추 → `«고른 글»` 메모를 더하고 알림 "메모에 넣었습니다"
- 저장: 바뀌면 1초 뒤, 창을 닫을 때 한 번 더

- [ ] **Step 1: 실패하는 테스트** — 파일 왕복(줄바꿈·탭 이스케이프), 개수·길이 제한, 주소 비교(# 무시), "이 페이지만" 걸러 보기, 패널에서 Ctrl+Enter → `AddNote`, 빈 글은 더하지 않음, 고르기 칩 `PickAct::Note` 해석
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: 메모`

### Task 3: 웹 패널

**Files:** Modify `crates/eve-app/src/window.rs` (`PANEL_TAB`, 페이지 열기·닫기·자리·입력), `crates/eve-ui/src/side.rs`

**Interfaces:**
- Consumes: Task 1의 `SidePane::Web(n)`, `Frame.web_panels`
- Produces:
  - 앱 `panel_page: Option<(usize, PageId)>`: 웹 패널 칩을 고르면 그 주소로 엔진 페이지를 연다 (`PANEL_TAB`). 다른 칩·닫기·빼기면 페이지를 닫는다
  - 패널 몸통(칩 줄 아래)에 페이지를 그리고 `hits`에 넣는다. 패널 안을 누르면 `panel_focus = true` → 키보드가 패널 페이지로. 지금 탭 페이지를 누르면 false
  - 패널 페이지에서 새 창 → 새 탭. 패널 페이지 제목이 바뀌면 칩 제목도 바꾼다
  - 칩 줄 아래 작은 도구 줄(높이 32): 뒤로·새로 고침·"탭으로 열기"

- [ ] **Step 1: 실패하는 테스트** — eve-ui: 웹 패널이면 몸통 자리를 `Drawn.side_page`로 돌려준다(페이지 자리와 겹치지 않음), 도구 줄 단추 → `SideBack`·`SideReload`·`SideToTab`. eve-app 순수 함수 `side::key_target(panel_focus, panel_page, peek, active)` (Peek가 먼저, 그다음 패널 포커스)
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: 웹 패널`

### Task 4: 연기 시험·문서·main

- [ ] 연기 시험: 메모 더하기 → 파일에 저장됐는지, 웹 패널 고정 → 열기 → 제목이 오는지 → 닫으면 페이지가 닫히는지 ("side ok")
- [ ] README·CHANGELOG·design §20
- [ ] Commit → 공개 검사 → push dev → CI 녹색 → main
