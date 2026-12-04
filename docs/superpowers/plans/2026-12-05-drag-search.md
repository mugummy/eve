# 끌어서 검색 (드래그 검색) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 웨일의 드래그 검색을 Eve에 가져온다: 페이지에서 고른 글을 끌어 빈 곳에 놓으면 새 탭에서 검색하고, 링크를 끌어 놓으면 새 탭에서 연다. 그러려면 먼저 화면 밖 그리기(OSR) 페이지 안의 끌어 놓기(입력칸에 글 놓기, 웹 앱의 HTML5 끌기)가 되게 한다.

**Architecture:** CEF OSR은 끌기가 시작되면 `RenderHandler::start_dragging`을 부르고, 앱(우리)이 끌기 동안 `drag_target_*`·`drag_source_*`를 불러 줘야 한다. 지금은 `start_dragging`이 없어 페이지 안 끌기가 바로 취소된다. eve-engine에 순수 상태 기계 `drag::DragSession`을 두고 `start_dragging`·`update_drag_cursor`·마우스 입력에서 그것을 돌린다. 놓은 곳이 받지 않으면(작업 NONE) `PageEvent::DragEnded`의 `accepted: false`로 앱에 알리고, 앱의 순수 함수 `drag_search::action`이 검색·열기를 정한다. 끄는 동안 마우스 옆에 작은 칩("검색: …"/"새 탭에서 열기")을 eve-ui가 그린다.

**Tech Stack:** Rust, cef 158, egui 0.37, 기존 eve-engine·eve-ui·eve-app

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` 만드는 순서 6 ("드래그 검색")

## Global Constraints

- 공개 저장소: `bash tools/check-public.sh`, `cargo fmt --all -- --check`, 워크스페이스 clippy `-D warnings`
- 옛 설정 파일은 그대로 읽는다 (새 줄 `drag_search`가 없으면 켬)
- 끌기는 마우스만의 동작이다. 같은 일은 키보드로도 된다: 글 고르기 칩(검색)·팔레트, 링크는 Ctrl+Enter/가운데 누르기 → 따로 만들 것 없음, 문서에 적는다
- 검색은 기존 검색 엔진 설정을 쓴다 (고르기 칩 "검색"과 같은 길: 주소처럼 보여도 검색)

## Review Focus

1. 페이지 안 끌어 놓기 (글을 입력칸에 놓기, 목록 순서 바꾸는 웹 앱) → 받는 곳이 있으면 검색하지 않고 페이지가 받는다
2. 조금만 끌었다 놓음 (40 px 미만) → 아무것도 열지 않는다 (실수로 누른 것)
3. 끄는 중 Esc → 끌기 취소, 아무것도 열지 않는다
4. 끄는 중 마우스가 페이지 밖(탭 줄·옆 패널)으로 나가 놓음 → 페이지는 끌기를 끝내고(멈춘 끌기가 남지 않음), 검색하지 않는다
5. `javascript:`·`data:` 링크를 끌어 놓음 → 열지 않는다 (http·https·file만)

---

### Task 1: 엔진 OSR 끌어 놓기

**Files:** Create `crates/eve-engine/src/drag.rs`; Modify `api.rs` (`PageEvent`, `Engine::cancel_drag`), `cef_backend/render.rs` (`start_dragging`, `update_drag_cursor`), `cef_backend/input.rs`·`mod.rs` (끄는 동안 마우스·Esc를 끌기로), `client.rs` (`Shared.drags`), `fake.rs`

**Interfaces:**
- Produces:
  - `pub struct DragSession { text: String, link: Option<String>, start: (f32,f32), entered: bool, op: u32 }` 과 순수 단계 `fn on_move(&mut self, x, y) -> DragStep { Enter | Over }`, `fn on_up(&mut self, x, y) -> DragEnd { drop: bool, moved: f32 }` (`drop` = 받는 곳이 있음 = op ≠ 0), `fn cancel(&mut self)`
  - `PageEvent::DragStarted { text: String, link: Option<String> }`, `PageEvent::DragAccept(bool)` (받는 곳이 바뀔 때만), `PageEvent::DragEnded { text: String, link: Option<String>, accepted: bool, moved: f32, canceled: bool }`
  - `Engine::cancel_drag(&mut self, id: PageId)` (마우스가 페이지 밖에서 놓였을 때·Esc): drag_leave + source_ended_at(NONE) + system_drag_ended, `DragEnded { canceled: true }`
  - CEF: `start_dragging` → 세션을 만들고 1을 돌려준다 (`drag_data`의 `fragment_text`, `link_url`, 그리고 `is_link`). 첫 움직임에서 `drag_target_drag_enter(drag_data, ev, allowed_ops)`, 다음부터 `drag_target_drag_over`. 왼쪽 단추를 떼면 받는 곳이 있으면 `drag_target_drop`, 없으면 `drag_target_drag_leave`; 그다음 `drag_source_ended_at(x, y, op)`·`drag_source_system_drag_ended()`. 끄는 동안의 마우스 이동·떼기는 보통 마우스 이벤트로 보내지 않는다

- [ ] **Step 1: 실패하는 테스트** — `drag.rs`: 첫 이동은 Enter·다음은 Over, 받는 곳(op≠0)에서 떼면 drop, op=0이면 drop 아님, `moved`는 시작점에서 거리, cancel 뒤 on_up은 canceled. FakeEngine: `cancel_drag`는 끌기가 없으면 아무 이벤트도 없음
- [ ] **Step 2–4:** 구현·통과 (`cargo test -p eve-engine`)
- [ ] **Step 5: Commit** `engine: 화면 밖 페이지 끌어 놓기`

### Task 2: 끌어서 검색 (앱·UI)

**Files:** Create `crates/eve-app/src/drag_search.rs`; Modify `settings.rs` (`drag_search`), `window.rs`, `crates/eve-ui/src/chrome.rs` (`Frame.drag_hint`), 설정 창 "탭과 창", 팔레트

**Interfaces:**
- Consumes: Task 1의 `PageEvent::DragStarted/DragAccept/DragEnded`, `Engine::cancel_drag`
- Produces:
  - `pub enum DragAct { Search(String), Open(Url) }`, `pub fn action(text: &str, link: Option<&str>, moved: f32) -> Option<DragAct>`: `moved < 40` → None. 링크가 http·https·file이면 Open (글이 있어도 링크가 먼저), 아니면 글(앞뒤 공백 정리, 줄바꿈은 공백, 200자까지)이 비지 않았으면 Search, 그 밖은 None
  - `pub fn hint(text, link) -> Option<String>`: "새 탭에서 열기" / "검색: <글 24자…>"
  - 설정 `drag_search` (기본 켬), 설정 창 "탭과 창"에 "글·링크를 끌어 놓으면 새 탭에서 검색·열기", 팔레트 "끌어서 검색 켜기/끄기"
  - `Frame.drag_hint: Option<&str>`: 받는 곳이 없고 40 px 넘게 끌었을 때 마우스 오른쪽 아래 14 px에 알약 칩(강조색 테두리, 글 12.5)
  - 앱: `DragEnded`가 accepted=false·canceled=false·설정 켬이면 action → Search는 고르기 칩 검색과 같은 길(새 탭 앞으로), Open은 새 탭 앞으로. 끄는 중 마우스를 페이지 밖에서 떼거나 Esc → `cancel_drag`

- [ ] **Step 1: 실패하는 테스트** — `action`: 39 px 짧음 → None, 링크 우선, `javascript:` 링크·빈 글 → None, 긴 글 200자, 줄바꿈 → 공백; `hint` 글 자름; 설정 왕복·옛 파일 켬; eve-ui: `drag_hint`가 있으면 그 글이 보인다
- [ ] **Step 2–4:** 구현·통과 (`cargo test -p eve-ui`, `cargo test -p eve-app --bin eve`)
- [ ] **Step 5: Commit** `app: 끌어서 검색`

### Task 3: 연기 시험·문서·main

- [ ] 연기 시험: 시험 페이지에서 문단을 고르고(JS로 자리 받기) 그 위를 눌러 120 px 아래 빈 곳까지 끌어 놓는다 → 검색 탭이 열린다 ("drag ok"). 끌기가 시작되지 않는 환경이면 "drag skipped" (이유 출력)
- [ ] README·CHANGELOG·design §21
- [ ] Commit → 공개 검사 → push dev → CI 녹색 → main
