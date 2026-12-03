# 읽기 도구 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 다른 브라우저의 읽기 기능을 Eve에 더한다: 읽기 모드(+ AI 요약, 사파리), 소리 내어 읽기(엣지), 글자를 고르면 바로 검색·번역·AI(웨일), AI 번역(페이지·고른 글).

**Architecture:** 읽기 모드는 페이지 안에 넣는 JS가 본문을 골라 페이지 위에 깨끗한 덮개(`#eve-reader`, Shadow DOM)로 다시 그린다. 덮개의 버튼(요약·읽기·크기·닫기)과 글자 고르기 칩(`#eve-pick`)은 콘솔 신호(`__eve_read__:…`)로 앱에 알린다. 소리 내어 읽기는 크롬 엔진의 `speechSynthesis`(OS 음성, 비용 없음)를 쓴다. AI 요약·번역은 사용자가 연결한 AI(`eve-ai`)에 도구 하나씩(`summarize`, `translate`)으로 보낸다.

**Tech Stack:** Rust, egui 0.37, CEF, 기존 `eve-ai`

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` 6절 표 (웨일: 드래그해서 바로 검색·번역 / 엣지: 소리 내어 읽기 / 사파리: 읽기 모드 위에 AI 요약), 만드는 순서 6

## Global Constraints

- 공개 저장소: `bash tools/check-public.sh`, `cargo fmt --all -- --check`, 워크스페이스 clippy `-D warnings`
- 비용 없이: 음성은 OS 음성(`speechSynthesis`), 번역·요약은 사용자가 연결한 AI. 연결이 없으면 "먼저 AI를 연결해 주세요"
- AI 권한: "AI를 쓰지 않을 사이트"에서는 요약·번역·AI 묻기를 하지 않는다. 보내는 글은 AI 권한의 개인정보 가리기(`mask_private`)를 따른다. 입력칸 값은 보내지 않는다
- 페이지에서 온 글은 믿지 않는다: 신호 길이 제한, 읽기 모드 본문은 `<script>`·`on*` 속성·`javascript:` 주소를 지우고 복사한다
- 모든 기능은 마우스와 키보드 둘 다로 (팔레트 명령 + 페이지 안 버튼)
- OS 엔진 탭에서는 쓸 수 없다 → 알림 한 줄

## Review Focus

1. 읽기 모드에서 빠져나오지 못함 → Esc·닫기 버튼·같은 명령 다시·페이지 이동 모두 닫는다
2. 본문을 못 찾는 페이지(검색 결과·앱 같은 페이지) → "읽기 모드로 볼 글을 찾지 못했습니다" 알림, 덮개를 띄우지 않는다
3. 고르기 칩이 입력칸·비밀번호 칸에서 뜨면 거슬리고 위험 → 입력칸·편집 영역 안의 선택에는 뜨지 않는다, 설정으로 끌 수 있다
4. 번역이 페이지를 망가뜨림 → 글 마디(text node)만 바꾸고 "원래대로"로 정확히 되돌린다. 번역 수가 맞지 않는 답은 버린다
5. 소리 내어 읽기가 탭을 바꿔도 계속됨 → 탭 전환·페이지 이동·읽기 모드 닫기에서 멈춘다

---

### Task 1: 읽기 모드

**Files:** Create `crates/eve-app/src/reader.rs` (JS·신호), `crates/eve-app/src/window/reader.rs`; Modify `window.rs`, `crates/eve-ui/src/command.rs`, `crates/eve-ui/src/chrome.rs` (도구 줄·주소칸 옆 "읽기" 버튼은 넣지 않는다: 팔레트·단축키 Ctrl/Cmd+Shift+R)

**Interfaces:**
- Produces:
  - `reader::READER_JS` (토글: 열려 있으면 닫는다), `reader::READER_CLOSE_JS`
  - 신호 `__eve_read__:none` (본문 없음), `__eve_read__:open`, `__eve_read__:close`, `__eve_read__:summary`, `__eve_read__:speak`
  - `enum ReadSignal { None, Open, Close, Summary, Speak }`, `parse_read(msg) -> Option<ReadSignal>`
  - 명령 `ToggleReader`; 팔레트 "읽기 모드"
  - `Browser.reading: Option<TabId>`
- 본문 고르기: `article`·`main`·`[role=main]` 먼저, 없으면 `<p>` 글자 수가 가장 많은 조상. 글자 300자 미만이면 없음
- 덮개: 제목·사이트 이름 + 본문(문단·제목·목록·인용·그림·코드), 폭 680px 가운데, 다크 모드면 어둡게. 위 도구 줄: "AI 요약" "소리 내어 읽기" "가−" "가+" "닫기"

- [ ] **Step 1: 실패하는 테스트** — `parse_read` (모든 신호·모르는 것 None), `READER_JS`가 `script`를 지우고 `on` 속성·`javascript:`를 막는 코드와 Esc 처리를 포함, 팔레트 "읽기 모드" → `ToggleReader`
- [ ] **Step 2–4:** 구현·통과 (`cargo test -p eve-ui`, `cargo test -p eve-app --bin eve`)
- [ ] **Step 5: Commit** `app: 읽기 모드`

### Task 2: AI 요약 (읽기 모드 위)

**Files:** Create `crates/eve-ai/src/read.rs`; Modify `crates/eve-app/src/window/reader.rs`, `reader.rs` (`ARTICLE_TEXT_JS`, `summary_js(text)`)

**Interfaces:**
- Produces: `eve_ai::read::{SUMMARY_SYSTEM, summary_tool(), Summary { points: Vec<String> }, Summary::from_message}` — 요점 3~5개, 각 200자 이하
- 신호 `summary` → 본문 글(최대 12,000자, 가리기 적용) → AI → 덮개 맨 위 요약 상자에 넣는다 (`textContent`로, HTML 아님). 진행 중 "요약하는 중…", 실패는 상자 안 한 줄
- 명령 `AiSummarize` (팔레트 "AI로 이 페이지 요약", 읽기 모드가 아니면 읽기 모드를 열고 요약)

- [ ] **Step 1: 실패하는 테스트** — 도구 입력 읽기(요점 수·길이 자르기·빈 답 오류·도구 없음 오류), `summary_js`가 `textContent`만 쓴다, AI 금지 사이트·연결 없음이면 AI를 부르지 않고 알림
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: 읽기 모드 AI 요약`

### Task 3: 소리 내어 읽기

**Files:** Modify `reader.rs` (`SPEAK_JS`, `SPEAK_STOP_JS`, `speak_rate_js(f32)`), `window/reader.rs`, `command.rs`

**Interfaces:**
- Produces: 명령 `ReadAloud` (팔레트 "소리 내어 읽기", 읽기 모드면 본문, 아니면 고른 글 또는 본문), `ReadAloudStop`, 덮개 버튼이 "멈추기"로 바뀐다
- 문단마다 `SpeechSynthesisUtterance` (페이지 언어 `lang`), 읽는 문단을 옅게 칠한다. 음성이 없으면 `__eve_read__:novoice` → "이 컴퓨터에 쓸 수 있는 음성이 없습니다"
- `Browser.speaking: Option<TabId>`: 탭 전환·이동·읽기 모드 닫기에서 멈춘다

- [ ] **Step 1: 실패하는 테스트** — `SPEAK_JS`가 `speechSynthesis.cancel`로 시작하고 `onend`로 다음 문단, `novoice` 신호, 팔레트 두 명령(읽는 중이면 "멈추기"만)
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: 소리 내어 읽기`

### Task 4: 글자를 고르면 바로 검색·번역·AI

**Files:** Modify `reader.rs` (`PICK_JS`), `window/reader.rs`, `crates/eve-app/src/settings.rs` (`pick_chip: bool`, 기본 켬), `eve-ui/src/settings.rs` (설정 창 스위치 "글자를 고르면 검색 칩"), `command.rs`

**Interfaces:**
- Produces: 신호 `__eve_pick__:<동작>:<글>` (동작 `search`·`translate`·`ask`, 글은 `encodeURIComponent`, 2,000자까지), `parse_pick(msg) -> Option<(PickAct, String)>`
- 칩: 선택 끝(마우스를 뗀 뒤) 아래 8px에 "검색 · 번역 · AI에게" 세 단추 (Shadow DOM, 화면 안으로 맞춤). 스크롤·다른 곳 클릭·Esc면 사라진다. 입력칸·`contenteditable` 안이면 뜨지 않는다
- 검색: 새 탭 `resolve_input(글)`; AI에게: AI 패널을 열고 `"이 글에 대해: «글»"`을 입력칸에 채운다 (보내지 않는다); 번역: Task 5의 고른 글 번역

- [ ] **Step 1: 실패하는 테스트** — `parse_pick` (세 동작·디코드·길이 제한·모르는 동작 None), `PICK_JS`가 `isContentEditable`·`INPUT`·`TEXTAREA`를 건너뛴다, 설정 왕복·기본 켬, 설정 스위치를 누르면 명령
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: 글자를 고르면 검색·번역·AI`

### Task 5: AI 번역 (고른 글·페이지)

**Files:** Modify `crates/eve-ai/src/read.rs` (`TRANSLATE_SYSTEM`, `translate_tool()`, `Translation::from_message(m, n)`), `reader.rs` (`COLLECT_TEXT_JS`, `apply_translation_js`, `RESTORE_JS`), `window/reader.rs`, `command.rs`, `eve-ui` 카드

**Interfaces:**
- 고른 글: AI가 한국어로 (한국어면 영어로) → 페이지 위 가운데 카드(원문 한 줄·번역·"복사"·"닫기"), 사이트 부스트 카드와 같은 자리
- 페이지: 보이는 글 마디를 최대 200개·8,000자 모아 번호와 함께 보낸다 → 같은 수의 번역을 받아 마디 글만 바꾼다 (원문은 `WeakMap`에 보관). 명령 `TranslatePage`, `TranslateRestore`; 팔레트 "AI로 이 페이지 번역" / "번역 원래대로"
- `Translation { items: Vec<String> }`, 수가 다르면 오류 "번역이 맞지 않아 적용하지 않았습니다"

- [ ] **Step 1: 실패하는 테스트** — 수가 맞는 답만 받기·각 항목 길이 제한, `apply_translation_js`가 `textContent`/`nodeValue`만 쓴다, `RESTORE_JS`, 카드의 복사·닫기 명령, 팔레트
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: AI 번역`

### Task 6: 연기 시험·문서·main

- [ ] 시험 페이지 `tests/pages/article.html` (제목·문단 여러 개·광고 div·스크립트): 읽기 모드 열기 → 덮개에 본문 문단이 있고 광고·스크립트가 없는지 → 닫기 ("reader ok"); `PICK_JS` 신호로 검색 → 새 탭이 검색 주소 ("pick ok")
- [ ] README·CHANGELOG·design §18
- [ ] Commit → 공개 검사 → push dev → CI 녹색 → main
