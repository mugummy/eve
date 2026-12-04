# 위험한 사이트 경고 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 구글 서비스 없이, 공개 악성·피싱 도메인 목록으로 이 컴퓨터 안에서 확인해 위험한 사이트로 가기 전에 경고 화면을 띄운다.

**Architecture:** eve-shield에 `guard` 모듈을 둔다: 호스트 목록을 읽어 64비트 해시의 정렬 배열로 가진다(도메인 하나에 8바이트, 약 18,000개 → 약 150 KB). 일주일마다 광고 목록과 같은 방식으로 새로 받는다. 앱의 요청 필터가 문서(페이지 이동) 요청에서 호스트와 그 상위 도메인을 확인하고, 걸리면 막고 그 페이지를 앱에 알린다. 앱은 그 탭 페이지 자리에 egui 경고 카드를 그린다 ("안전한 곳으로 돌아가기" / "위험을 알고 계속"). 걸린 사이트의 iframe은 조용히 막는다.

**Tech Stack:** Rust, 기존 eve-shield·eve-net·eve-ui·eve-app

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` "설계자가 정한 것" — 피싱·악성 사이트 경고

## Global Constraints

- 공개 저장소: `bash tools/check-public.sh`, `cargo fmt --all -- --check`, 워크스페이스 clippy `-D warnings`
- 목록은 저장소에 넣지 않고 실행 중에 받는다 (돈 드는 서비스·구글 서비스 없음). 방문 주소를 밖으로 보내지 않는다
- 목록 (malware-filter, 12시간마다 갱신되는 공개 목록. 받아서 쓰기만 한다):
  - 악성 코드: `https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-hosts.txt` (URLhaus 기반)
  - 피싱: `https://malware-filter.gitlab.io/malware-filter/phishing-filter-hosts.txt` (OpenPhish·PhishTank·IPThreat 기반)
- 옛 설정 파일은 그대로 읽는다 (새 줄 `safe_browsing`이 없으면 켬)
- 경고 화면은 마우스와 키보드 둘 다: Enter·Esc = 돌아가기, "계속"은 마우스 또는 팔레트 "위험 경고 무시하고 열기"

## Review Focus

1. 목록을 아직 못 받았거나 받다 실패함 → 아무것도 막지 않는다 (경고도 없음), 오류 페이지를 목록으로 저장하지 않는다
2. 걸린 사이트의 하위 도메인 (`a.evil.test`) → 경고. 형제·상위 (`good.test`, `test`) → 아님. 대소문자·끝의 점 무시
3. "계속"을 누름 → 이 실행 동안 그 호스트는 다시 묻지 않는다 (다시 시작하면 다시 경고)
4. 돌아갈 곳이 없는 새 탭에서 바로 걸림 → "돌아가기"는 새 탭 화면으로
5. 경고 중인 탭에서 주소창으로 다른 곳에 가면 경고가 사라진다

---

### Task 1: 위험 목록 (eve-shield `guard`)

**Files:** Create `crates/eve-shield/src/guard.rs`; Modify `crates/eve-shield/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub enum Threat { Malware, Phishing }`
  - `pub struct Guard` — `pub fn from_lists(malware: &str, phishing: &str) -> Guard`, `pub fn check(&self, host: &str) -> Option<Threat>` (호스트와 상위 도메인, 라벨 2개 이상까지), `pub fn len(&self) -> usize`, `pub fn is_empty`, `pub fn add_for_test(&mut self, host: &str, t: Threat)`
  - 목록 형식: `0.0.0.0 host`·`127.0.0.1 host`·`host` 줄, `#`·`!` 주석·빈 줄 무시. 호스트는 소문자, 끝의 점 제거
  - `pub const GUARD_SOURCES: [(&str, &str, Threat); 2]`, `pub fn guard_needs_update(dir) -> bool` (7일), `pub fn guard_update(dir) -> Result<usize, String>` (받은 글에 `0.0.0.0 ` 줄이 하나도 없으면 오류, 저장하지 않음), `pub fn guard_load(dir: Option<&Path>) -> Guard` (없으면 빈 Guard)
  - 파일 `filters/guard-malware.txt`, `filters/guard-phishing.txt`

- [ ] **Step 1: 실패하는 테스트** — 형식 읽기(주석·IP 접두·맨 호스트), 하위 도메인은 걸림·형제·상위·다른 TLD는 아님, 대소문자·끝 점, 피싱과 악성 둘 다 있으면 악성, 빈 Guard는 아무것도 막지 않음, 크기(항목당 8바이트), `guard_update`가 오류 페이지를 저장하지 않음(가짜 글 검사 함수 `looks_like_hosts`)
- [ ] **Step 2–4:** 구현·통과 (`cargo test -p eve-shield`)
- [ ] **Step 5: Commit** `shield: 위험한 사이트 목록`

### Task 2: 경고 화면 (앱·UI)

**Files:** Create `crates/eve-ui/src/danger.rs`; Modify `crates/eve-ui/src/chrome.rs` (`Frame.danger`), `command.rs`, `settings.rs`; `crates/eve-app/src/window/hooks.rs` (필터), `window.rs`, `settings.rs`

**Interfaces:**
- Consumes: Task 1의 `Guard`, `Threat`, `guard_load`, `guard_update`
- Produces:
  - `pub struct DangerView { pub host: String, pub url: String, pub phishing: bool }`, `Frame.danger: Option<&DangerView>`: 페이지 자리 전체에 경고 카드 (빨간 방패 아이콘, 제목 "위험한 사이트입니다", 본문: 피싱이면 "비밀번호·카드 번호를 훔치려는 사이트로 알려져 있습니다", 악성이면 "컴퓨터에 해로운 프로그램을 퍼뜨리는 사이트로 알려져 있습니다", 호스트 한 줄, 강조 단추 "안전한 곳으로 돌아가기", 그 아래 작은 글 단추 "위험을 알고 계속", 맨 아래 출처 "공개 목록(malware-filter)으로 이 컴퓨터에서 확인했습니다"). 덮개라서 아래 페이지는 마우스를 받지 않는다
  - 명령 `DangerBack`, `DangerProceed`, `ToggleSafeBrowsing`. 경고 중 Enter·Esc → `DangerBack`. 팔레트 "위험 경고 무시하고 열기"(경고 중일 때만), "위험한 사이트 경고 켜기/끄기"
  - 설정 "탭과 창 → 위험한 사이트 경고", 설정 줄 `safe_browsing` (기본 켬)
  - 앱 필터 `hooks::guard_check(guard, allowed, hits) `: 문서·프레임 요청의 호스트가 걸리고 이번 실행에서 허락하지 않았으면 `Block`. 문서면 `(PageId, url, Threat)`를 `hits`에 넣는다. 광고 차단 필터 앞에서 부른다
  - 앱: `hits`를 매 장 비우며 그 탭에 `danger`를 둔다. 돌아가기 = 뒤로 갈 수 있으면 뒤로, 아니면 새 탭 화면으로. 계속 = 호스트를 허락 목록에 넣고 그 주소를 다시 연다. 탭이 다른 주소로 가면(`UrlChanged`가 다른 호스트) 경고를 지운다

- [ ] **Step 1: 실패하는 테스트** — eve-ui: 경고 카드 글·단추 → `DangerBack`/`DangerProceed`, Enter·Esc → `DangerBack`, 피싱·악성 문구, 팔레트 항목, 설정 스위치; eve-app: 필터가 걸린 문서를 막고 `hits`에 넣음, 프레임은 막지만 `hits`에 넣지 않음, 허락한 호스트·설정 끔·빈 목록은 통과, 설정 왕복·옛 파일 켬
- [ ] **Step 2–4:** 구현·통과 (`cargo test -p eve-ui`, `cargo test -p eve-app --bin eve`)
- [ ] **Step 5: Commit** `app: 위험한 사이트 경고`

### Task 3: 연기 시험·문서·main

- [ ] 연기 시험: 시험 중에만 `localhost`를 피싱으로 넣고 `http://localhost:8765/hello.html`을 연다 → 경고가 뜬다 → 계속 → 페이지 제목이 온다 ("guard ok")
- [ ] README·CHANGELOG·design §22, 목록 출처 표기 (`docs/licenses` 또는 README의 고마운 곳)
- [ ] Commit → 공개 검사 → push dev → CI 녹색 → main
