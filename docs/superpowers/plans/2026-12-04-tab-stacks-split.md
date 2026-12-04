# 탭 쌓기·끌어서 분할 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 비발디의 탭 쌓기·분할 화면을 Eve에 더 낫게 가져온다: 탭을 끌어 순서 바꾸기, 탭 위에 놓아 쌓기, 페이지 위에 놓아 분할, 분할 배치 저장·열기.

**Architecture:** 탭 목록에서 끌기는 eve-ui가 알아내고 `Action::MoveTab`·`Command::StackTabs`·`Command::DropOnPage`로 앱에 알린다. 쌓기는 탭마다 `stack: Option<u32>`(같은 쌓기는 늘 붙어 있다)로 두고, 세로 탭은 접히는 묶음 줄, 상단 탭은 묶음 하나(수 표시)로 그린다. 배치 저장은 공간 설정에 `layout=` 줄로 남긴다.

**Tech Stack:** Rust, egui 0.37, 기존 eve-ui·eve-app

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` 6절 표 (비발디: 탭 쌓기·분할 화면 → 끌어서 분할, 배치 저장, 공간별 테마), 만드는 순서 6

## Global Constraints

- 공개 저장소: `bash tools/check-public.sh`, `cargo fmt --all -- --check`, 워크스페이스 clippy `-D warnings`
- 모든 기능은 마우스와 키보드 둘 다로 (끌기 + 팔레트·우클릭 메뉴)
- 공간별 테마는 이미 있다 (공간마다 `theme`) — 이 계획에서 하지 않는다
- 옛 설정 파일은 그대로 읽는다 (새 줄이 없으면 쌓기·배치 없음)
- 분할은 지금처럼 2~4개(`panes::MAX_TILES`)

## Review Focus

1. 끌기와 누르기가 섞임 → 4px 넘게 움직여야 끌기, 그보다 적으면 지금처럼 누르기(탭 고르기)
2. 끌다가 창 밖에서 놓거나 Esc → 아무것도 바뀌지 않는다
3. 쌓기 안의 탭을 닫거나 다른 데로 옮겨 하나만 남으면 → 쌓기가 풀린다 (묶음 줄이 탭 하나만 감싸지 않는다)
4. 접힌 쌓기 안에 지금 탭이 있음 → 지금 탭이 안 보이면 안 된다: 지금 탭이 든 쌓기는 늘 펼쳐 보인다
5. 저장한 배치를 열 때 같은 주소의 탭이 이미 있음 → 새로 열지 않고 그 탭을 쓴다

---

### Task 1: 탭 끌어서 순서 바꾸기

**Files:** Modify `crates/eve-ui/src/chrome.rs` (tab_row → 끌기, 세로·상단 목록), `crates/eve-app/src/window.rs` (`move_tab`)

**Interfaces:**
- Produces: `Action::MoveTab { from: usize, to: usize }` (`to`는 옮긴 뒤 자리), `ChromeState.drag: Option<TabDrag { from, grab: Pos2 }>`
- pure fn `drop_slot(rows: &[Rect], pointer: Pos2, vertical: bool) -> Drop` — `Drop::Between(usize) | Drop::Onto(usize) | Drop::None`. 행의 가운데 50%면 `Onto`, 위·아래(상단 탭은 왼쪽·오른쪽) 25%면 `Between`
- 끄는 동안: 끄는 탭은 옅게, 놓일 자리에 강조색 2px 선. 4px 넘게 움직여야 끌기 시작
- 앱: 탭 순서와 `active`·`tiles`(TabId라 그대로)를 함께 옮긴다

- [ ] **Step 1: 실패하는 테스트** — `drop_slot` (행 위쪽 25% → Between(i), 가운데 → Onto(i), 마지막 행 아래 → Between(n), 목록 밖 → None, 상단 탭은 x로), 세로 탭 0번을 끌어 2번 아래에 놓으면 `MoveTab{from:0,to:2}`, 2px만 움직이면 `Activate`만, 끄는 중 Esc → 액션 없음
- [ ] **Step 2–4:** 구현·통과 (`cargo test -p eve-ui`, `cargo test -p eve-app --bin eve`)
- [ ] **Step 5: Commit** `ui: 탭 끌어서 순서 바꾸기`

### Task 2: 탭 쌓기

**Files:** Modify `crates/eve-app/src/tabs.rs` (`Tab.stack`), `settings.rs` (`SavedTab.stack`, `stack_name=`), `window.rs`, `crates/eve-ui/src/chrome.rs`, `command.rs`

**Interfaces:**
- Produces:
  - `TabView.stack: Option<u32>`, `Frame.stacks: &[StackView { id: u32, name: String, collapsed: bool }]`
  - pure fn `chrome::tab_rows(tabs: &[TabView], stacks: &[StackView], active: usize) -> Vec<Row>` — `Row::Tab { i, indent: bool } | Row::Stack { id, count }`. 접힌 쌓기는 구성 탭을 빼되 지금 탭이 든 쌓기는 펼친다
  - 명령 `StackTabs { from: usize, onto: usize }` (끌어 놓기·우클릭 "이 탭과 쌓기" → 팔레트), `Unstack(usize)` (우클릭 "쌓기에서 빼기"), `ToggleStack(u32)` (묶음 줄 누르기), `RenameStack(u32, String)` (팔레트 "쌓기 이름: …")
  - 상단 탭: 쌓기는 칩 하나 (지금 구성 탭 제목 + 수 배지). 누르면 그 쌓기의 마지막으로 본 탭, 우클릭 메뉴에 구성 탭 목록
- 규칙: 같은 쌓기는 늘 붙어 있다 (`StackTabs`는 `from`을 `onto` 바로 뒤로 옮긴다). 구성이 하나 남으면 풀린다. 새 쌓기 이름 기본값은 `onto` 탭의 사이트 이름
- 설정: 탭 줄에 `|stack=3`, 공간에 `stack=3:이름:0|1`(접힘). 없으면 쌓기 없음

- [ ] **Step 1: 실패하는 테스트** — `tab_rows` (접힘·펼침·지금 탭이 든 쌓기는 펼침), 묶음 줄 누르기 → `ToggleStack`, Onto 놓기 → `StackTabs`, 앱 함수 `stack_tabs`·`unstack`·탭 닫기로 하나 남으면 풀림 (eve-app의 순수 함수 `tabs::restack(&mut [Option<u32>])`로), 설정 왕복·옛 파일
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: 탭 쌓기`

### Task 3: 끌어서 분할

**Files:** Modify `crates/eve-ui/src/chrome.rs`, `crates/eve-ui/src/panes.rs`, `window.rs`

**Interfaces:**
- Produces: `Command::DropOnPage { tab: usize, side: Side }` (`Side::Left | Side::Right`)
- 탭을 페이지 위로 끌면 페이지 왼쪽·오른쪽 절반에 반투명 강조색 덮개와 "왼쪽에 나란히"/"오른쪽에 나란히" 글. 놓으면 지금 탭과 나란히 (이미 타일이면 그 칸 옆에 더한다, 최대 4)
- 지금 탭을 자기 페이지에 놓으면 아무것도 하지 않는다

- [ ] **Step 1: 실패하는 테스트** — 페이지 오른쪽에 놓으면 `DropOnPage{tab, Right}`, 덮개 글이 보인다, 지금 탭은 덮개 없음, 앱의 순수 함수 `panes::insert_tile(tiles, active, new, side) -> Vec<TabId>` (왼쪽·오른쪽·가득 참)
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: 끌어서 분할`

### Task 4: 분할 배치 저장·열기

**Files:** Modify `crates/eve-app/src/settings.rs` (`SpaceCfg.layouts: Vec<Layout { name, ratio, urls }>`), `window.rs`, `command.rs`

**Interfaces:**
- Produces: 명령 `SaveLayout(String)` (팔레트 "배치 저장" → 이름 입력 "배치 저장 <이름>", 타일일 때만), `OpenLayout(usize)` (팔레트 "배치: <이름>"), `DeleteLayout(usize)` (팔레트 "배치 지우기: <이름>")
- 설정 `layout=<이름>\t<가로>,<세로>\t<주소>\t<주소>…` (이름 60자, 공간당 20개, http·https·file 주소만)
- 열기: 같은 주소의 탭이 있으면 그 탭, 없으면 새 탭. 그 탭들로 타일을 만들고 비율을 되살린다

- [ ] **Step 1: 실패하는 테스트** — 설정 왕복·잘못된 줄 무시·개수 제한, 팔레트 (타일일 때만 "배치 저장", 저장한 배치마다 열기·지우기), 같은 이름이면 덮어쓰기
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: 분할 배치 저장`

### Task 5: 연기 시험·문서·main

- [ ] 연기 시험: 탭 셋을 열고 `MoveTab`·`StackTabs`·`DropOnPage`를 명령으로 보내 순서·쌓기·타일 수를 확인 ("stack ok"), 배치 저장 → 타일 풀기 → 열기 ("layout ok")
- [ ] README·CHANGELOG·design §19
- [ ] Commit → 공개 검사 → push dev → CI 녹색 → main
