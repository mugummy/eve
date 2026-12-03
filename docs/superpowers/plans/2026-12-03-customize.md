# 꾸미기 시스템 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 공개된 디자인 값(색·밝기·강조색·유리·모서리·글자 크기·움직임)으로 Eve를 꾸미고, 바꾸면 바로 보이는 설정 창, 테마 파일 내보내기·가져오기, 공간별 테마, "벚꽃 느낌으로" 같은 말로 만드는 AI 테마.

**Architecture:** UI(`eve-ui`)의 모서리·움직임·글자 크기 상수를 실행 중에 바꿀 수 있는 `Style` 값으로 바꾸고(기본값 = 지금 상수),
색은 공간마다 `Look`(바탕 테마·밝기·강조색)으로 정한다. 앱(`eve-app`)은 둘을 설정 파일과 `.evetheme` 파일(TOML 부분 집합)에 저장한다.
설정 창은 `docs/design.md` 10.1의 틀(760×520, 왼쪽 항목 목록)을 따르되 이번에는 "모양"과 "탭과 창"만 채운다.
AI 테마는 확장 만들기와 같은 방식(도구 하나를 주고 그 입력을 받는다)으로 만들고, 적용 전에 미리 보여 준다.

**Tech Stack:** Rust, egui 0.37, `eve-theme`(OKLCH 테마 생성), `eve-ai`(Claude·OpenAI 호환), tiny-skia 배경 그림.

**Spec:** `docs/superpowers/specs/2026-12-01-eve-next-design.md` 7절 "디자인과 꾸미기" (만드는 순서 5: 꾸미기 시스템). 세부 화면은 `docs/design.md` 8·10장.

## Global Constraints

- 꾸미기는 **공개된 값만** 바꾼다. 값이 없거나 범위를 벗어난 테마 파일도 기본값·가까운 값으로 읽어서 업데이트 뒤에도 깨지지 않는다
- 글자 대비 기준(`text` 7:1, `text-dim` 5.5:1, `text-faint`·`accent` 4.5:1)은 어떤 꾸미기에서도 지킨다. 불투명도는 "읽히는 최소값 위에 더하기"만 된다
- 기본값은 지금 화면과 픽셀 단위로 같다 (`chrome_layout_baseline` 시험이 그대로 통과)
- 바꾸면 즉시 적용·자동 저장 ("저장" 버튼 없음). 설정 창은 불투명한 `float` 면, Esc·바깥 클릭·닫기 버튼으로 닫힘, 화면이 작으면 화면 안에 맞춰 줄어든다
- 모든 조작은 마우스와 키보드로 (설정 창 열기: Ctrl+, / macOS ⌘, 그리고 팔레트 "설정", "꾸미기", "테마")
- 테마 파일: 확장자 `.evetheme`, 내보내기는 다운로드 폴더에 `Eve 테마 <공간 이름>.evetheme`, 가져오기는 창에 끌어다 놓기 또는 팔레트 `테마 <파일>`. 그림 경로는 파일에 쓰지 않는다 (개인정보·다른 컴퓨터에서 무의미) — 그림 배경 테마는 그림에서 뽑은 색만 담는다
- 새 의존성 없음, 외부 서비스는 사용자가 켠 AI만. 공개 안전 검사 통과, 실패할 커밋을 올리지 않는다

## Review Focus

1. 손으로 고친 테마 파일에 모르는 키·잘못된 숫자·아주 긴 줄 → 아는 값만 읽고 나머지는 기본값, 앱이 멈추지 않는다
2. 밝은 기본 테마를 "어둡게"로, 어두운 테마를 "밝게"로 강제 + 아무 강조색 → 대비 기준을 모두 지킨다 (무작위 시험)
3. AI가 범위 밖 값(색상각 999, 채도 -1, 색 20개, 이름 1,000자)을 보냄 → 잘라서 쓰고, 미리보기 후 "되돌리기"면 원래 테마 그대로
4. 작은 창(800×560)에서 설정 창 → 화면 밖으로 나가지 않고 내용은 스크롤된다
5. 움직임 "끔" → 패널·탭 전환 애니메이션 시간이 0 (깜빡임 없이 바로)

---

### Task 1: UI — 실행 중에 바뀌는 디자인 값(`Style`)

**Files:**
- Modify: `crates/eve-ui/src/tokens.rs`, `crates/eve-ui/src/backdrop.rs`, 그리고 `radius::*`·`motion::*`·`FontId::proportional`·`FontId::monospace`를 쓰는 `crates/eve-ui/src/*.rs` 전부
- Test: `crates/eve-ui/src/tokens.rs`, 기존 `chrome.rs` 시험

**Interfaces:**
- Produces (모두 `eve_ui::tokens`, `eve_ui`에서 다시 내보냄):
  - `enum Corners { Sharp, Normal, Round }` · `enum TextSize { Small, Normal, Large }` · `enum Motion { Off, Fast, Normal, Slow }` (모두 `Default` = 가운데 값/Normal)
  - `struct Style { corners: Corners, text: TextSize, motion: Motion, glass: bool, blur: u8 /*8..=40*/, opacity: u8 /*0..=40, 자동 위에 더할 %*/, edge_light: bool }`, `Default` = `{Normal, Normal, Normal, true, 24, 0, true}`, `fn clamped(self) -> Style`
  - `fn set_style(s: Style)`, `fn style() -> Style` (전역 `RwLock`)
  - `radius::control() -> u8`, `radius::panel() -> u8`, `radius::float() -> u8` — Sharp 4/6/6, Normal 8/14/14, Round 12/20/22
  - `motion::color() -> f32`, `motion::short() -> f32`, `motion::medium() -> f32` — 지금 값 × (Off 0, Fast 0.6, Normal 1, Slow 1.6)
  - `fn font(size: f32) -> FontId`, `fn mono(size: f32) -> FontId` — 크기 × (Small 0.92, Normal 1, Large 1.08), 0.5 단위 반올림
  - `layout::PAGE_RADIUS`는 `radius::page() -> f32` (Sharp 6, Normal 12, Round 18)

- [ ] **Step 1: 실패하는 시험** (`tokens.rs`): `style_defaults_match_old_constants` (기본 `Style`에서 `radius::control()==8`, `panel()==14`, `float()==14`, `page()==12.0`, `motion::short()==0.18`, `font(13.0).size==13.0`), `style_changes_radius_motion_and_text` (Round → `control()==12`; Off → `short()==0.0`; Large → `font(13.0).size==14.0`), `style_clamps_out_of_range` (`blur: 200, opacity: 99` → 40, 40; `blur: 0` → 8). 각 시험은 끝에 `set_style(Style::default())`로 되돌린다 (시험은 `serial` 잠금 하나를 공유)
- [ ] **Step 2: 실패 확인** `cargo test -p eve-ui tokens` → 컴파일 오류
- [ ] **Step 3: 구현.** 상수 모듈을 함수로 바꾸고 호출하는 곳을 모두 바꾼다 (기계적 치환). `Palette::apply`의 모서리·`animation_time`도 `style()`을 따른다. `Look::card`는 `style().glass`가 꺼지면 불투명, `edge_light`가 꺼지면 가장자리 빛을 그리지 않고, 유리 불투명도에 `opacity/100`을 더한다(최대 0.96). `Backdrop::new`는 `blur` 인자를 받는다 (지금 `24.0` 자리)
- [ ] **Step 4: 통과 확인** `cargo test -p eve-ui` → 기존 `chrome_layout_baseline` 포함 모두 ok
- [ ] **Step 5: Commit** `ui: 모서리·움직임·글자 크기·유리를 실행 중에 바꾸는 디자인 값`

### Task 2: 테마 — 공간의 색(`Look`)과 `.evetheme` 파일

**Files:**
- Modify: `crates/eve-theme/src/lib.rs`, `crates/eve-app/src/look.rs`, `crates/eve-app/src/settings.rs`, `crates/eve-ui/src/wallpaper.rs`
- Create: `crates/eve-app/src/themefile.rs`
- Test: 각 파일 안

**Interfaces:**
- Consumes: Task 1의 `Style`
- Produces:
  - `eve_theme::with_overrides(spec: ThemeSpec, mode: ModeChoice, accent_hue: Option<f64>) -> ThemeSpec` (Force면 밝기를 바꾸고, 색상각이 있으면 강조색상각을 바꾸고 채도는 최소 0.10)
  - `eve_theme::from_hue(hue: f64, mode: Mode) -> ThemeSpec` ("내 색": 바탕 같은 색상각 옅게, 강조 그 색상각)
  - `eve_ui::wallpaper::from_colors(colors: &[(u8,u8,u8)], dark: bool, w: u32, h: u32) -> Image` (1~4색 빛무리, 0색이면 `from_color`의 바탕만)
  - `SpaceCfg`에 `mode: ModeChoice`, `accent: Option<f64>`, `hue: f64`(theme=="color"일 때), `glow: Vec<(u8,u8,u8)>`(AI·가져온 테마의 배경 색) 추가. `theme`은 기본 테마 이름 | `"file"` | `"color"` | `"glow"`
  - `Settings.style: eve_ui::Style` (전역; 공간별이 아님)
  - `look::build(ctx, sp: &SpaceCfg, style: &Style) -> Result<(Palette, Backdrop), String>` (지금의 `build(ctx, theme, file)`를 대신함)
  - `themefile::ThemeFile { name: String, theme: String, mode: ModeChoice, accent: Option<f64>, hue: f64, glow: Vec<(u8,u8,u8)>, style: Style }`, `to_text(&self) -> String`, `from_text(&str) -> ThemeFile`, `from_space(sp, style, picked: Option<Theme>) -> ThemeFile` (theme=="file"이면 그림에서 뽑은 바탕·강조 색을 `glow`로 옮겨 `"glow"` 테마로 내보냄)

- [ ] **Step 1: 실패하는 시험.** eve-theme `overrides_keep_contrast_random` (기본 6종 × Force Dark/Light/Follow × 무작위 색상각 300개 → `check`), `from_hue_meets_contrast`. eve-ui `from_colors_is_deterministic_and_sized` (같은 입력 → 같은 픽셀, 크기 맞음, 색 20개면 앞 4개만). eve-app `theme_file_round_trips` (모든 필드), `theme_file_reads_garbage_safely` (모르는 키, `blur = "x"`, `accent = 999`, 10만 자 줄, 빈 파일 → 기본값·잘린 값, 패닉 없음), `theme_file_has_no_paths` (`theme=file` 공간을 내보내면 글에 `/`·`\`가 없고 `theme = "glow"`), `settings_keep_style_and_space_look` (저장→읽기 같음), `old_settings_without_look_fields_load_defaults`
- [ ] **Step 2: 실패 확인** `cargo test -p eve-theme -p eve-ui -p eve-app theme` → 컴파일 오류
- [ ] **Step 3: 구현.** 파일 형식은 TOML 부분 집합: 맨 위 `# Eve 테마` 주석, `key = "문자열"` | `key = 숫자` | `key = true`, `glow = ["#RRGGBB", …]`. 읽을 때 한 줄 4,096자 넘으면 그 줄 무시, 전체 64 KB 넘으면 앞부분만. `settings.txt`에는 `style.*`·`mode`·`accent`·`hue`·`glow` 키를 더한다 (없으면 기본값)
- [ ] **Step 4: 통과 확인** 같은 명령 → ok, 그리고 `cargo test --workspace`
- [ ] **Step 5: Commit** `theme: 공간별 밝기·강조색·내 색, .evetheme 파일`

### Task 3: UI — 설정 창 ("모양", "탭과 창")

**Files:**
- Create: `crates/eve-ui/src/settings.rs`
- Modify: `crates/eve-ui/src/command.rs`, `crates/eve-ui/src/chrome.rs`, `crates/eve-ui/src/icons.rs`, `crates/eve-ui/src/lib.rs`
- Test: `crates/eve-ui/src/settings.rs`, `crates/eve-ui/src/chrome.rs`

**Interfaces:**
- Consumes: Task 1 `Style` 등, `TabLayout`
- Produces:
  - `enum SettingsPage { Look, Tabs }`
  - `struct SettingsView { page: SettingsPage, theme: String, themes: Vec<(String, String /*한국어 이름*/, Color32 /*견본*/)>, mode: ModeChoice, accent: Option<f32>, hue: f32, style: Style, layout: TabLayout, sidebar: bool, controls_right: bool, focus: bool, window_wallpaper: bool, ai: AiThemeState, ai_ready: bool }`
  - `enum AiThemeState { Idle, Working, Preview { name: String }, Failed(String) }`
  - `Frame.settings: Option<&'a SettingsView>`, `ChromeState.settings_draft: String` (AI 입력 칸)
  - `Command`에 `OpenSettings(Option<SettingsPage>)`, `CloseSettings`, `SetStyle(Style)`, `SetMode(ModeChoice)`, `SetAccent(Option<f32>)`, `SetHue(f32)`, `ThemeExport`, `ThemeImport(String)`, `AiTheme(String)`, `AiThemeApply`, `AiThemeUndo`, `ResetLook` 추가 (기존 `Theme`, `WallpaperFile`, `SetLayout`, `ToggleSidebar`, `ToggleControlsSide`, `ToggleFocus`, `ToggleWindowWallpaper`는 그대로 씀)
  - 팔레트: "설정"(`settings 설정 환경설정`), "꾸미기"(`customize theme 꾸미기 테마 모양`) → `OpenSettings(Some(Look))`, "테마 내보내기", 입력 `테마 <파일>` → `ThemeImport`

- 배치: 가운데 760×520 (화면이 작으면 `화면 − 48px`까지 줄임), 왼쪽 184px 목록(아이콘 + "모양"/"탭과 창", 현재 항목은 강조색 아이콘), 오른쪽 내용은 세로 스크롤. 한 줄 = 왼쪽 이름(13/500) + 설명(12, `text_faint`), 오른쪽 조작, 줄 높이 ≥ 52, 줄 사이 1px 선 (`docs/design.md` 10.1)
- "모양" 줄 순서: 테마(견본 6개 + "내 색" + "그림…" 칩, 고른 것은 강조 테두리) · 밝기(자동/어둡게/밝게 단추 묶음) · 강조색(테마 색 ↔ 색상 막대; "내 색"이면 막대가 바탕도 바꿈) · AI로 만들기(입력 칸 + 만들기; AI 꺼져 있으면 흐리게 + "AI 설정 열기") · 유리 효과(스위치) · 흐림(8~40 막대, 유리 꺼지면 45% 흐림·조작 막음) · 불투명도(자동 +0~40%) · 가장자리 빛(스위치) · 모서리(각지게/보통/둥글게) · 글자 크기(작게/보통/크게) · 움직임(끔/빠르게/보통/느리게) · 맨 아래 단추 "테마 내보내기", "기본값으로"
- AI 미리보기 중에는 "모양" 맨 위에 강조 띠: "<이름> 미리 보는 중" + [적용] [되돌리기]
- "탭과 창": 탭 위치(세로/상단), 사이드바 펼치기, 창 버튼 위치(왼쪽/오른쪽), 집중 모드, 배경을 창 전체에

- [ ] **Step 1: 실패하는 시험** (`settings.rs`, `draw_with` 도우미 재사용): `settings_window_fits_and_scrolls` (1280×800·800×560에서 창 사각형이 화면 안, 800×560에서 내용 높이 > 보이는 높이), `look_controls_send_commands` (모서리 "둥글게" 누름 → `SetStyle`의 `corners == Round`; 밝기 "밝게" → `SetMode(Force(Light))`; 견본 "dawn" → `Theme("dawn")`), `glass_off_dims_blur_row` (유리 꺼짐 → 흐림 막대 클릭이 명령을 내지 않음), `ai_preview_shows_apply_and_undo`, `esc_and_outside_click_close`. `command.rs`: 팔레트 "꾸미기" → `OpenSettings(Some(Look))`, `테마 /a/b.evetheme` → `ThemeImport("/a/b.evetheme")`
- [ ] **Step 2: 실패 확인** `cargo test -p eve-ui settings` → 컴파일 오류
- [ ] **Step 3: 구현** (아이콘 `Settings`가 없으면 24 격자·선 1.75로 더함)
- [ ] **Step 4: 통과 확인** `cargo test -p eve-ui` → ok
- [ ] **Step 5: Commit** `ui: 설정 창 — 모양(테마·밝기·강조색·유리·모서리·글자·움직임)과 탭과 창`

### Task 4: AI 테마

**Files:**
- Create: `crates/eve-ai/src/theme.rs`
- Modify: `crates/eve-ai/src/lib.rs`, `crates/eve-app/src/window/agent.rs`
- Test: `crates/eve-ai/src/theme.rs`

**Interfaces:**
- Produces:
  - `eve_ai::theme::theme_tool() -> Tool` (이름 `make_theme`; 입력 `name`, `mode`("dark"|"light"), `neutral_hue`, `neutral_chroma`, `accent_hue`, `accent_chroma`, `glow`: `"#RRGGBB"` 1~4개)
  - `eve_ai::theme::SYSTEM: &str` (한국어 지시: 말한 분위기에 맞는 차분한 바탕과 강조색, 글자 대비는 Eve가 맞추므로 색 이름·느낌에 집중)
  - `struct ThemeIdea { name: String /*≤40자*/, mode: Mode, spec: ThemeSpec, glow: Vec<(u8,u8,u8)> /*≤4*/ }`, `ThemeIdea::from_tool_input(&serde_json::Value) -> Result<ThemeIdea, String>` (색상각 0~360 나머지, 채도 0~0.4 자름, 잘못된 색 버림, 색이 하나도 없으면 강조색으로 하나)
  - 앱: `AiState.theme_job`, `ai_theme(&mut self, text)`, `ai_poll_theme(&mut self)`; 미리보기는 지금 공간의 `SpaceCfg`를 복사해 두고 `theme="glow"`로 바꿔 그림. 적용이면 저장, 되돌리기면 복사본으로 되돌림

- [ ] **Step 1: 실패하는 시험** `idea_reads_valid_input`, `idea_clamps_wild_values` (Review Focus 3의 값들), `idea_without_tool_is_error`, `tool_schema_names_required_fields`
- [ ] **Step 2: 실패 확인** `cargo test -p eve-ai theme` → 컴파일 오류
- [ ] **Step 3: 구현** (확장 만들기의 `ext_job`과 같은 일 꾸러미 방식, 거절·도구 없음은 `Failed("…")`)
- [ ] **Step 4: 통과 확인** `cargo test -p eve-ai` → ok
- [ ] **Step 5: Commit** `ai: 말로 만드는 테마 (색·배경 빛무리), 미리보기 뒤 적용`

### Task 5: 앱 연결, 끌어다 놓기, 확인, 문서

**Files:**
- Modify: `crates/eve-app/src/window.rs`, `crates/eve-app/src/window/input.rs`, `README.md`, `CHANGELOG.md`, `docs/design.md`
- Test: `crates/eve-app/src/window/input.rs`, 연기 시험

**Interfaces:**
- Consumes: Task 1~4 전부
- Produces: `input::settings_key(code, cmd, shift) -> bool` (Comma + cmd, shift 없음), 창에 파일을 끌어다 놓으면 `.evetheme` → `ThemeImport`, 그림(png·jpg·jpeg·webp·gif) → `WallpaperFile`

- [ ] **Step 1: 실패하는 시험** `settings_key_is_cmd_comma`, `dropped_file_kind` (`a.EVETHEME` → 테마, `b.JPG` → 배경, `c.txt` → 무시)
- [ ] **Step 2: 실패 확인 → 구현 → 통과.** `SetStyle`은 `set_style` 후 흐림이 바뀌었으면 배경을 다시 만든다(다른 값은 다음 화면에서 바로). 공간 테마가 바뀌면 `look::build`. 내보내기 후 메모에 "테마를 저장했습니다: <파일 이름>" + 폴더에서 보기. 가져오기 실패는 메모로 이유
- [ ] **Step 3: 연기 시험 단계 `Customize`** (다운로드 다음): 설정 창 열기 → `SetStyle(Round)` → `radius::control()==12` → `ThemeExport` → 파일이 있고 `ThemeFile::from_text`로 읽힘 → `ResetLook` → `ThemeImport(그 파일)` → 둥근 모서리로 돌아옴 → `customize ok`
- [ ] **Step 4: 확인** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, Xvfb 연기 시험(`customize ok` 포함), 수동 스크린샷: 세 탭 배치 × 설정 창, 둥글게/각지게, 밝게/어둡게
- [ ] **Step 5: 문서.** README 단축키 표에 Ctrl+, (⌘,) 설정, 기능 줄 "꾸미기". CHANGELOG `## [아직 내지 않음] — 꾸미기`. `docs/design.md` 10.1 표 아래에 이번에 만든 범위와 `.evetheme` 형식 한 단락
- [ ] **Step 6: Commit** `app: 설정 창 연결, 테마 끌어다 놓기, 연기 시험` → push dev → CI 녹색 → main
