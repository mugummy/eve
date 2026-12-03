# 브라우저 전체 확장 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** AI가 말로 만드는 확장이 페이지 안 스크립트에 더해 **브라우저 자체**(탭·공간·버튼과 패널·팔레트 명령·단축키·알림·예약 실행·저장)를 다룬다.
확장 코드는 브라우저 안의 작은 JS 실행기(QuickJS)에서 돌고, 확장당 몇 MB 안에서 별도 프로세스 없이 동작한다.

**Architecture:** 새 크레이트 `eve-ext`가 QuickJS(`rquickjs`)를 감싼 `Host`를 가진다. 확장마다 `Runtime` 하나(메모리 한도·시간 한도가 확장별로 걸리게).
`Host`는 앱을 모른다: 앱이 사건(`Event`)과 지금 상태(`World`: 탭·공간 목록)를 주면 확장이 낸 요청(`Request`: 탭 열기 등)을 돌려준다.
확장이 선언한 버튼·패널·명령·단축키는 `Host`가 들고 있고 앱이 읽어서 Eve 디자인 부품(egui)으로 그린다 — 확장은 화면을 직접 그리지 못한다.
JS 쪽 API(`eve.*`)는 `Host`가 넣는 짧은 JS 머리말이 만들고, 네이티브 함수는 JSON 문자열만 주고받는다.

**Tech Stack:** Rust, `rquickjs` 0.15 (MIT, QuickJS-NG 포함, Windows·macOS 바인딩 동봉), egui 0.37, `eve-ai`, serde_json.

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` 4절 "브라우저 전체에서 돌아가는 확장" (만드는 순서 5의 "확장(브라우저 전체)"). API 이름과 모양은 명세가 만드는 사람에게 맡긴 부분이며 아래에서 정한다.

## Global Constraints

- 확장은 Eve가 허락한 API만 쓴다. 네트워크·쿠키·비밀번호·결제·개인정보(방문 기록·보관함)에 닿는 API는 **만들지 않는다** (= 기본 막기). 페이지 안 스크립트(`js`·`css`)는 지금과 같다
- 권한 이름과 설치 화면 표시 (`eve_ext::PERMS`): `tabs.read` "열린 탭의 주소와 제목을 읽음" (주의) · `tabs.write` "탭을 열고 닫고 옮김" (주의) · `ui` "버튼·패널·팔레트 명령" · `keys` "단축키" · `notify` "알림 표시" · `alarms` "예약 실행" · `storage` "자기 설정 저장" (나머지는 정보). 선언하지 않은 권한의 API를 부르면 JS 오류 `권한 없음: <이름>`
- 설치 = 선언한 권한 허락. 설치 전에 하는 일·권한·코드(페이지 스크립트와 브라우저 코드 둘 다)를 보여 주고 승인해야 설치 (지금과 같음)
- 한도 (확장마다): 메모리 8 MB, 사건 하나 처리 50 ms (넘으면 끊음), 스택 512 KB, 저장 1 MB, 탭 열기 분당 10번, 알림 분당 5번, 예약 간격 최소 1분. 연달아 3번 오류·시간 초과면 그 확장을 끄고 "확장 '<이름>'이(가) 계속 오류를 내서 껐습니다" 알림
- 확장 사건은 한 루프에 최대 64개만 처리하고 나머지는 다음 루프로 (확장끼리 사건을 무한히 주고받아도 화면이 멈추지 않는다)
- 확장 단축키는 `Ctrl+Shift+<A–Z 또는 0–9>`만 (macOS는 ⌘). 브라우저가 쓰는 D·F·J·K·L·R·T·W와 이미 다른 확장이 잡은 키는 거절(JS 오류)
- 확장 UI는 확장 버튼(퍼즐) 하나로 모은다: 버튼·패널을 선언한 켜진 확장이 하나라도 있을 때만 다운로드 버튼 옆에 보인다. 레일·사이드바·상단 세 배치 모두. 패널은 다운로드 패널처럼 버튼에 붙은 카드 (320 너비, 최대 높이 420, 넘치면 스크롤, Esc·바깥 클릭으로 닫힘)
- 모든 조작은 마우스와 키보드로 (팔레트 "확장" → 확장 패널 열기, 확장 명령은 팔레트에 "<확장 이름>: <명령>")
- 기존 `extensions.json`(브라우저 코드 없음)은 그대로 읽힌다. 새 의존성은 `rquickjs`만 (MIT, `deny.toml` 통과, `THIRD_PARTY` 목록에 추가)
- 공개 안전 검사 통과, 실패할 커밋을 올리지 않는다

## Review Focus

1. 무한 반복·메모리 폭주·끝없는 Promise 사슬을 가진 확장 → 50 ms·8 MB에서 끊기고, 3번째에 꺼지며, 브라우저와 다른 확장은 그대로 돈다
2. `tabCreated` 때마다 탭을 여는 확장(사건 폭주) → 분당 10번에서 막히고 화면이 멈추지 않는다
3. 확장 둘이 같은 단축키·같은 명령 id → 두 번째는 오류, 첫 번째가 그대로 동작. 확장을 끄면 그 확장의 버튼·명령·단축키·예약이 모두 사라진다
4. 확장 패널에 아주 긴 글·노드 1,000개·이상한 값(숫자 대신 객체) → 글은 200자, 노드는 50개로 자르고 모르는 노드는 건너뛴다
5. 저장소에 1 MB 넘게 쓰기·깨진 `ext-data` 파일 → 쓰기는 오류, 깨진 파일은 빈 저장소로 시작

---

### Task 1: `eve-ext` — QuickJS 호스트와 `eve.*` API

**Files:**
- Create: `crates/eve-ext/Cargo.toml`, `crates/eve-ext/src/lib.rs` (Host·한도), `crates/eve-ext/src/api.rs` (JS 머리말·네이티브 함수), `crates/eve-ext/src/model.rs` (Event·World·Request·Node·ExtUi·PERMS·단축키)
- Modify: 루트 `Cargo.toml` (members, `rquickjs = "0.15.0"`), `deny.toml` 확인, `THIRD_PARTY*` 목록

**Interfaces:**
- Produces (`eve_ext`):
  - `struct Spec { id: String, name: String, code: String, perms: Vec<String> }`
  - `struct TabInfo { id: u64, url: String, title: String, space: String, active: bool }` · `struct World { tabs: Vec<TabInfo>, spaces: Vec<String>, current_space: String }`
  - `enum Event { Start, TabCreated(TabInfo), TabUpdated(TabInfo), TabClosed(u64), Button, Command(String), Key(String), Ui { id: String, value: Option<String> }, Alarm(String) }` — JS 이름 `start`·`tabCreated`·`tabUpdated`·`tabClosed`·`button`·`command`·`key`·`ui`·`alarm`
  - `enum Request { Open { url: String, background: bool, space: Option<String> }, Close(u64), Activate(u64), Move { tab: u64, space: String }, Mute { tab: u64, on: bool }, Notify(String) }`
  - `enum Node { Text(String), Button { id: String, label: String }, Toggle { id: String, label: String, on: bool }, Input { id: String, placeholder: String, value: String }, Item { id: String, label: String, detail: String } }`
  - `struct ExtUi { button: Option<(String /*title*/, String /*icon*/)>, panel: Vec<Node>, commands: Vec<(String, String)>, keys: Vec<(String, char)> }`
  - `const PERMS: &[(&str, &str, Level)]`, `enum Level { Info, Caution }`, `const API_DOC: &str` (AI에게 줄 영어 API 설명)
  - `struct Host` — `new() -> Host`, `load(&mut self, spec: Spec, data: serde_json::Value) -> Result<(), String>` (코드 실행 + `Start` 사건), `unload(&mut self, id: &str)`, `dispatch(&mut self, id: &str, ev: &Event, world: &World) -> Vec<Request>`, `broadcast(&mut self, ev: &Event, world: &World) -> Vec<(String, Request)>` (사건을 듣는 확장 모두), `tick(&mut self, now: Instant, world: &World) -> Vec<(String, Request)>` (때가 된 예약), `ui(&self, id: &str) -> Option<&ExtUi>`, `ids(&self) -> Vec<String>`, `take_faults(&mut self) -> Vec<(String, String)>` (꺼진 확장 id, 사유), `take_dirty(&mut self) -> Vec<(String, serde_json::Value)>` (바뀐 저장소), `key_owner(&self, c: char) -> Option<(String, String)>`, `memory(&self, id: &str) -> usize`
- JS API (머리말이 `eve`를 만든다): `eve.on(name, fn)` · `eve.tabs.list()`·`eve.tabs.active()`·`eve.spaces.list()` [tabs.read] · `eve.tabs.open(url, {background, space})`·`close(id)`·`activate(id)`·`move(id, space)`·`mute(id, on)` [tabs.write] · `eve.ui.button({title, icon})`·`eve.ui.panel(nodes)`·`eve.commands.add(id, title)` [ui] · `eve.keys.add(id, "Ctrl+Shift+Y")` [keys] · `eve.notify(text)` [notify] · `eve.alarms.every(name, minutes)`·`once(name, minutes)`·`clear(name)` [alarms] · `eve.storage.get(key)`·`set(key, value)`·`remove(key)` [storage] · `console.log` (디버그 출력만). 노드 JSON: `{text}` · `{button:id, label}` · `{toggle:id, label, on}` · `{input:id, placeholder, value}` · `{item:id, label, detail}`. 아이콘 이름: `puzzle star bolt list clock note tabs moon search` (모르는 이름은 puzzle)

- [ ] **Step 1: 실패하는 시험** (`lib.rs`): `start_runs_and_declares_ui` (start에서 버튼·명령·패널 선언 → `ui()`에 보임), `events_reach_listeners_and_make_requests` (`tabCreated` 듣고 `eve.tabs.open` → `Request::Open`), `async_handlers_finish` (`async` 핸들러의 `await` 뒤 요청도 나옴), `missing_permission_throws` (`tabs.write` 없이 `open` → 요청 없음, 오류 메시지에 `권한 없음: tabs.write`), `endless_loop_is_cut_and_third_strike_disables` (`while(true){}` 핸들러: 매번 50 ms 근처에서 끝, 3번째 뒤 `take_faults`에 나오고 `ids()`에서 빠짐), `memory_hog_is_cut` (8 MB 넘게 쌓기 → 오류, 같은 Host의 다른 확장은 정상), `tab_open_rate_limited` (한 사건에서 open 20번 → 요청 10개), `keys_are_validated` (`Ctrl+Shift+Y` ok, `Ctrl+Shift+T`·`Ctrl+Y`·다른 확장이 잡은 키 → 오류; `key_owner('Y')`), `panel_nodes_are_clamped` (노드 1,000개·300자 글·`{text:{}}` → 50개, 200자, 모르는 노드 건너뜀), `storage_round_trips_and_caps` (`set`·`get`, 1 MB 넘는 `set`은 오류, `take_dirty`에 바뀐 값), `alarms_fire_on_tick` (`every('a', 1)` → 59초 tick엔 없고 60초 tick에 `Alarm("a")`; `0.1`분은 1분으로), `unload_removes_everything` (unload 뒤 `ui()`·`key_owner`·예약 없음), `ten_extensions_stay_small` (작은 확장 10개 각 `memory()` < 2 MB)
- [ ] **Step 2: 실패 확인** `cargo test -p eve-ext` → 컴파일 오류
- [ ] **Step 3: 구현.** 확장마다 `Runtime`(`set_memory_limit(8<<20)`, `set_max_stack_size(512<<10)`, 마감 시각 `Rc<Cell<Instant>>`를 읽는 `set_interrupt_handler`)과 `Context::full`. 네이티브 함수는 `__eve.call(name, argsJson) -> resultJson` 하나만 두고 Rust 쪽 `match`에서 권한·한도를 검사한 뒤 확장 상태(`Rc<RefCell<..>>`: 선언 UI·저장소·예약·대기 요청·이번 사건의 `World`)를 바꾼다. 머리말 JS가 `eve.*`를 이 함수 위에 만들고 리스너를 `__eve_dispatch(name, payloadJson)`로 부른다. 사건 처리 뒤 마감 안에서 `execute_pending_job`을 빈 큐까지 돈다. 오류·시간 초과를 연속으로 세고 성공하면 0으로
- [ ] **Step 4: 통과 확인** `cargo test -p eve-ext` → 모두 ok, `cargo clippy -p eve-ext -- -D warnings` 깨끗, `bash tools/check-public.sh` 통과 (`cargo deny` 포함)
- [ ] **Step 5: Commit** `ext: QuickJS 확장 실행기 — 탭·공간·버튼·패널·명령·단축키·알림·예약·저장, 한도`

### Task 2: AI — 브라우저 코드와 권한이 있는 확장 만들기

**Files:**
- Modify: `crates/eve-ai/Cargo.toml` (`eve-ext` 의존), `crates/eve-ai/src/ext.rs`
- Test: `crates/eve-ai/src/ext.rs`

**Interfaces:**
- Consumes: `eve_ext::{PERMS, API_DOC, Level}`
- Produces: `Extension`에 `background: String`, `perms: Vec<String>` 추가 (`to_json`·`from_json` 포함, 없으면 빈 값). `save_tool()` 스키마에 `background`(문자열)·`perms`(문자열 배열, `PERMS` 이름만) 추가하고 `required`에 넣는다. `GENERATOR_SYSTEM`에 `API_DOC`을 붙인다 (페이지 일은 `js`, 브라우저 일은 `background`; 필요한 권한만). `permissions(&Extension)`은 지금 행 + 선언 권한마다 한 행(`PERMS`의 설명과 수준). `fn spec(&self) -> Option<eve_ext::Spec>` (`background`가 비면 None)

- [ ] **Step 1: 실패하는 시험**: `tool_input_reads_background_and_perms` (모르는 권한 `"net"` → `Err("모르는 권한: net")`, 중복은 하나로), `old_extension_files_still_load` (`background`·`perms` 없는 JSON → 빈 값, `spec()==None`), `permissions_list_declared_browser_rights` (`tabs.read` 선언 → 주의 수준 "열린 탭의 주소와 제목을 읽음" 행), `empty_page_and_browser_code_is_rejected` (js·css·background 모두 빈 값 → 오류; background만 있으면 ok, 이때 matches가 비어도 ok)
- [ ] **Step 2: 실패 확인** `cargo test -p eve-ai ext` → 실패
- [ ] **Step 3: 구현** (위 Interfaces 대로)
- [ ] **Step 4: 통과 확인** `cargo test -p eve-ai` → ok
- [ ] **Step 5: Commit** `ai: 확장 만들기에 브라우저 코드·권한 추가`

### Task 3: UI — 확장 버튼·패널, 팔레트 명령, 설치 검토

**Files:**
- Create: `crates/eve-ui/src/extbar.rs`
- Modify: `crates/eve-ui/src/chrome.rs` (세 배치에 버튼, 패널 그리기·닫기), `crates/eve-ui/src/command.rs`, `crates/eve-ui/src/ai.rs` (설치 검토에 브라우저 코드), `crates/eve-ui/src/lib.rs`
- Test: `extbar.rs`, `command.rs`

**Interfaces:**
- Produces (`eve_ui`):
  - `enum ExtNodeView { Text(String), Button { id: String, label: String }, Toggle { id: String, label: String, on: bool }, Input { id: String, placeholder: String, value: String }, Item { id: String, label: String, detail: String } }`
  - `struct ExtEntryView { ext: String, name: String, title: String, icon: Icon, panel: Vec<ExtNodeView> }` · `struct ExtBarView { entries: Vec<ExtEntryView>, commands: Vec<(String /*ext*/, String /*id*/, String /*"이름: 명령"*/)> }`
  - `Frame.ext: Option<&ExtBarView>`, `ChromeState`에 `ext_panel: bool`, `ext_open: Option<String>`(보고 있는 확장), `ext_anchor: Rect`
  - `Command::ExtButton(String)`, `Command::ExtUi { ext: String, id: String, value: Option<String> }`, `Command::ExtCommand { ext: String, id: String }`, `Command::ToggleExtPanel`
  - `ExtDraft`에 `background: String` (코드 보기에서 "페이지"·"브라우저" 두 칸)
- 배치: 퍼즐 버튼은 `entries`가 비지 않을 때만, 다운로드 버튼 바로 옆(사이드바·상단: 왼쪽, 레일: 위). 패널 카드: 맨 위 확장 목록(아이콘 16 + 이름, 32 높이 줄). 하나를 누르면 `ExtButton(ext)`을 보내고 그 확장의 패널로(머리에 ← 와 이름). 패널 노드: 글 13px·`text_dim`, 버튼은 `text_btn` 한 줄, 토글은 이름 + 오른쪽 스위치, 입력은 한 줄 입력칸(Enter면 `ExtUi{value: Some(글)}`), 항목은 이름 + 아래 `text_faint` 설명. 확장이 하나면 목록 없이 바로 그 패널

- [ ] **Step 1: 실패하는 시험**: `ext_button_shows_only_with_entries` (세 배치 각각: 빈 `ExtBarView` → 버튼 없음, 한 개 → 다운로드 버튼과 겹치지 않는 자리), `ext_panel_lists_and_opens_entry` (두 확장 → 목록 클릭 → `ExtButton("a")`, 노드 그려짐), `ext_nodes_send_ui_commands` (버튼 클릭 → `ExtUi{id, value: None}`, 토글 → `Some("true")`, 입력 + Enter → `Some(글)`), `ext_panel_scrolls_and_closes` (노드 50개 → 카드 높이 ≤ 420, Esc·바깥 클릭 → 닫힘), `palette_lists_extension_commands` (팔레트에 "메모: 새 메모" → `ExtCommand`, "확장" → `ToggleExtPanel`)
- [ ] **Step 2: 실패 확인** `cargo test -p eve-ui ext` → 실패
- [ ] **Step 3: 구현** (다운로드 패널 `downloads::panel`의 자리 잡기·닫기 방식을 그대로 따른다)
- [ ] **Step 4: 통과 확인** `cargo test -p eve-ui` → 기존 `chrome_layout_baseline` 포함 ok (`ext: None`이면 화면 변화 없음)
- [ ] **Step 5: Commit** `ui: 확장 버튼과 패널, 팔레트의 확장 명령`

### Task 4: 앱 — 확장 실행기 연결

**Files:**
- Create: `crates/eve-app/src/window/exts.rs`
- Modify: `crates/eve-app/Cargo.toml`, `crates/eve-app/src/window.rs` (Browser 필드, 루프에서 tick·사건, 탭 만들기·닫기·불러오기 끝, 단축키), `crates/eve-app/src/window/agent.rs` (설치·켜기·끄기·지우기 때 load/unload)

**Interfaces:**
- Consumes: Task 1 `Host`·`Event`·`Request`·`World`, Task 2 `Extension::spec`, Task 3 명령·뷰
- Produces (`Browser`): `exts: eve_ext::Host`, `ext_queue: VecDeque<(Option<String> /*대상, None이면 모두*/, Event)>`, `fn ext_world(&self) -> World` (지금 공간 탭 + 다른 공간 탭, `TabInfo.id`는 `TabId`의 수), `fn ext_event(&mut self, target: Option<String>, ev: Event)` (큐에 넣기만), `fn ext_pump(&mut self)` (루프마다: `tick` → 큐에서 최대 64개 → 요청 적용 → `take_faults`를 알림·설정 꺼짐으로 → `take_dirty`를 `<프로필>/ext-data/<id>.json`에 씀), `fn ext_bar(&self) -> Option<ExtBarView>`, `fn ext_command(&mut self, c: &Command) -> bool`, `fn move_tab_to_space(&mut self, tab: TabId, space: usize)`
- 사건 연결: 시작·설치·켜기 → `load` (저장소 파일 읽기, 깨졌으면 `{}`), 끄기·지우기 → `unload`, `new_tab` → `TabCreated`, `close_tab` → `TabClosed`, `LoadFinished` → `TabUpdated`, 단축키 처리 맨 앞에서 `Ctrl/⌘+Shift+글자`가 `key_owner`면 `Key` 사건을 보내고 페이지에는 넘기지 않음. 요청: `Open`은 `new_tab`(+`background`면 지금 탭 유지, `space`면 그 공간으로), `Notify`는 `self.note`에 "<확장 이름>: <글>"

- [ ] **Step 1: 실패하는 시험** (`exts.rs`, 엔진 없이 되는 부분): `world_lists_tabs_of_all_spaces`, `requests_map_to_browser_actions` (요청 → 할 일 목록으로 바꾸는 순수 함수 `plan(req, &World) -> Option<Act>`: 없는 탭 id는 None, 없는 공간 이름은 None), `queue_drains_at_most_64_per_pump` (순수 함수 `take_batch(&mut VecDeque) -> Vec<_>`), `storage_file_round_trip_and_garbage` (`read_data(path)`: 없거나 깨진 파일 → `{}`)
- [ ] **Step 2: 실패 확인** `cargo test -p eve-app exts` → 실패
- [ ] **Step 3: 구현** (위 Interfaces 대로; `move_tab_to_space`는 지금 공간의 탭을 다른 공간 `tabs` 끝으로 옮긴다, 활성 탭이면 이웃 탭을 활성화)
- [ ] **Step 4: 통과 확인** `cargo test --workspace` → ok, clippy 깨끗
- [ ] **Step 5: Commit** `app: 확장 실행기를 탭·공간·단축키·알림·저장에 연결`

### Task 5: 연기 시험·문서·main

**Files:**
- Modify: `crates/eve-app/src/window.rs` (연기 단계 `Extensions`), `README.md`, `CHANGELOG.md`, `docs/design.md` (확장 버튼·패널), `docs/extensions.md` (새 파일: 사람을 위한 API 설명 — `API_DOC`과 같은 내용, 한국어)

- [ ] **Step 1: 연기 단계** — 꾸미기 단계 뒤에 시험 확장(코드는 smoke 안의 상수: `start`에서 `eve.commands.add('t','시험')`, `eve.storage.set('n',1)`; `command`에서 `eve.tabs.open(<hello.html 주소>)`)을 `load` → `ExtCommand{t}` → 10초 안에 탭이 하나 늘고 `ext-data`에 `{"n":1}` → `unload` 뒤 `ext_bar()`가 None → "extensions ok"
- [ ] **Step 2: 확인** `cargo build -p eve-app` 뒤 연기 시험 (`xvfb-run … --smoke http://127.0.0.1:8765/hello.html`) → "extensions ok" 포함 모든 단계 통과. 스크린샷으로 세 배치의 퍼즐 버튼과 패널 확인
- [ ] **Step 3: 문서** — README 기능 줄, CHANGELOG `[아직 내지 않음]`에 확장 항목, `docs/design.md` 확장 버튼·패널 절, `docs/extensions.md`
- [ ] **Step 4: Commit** `app: 확장 연기 시험과 문서` → `bash tools/check-public.sh` → push dev → CI 녹색 → main
