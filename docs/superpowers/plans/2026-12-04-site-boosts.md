# 사이트 부스트 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 사이트마다 "눌러서 요소 숨기기", 글꼴·색 바꾸기, AI에게 "이 사이트 깔끔하게"를 더해 기존 사이트 꾸미기(다크·복사 막기 풀기·사용자 CSS)를 Arc Boosts처럼 만든다.

**Architecture:** 설정은 지금처럼 `site::SiteCfg`(호스트별)에 더하고, 모든 꾸미기는 이미 있는 `<style id="eve-site">` 한 곳에 CSS로 합친다 (`page_script`). 요소 고르기는 페이지에 넣는 작은 JS가 맡고, 고른 결과는 콘솔 신호(`__eve_zap__:`)로 앱에 온다. AI 정리는 페이지 구조 요약(태그·id·class·역할·짧은 글·크기)을 JS로 읽어 `eve-ai`의 도구 하나(`clean_site`)에 보내고, 받은 선택자를 검증해 미리보기 → 적용/되돌리기.

**Tech Stack:** Rust, egui 0.37, CEF(크롬 엔진), 기존 `eve-ai` 백엔드

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` 7절 "사이트 꾸미기(Arc Boosts처럼): 클릭해서 요소 숨기기, 글꼴·색 바꾸기, AI에게 '이 사이트 깔끔하게'"

## Global Constraints

- 공개 저장소: `bash tools/check-public.sh` 통과, 푸시 전에 `cargo fmt --all -- --check`·워크스페이스 clippy `-D warnings`
- 비용 없이: 새 유료 서비스 없음. AI 정리는 사용자가 연결한 AI를 쓰고, 연결이 없으면 "먼저 AI를 연결해 주세요"
- AI 권한: "AI를 쓰지 않을 사이트"에서는 AI 정리를 하지 않는다. 페이지에서 AI에 보내는 것은 구조 요약뿐 (입력칸 값·비밀번호 칸 내용은 보내지 않는다)
- 선택자는 믿지 않는다 (페이지 JS·AI가 만든 것): 200자 이하, `{ } < > ;`·줄바꿈 없음, `html`·`body`·`:root`·`*` 단독 금지, 사이트당 100개까지
- 모든 기능은 마우스와 키보드 둘 다로 (팔레트 명령 + 사이트 패널)
- OS 엔진 탭에서는 쓸 수 없다 (크롬 엔진 기능) → 명령은 알림 한 줄

## Review Focus

1. 요소 고르기 중 페이지의 클릭·링크가 실행되면 안 된다 → 고르기 모드의 클릭은 페이지에 전달되지 않는다 (캡처 단계에서 막음)
2. 고르기 모드에서 빠져나오지 못하는 경우 → Esc(페이지)·배너의 "끝내기"·탭 전환·페이지 이동 모두 끝낸다
3. 넓은 영역(본문 전체)을 숨겨 사이트가 빈 화면이 되는 경우 → 검증이 `html/body`를 막고, 패널의 "모두 다시 보이기"로 한 번에 되돌린다
4. AI가 엉뚱한 선택자를 주는 경우 → 검증을 통과한 것만, 미리보기에서 "되돌리기"면 아무것도 저장하지 않는다
5. 설정 파일 왕복 → 숨김·글꼴·색이 다음 실행에도 남고, 옛 설정 파일도 그대로 읽힌다

---

### Task 1: 설정 모델 (숨김·글꼴·색)

**Files:** Modify `crates/eve-app/src/site.rs`

**Interfaces:**
- Produces:
  - `SiteCfg { dark, unlock, css, hide: Vec<String>, font: SiteFont, hue: u16 }`
  - `enum SiteFont { Original, Sans, Serif, Mono }` + `key()`/`from_key()`/`label()`
  - `pub fn valid_selector(s: &str) -> bool`, `pub const MAX_HIDE: usize = 100`
  - `SiteCfg::add_hide(sel) -> bool` (검증·중복 제거·최대 수)
  - `boost_css(cfg) -> String` (숨김 `display:none!important`, 글꼴 `font-family`, 색 `filter:hue-rotate` + 그림·영상은 반대로 돌림)
  - 설정 줄 `site.hide=호스트<탭>선택자`, `site.font=호스트<탭>sans`, `site.hue=호스트<탭>120`

- [ ] **Step 1: 실패하는 테스트** — `valid_selector`(허용·거부 예), `add_hide` 중복·최대, `boost_css`에 각 값, `page_script`가 숨김을 포함, `to_lines`→`apply_line` 왕복, `is_empty`
- [ ] **Step 2:** `cargo test -p eve-app --bin eve site` → 컴파일 실패
- [ ] **Step 3:** 구현
- [ ] **Step 4:** 통과
- [ ] **Step 5: Commit** `app: 사이트 꾸미기 설정에 숨김·글꼴·색`

### Task 2: 눌러서 요소 숨기기

**Files:** Create `crates/eve-app/src/window/boost.rs`; Modify `site.rs` (`ZAP_JS`, `zap_stop_js`, `parse_zap`), `window.rs` (콘솔 신호·탭 전환·이동 시 끝내기), `crates/eve-ui/src/{command.rs,site.rs,chrome.rs}`

**Interfaces:**
- Consumes: Task 1
- Produces:
  - 명령 `ZapStart`, `ZapEnd`, `UnhideAll`; 팔레트 "요소 숨기기 (눌러서 고르기)", "숨긴 요소 모두 다시 보이기"
  - 콘솔 신호 `__eve_zap__:<선택자>` (하나 골랐다), `__eve_zap_end__` (Esc)
  - `Frame.zapping: bool` → 페이지 위 가운데에 배너 "숨길 부분을 누르세요 · Esc 끝내기" + "끝내기" 버튼
  - 사이트 패널: "요소 숨기기" 줄(누르면 고르기 시작, 패널 닫힘), 숨긴 것이 있으면 "숨긴 요소 N개 · 모두 보이기"

- [ ] **Step 1: 실패하는 테스트** — `parse_zap`, `ZAP_JS`가 캡처 단계 click 막기·Esc 신호 포함, 팔레트 두 명령, 배너가 세 배치에서 화면 안·눌러서 `ZapEnd`
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: 눌러서 요소 숨기기`

### Task 3: 글꼴·색

**Files:** Modify `crates/eve-ui/src/site.rs` (패널에 글꼴 칩 4개·색 견본 7개), `command.rs` (`SetSiteFont(String)`, `SetSiteHue(u16)`), `window.rs`

- [ ] **Step 1: 실패하는 테스트** — 패널에서 칩·견본을 누르면 해당 명령, 패널이 화면 안
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: 사이트 글꼴·색 바꾸기`

### Task 4: AI "이 사이트 깔끔하게"

**Files:** Create `crates/eve-ai/src/boost.rs`; Modify `crates/eve-app/src/window/boost.rs`, `site.rs` (`OUTLINE_JS`), `command.rs` (`AiCleanSite`, `AiCleanApply`, `AiCleanUndo`), `eve-ui/src/site.rs` (미리보기 카드)

**Interfaces:**
- Produces: `eve_ai::boost::{SYSTEM, clean_tool(), CleanIdea { hide: Vec<String>, summary: String }, CleanIdea::from_message}`

- [ ] **Step 1: 실패하는 테스트** — 도구 입력 읽기(잘못된 선택자 버림·최대 수), 답에 도구가 없으면 오류, 패널 미리보기 카드의 적용·되돌리기
- [ ] **Step 2–4:** 구현·통과
- [ ] **Step 5: Commit** `app: AI로 사이트 깔끔하게`

### Task 5: 연기 시험·문서·main

- [ ] 연기 단계 `Boost`: 시험 페이지에 숨김 선택자 하나를 신호로 넣고 → 다시 불러온 뒤 그 요소가 `display:none`인지 JS로 확인 → "boost ok"
- [ ] README·CHANGELOG·design §17
- [ ] Commit → 공개 검사 → push dev → CI 녹색 → main
