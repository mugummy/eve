//! 브라우저 크롬: 창 버튼, 탭, 주소 입력. (`docs/design.md` 4·9·13장)
//!
//! ```text
//! 세로 탭 (레일)            세로 탭 (펼침)                 상단 탭
//! ┌──┬──────────┐        ┌────────┬──────────┐        ┌───────────────────┐
//! │●●│          │        │●●  ← → │          │        │●● 탭 탭 탭  +  ⌕ │
//! │S │  웹 페이지 │        │⌕ 주소   │  웹 페이지 │        ├───────────────────┤
//! │G │          │        │● 탭     │          │        │      웹 페이지       │
//! │+ │          │        │○ 탭     │          │        │                   │
//! └──┴──────────┘        └────────┴──────────┘        └───────────────────┘
//! ```

use egui::{Align2, Color32, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::ai::{self, AiUi, AiView};
use crate::backdrop::{Backdrop, Depth, Look};
use crate::command::{self, Command, HistoryView, PaletteState, Side};
use crate::downloads::{self, DownloadsView};
use crate::extbar;
use crate::icons::{self, Icon};
use crate::memory::{self, MemoryView};
use crate::osbadge;
use crate::settings;
use crate::site::{self, LoginMenu, SaveLogin, SiteView};
use crate::tokens::{Palette, layout, lerp, motion, radius, space};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TabLayout {
    #[default]
    Vertical,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlsSide {
    Left,
    Right,
}

impl ControlsSide {
    /// 모든 OS에서 왼쪽 (사이드바 위에 두면 페이지가 창 맨 위까지 올라가 웹 화면이 넓어진다).
    /// 팔레트 "창 버튼 오른쪽으로"로 바꿀 수 있다
    pub fn for_this_os() -> Self {
        ControlsSide::Left
    }
}

/// 탭의 메모리 상태를 보여주는 등불 점
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lamp {
    Active,
    Background,
    Frozen,
    Asleep,
}

#[derive(Clone, Debug)]
pub struct TabView {
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub lamp: Lamp,
    /// 페이지가 쓰는 메모리 (메모리 표시를 켰을 때만)
    pub memory: Option<u64>,
    /// 사이트 아이콘 (없으면 글자 하나로)
    pub icon: Option<egui::TextureId>,
    /// 소리가 나는 탭 / 소리를 끈 탭 (탭에 스피커, 누르면 끄고 켠다)
    pub audible: bool,
    pub muted: bool,
    /// 쌓기 (같은 쌓기의 탭은 늘 붙어 있다)
    pub stack: Option<u32>,
}

/// 탭 쌓기 하나
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackView {
    pub id: u32,
    pub name: String,
    pub collapsed: bool,
}

/// 세로 탭 목록의 한 줄
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Tab {
        i: usize,
        indent: bool,
    },
    /// 쌓기 머리 줄 (`first`: 첫 구성 탭 번호)
    Stack {
        id: u32,
        count: usize,
        first: usize,
    },
}

/// 세로 탭 목록에 그릴 줄들. 쌓기마다 머리 줄, 펼친 쌓기는 그 아래 들여 쓴 탭들.
/// 접힌 쌓기라도 지금 탭이 들어 있으면 펼친다 (지금 탭이 늘 보이게). 쌓기 정보가 없는 쌓기는 그냥 탭으로
pub fn tab_rows(tabs: &[TabView], stacks: &[StackView], active: usize) -> Vec<Row> {
    let mut out = Vec::with_capacity(tabs.len() + stacks.len());
    let mut i = 0;
    while i < tabs.len() {
        let Some(sv) = tabs[i].stack.and_then(|id| stacks.iter().find(|s| s.id == id)) else {
            out.push(Row::Tab { i, indent: false });
            i += 1;
            continue;
        };
        let end = (i..tabs.len()).find(|&k| tabs[k].stack != Some(sv.id)).unwrap_or(tabs.len());
        out.push(Row::Stack { id: sv.id, count: end - i, first: i });
        if !sv.collapsed || (i..end).contains(&active) {
            out.extend((i..end).map(|k| Row::Tab { i: k, indent: true }));
        }
        i = end;
    }
    out
}

impl TabView {
    pub fn label(&self) -> &str {
        // 크롬 엔진은 빈 페이지의 제목으로 "about:blank"를 보낸다
        if !self.title.trim().is_empty() && self.title.trim() != "about:blank" {
            &self.title
        } else if !self.url.is_empty() && self.url != "about:blank" {
            &self.url
        } else {
            "새 탭"
        }
    }

    /// 레일에 보일 글자 하나
    pub fn initial(&self) -> String {
        let host = if self.url == "about:blank" {
            ""
        } else {
            self.url.split("://").nth(1).unwrap_or("").trim_start_matches("www.")
        };
        let src = if !host.is_empty() { host } else { self.label() };
        src.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "·".into())
    }
}

/// 화면에 그릴 정보 (매 프레임 앱이 만든다)
pub struct Frame<'a> {
    pub tabs: &'a [TabView],
    /// 탭 쌓기 (이름·접힘)
    pub stacks: &'a [StackView],
    pub active: usize,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub loading: bool,
    pub url: &'a str,
    /// 최근 기록 (최근 것이 앞)
    pub history: &'a [HistoryView],
    /// 공간 이름들
    pub spaces: &'a [String],
    pub active_space: usize,
    /// 지금 공간의 테마 이름 (`wallpaper::BUILTIN`, 그림 파일이면 "file")
    pub theme: &'a str,
    pub backdrop: Option<&'a Backdrop>,
    /// 배경 그림을 창 전체(사이드바·탭 뒤)에도 깐다. 끄면 그림은 새 탭 대시보드 안에만 보이고 창은 단색
    pub window_wallpaper: bool,
    /// 창 유리: 창은 투명하고 카드만 보인다 (유리 효과가 켜져 있고 OS가 지원할 때만 true)
    pub see_through: bool,
    /// 유리 카드 안에 비칠 흐린 바탕화면
    pub desk: Option<&'a crate::backdrop::Desk>,
    /// 오른쪽 아래 알림 카드 (업데이트·정보)
    pub info: Option<crate::info::InfoCard>,
    /// 마우스를 올린 링크 주소
    pub status: Option<&'a str>,
    /// 지금 타일 화면인가
    pub tiled: bool,
    /// 메모리 표시를 켰으면 전체 사용량 등
    pub memory: Option<MemoryView>,
    /// 보관함 (팔레트에서 찾는다)
    pub archived: &'a [HistoryView],
    /// 지금 페이지의 사이트 정보 (방패 버튼·사이트 패널)
    pub site: Option<SiteView>,
    /// 로그인 저장 제안
    pub save_login: Option<SaveLogin>,
    /// 이 페이지에 채울 수 있는 저장된 아이디
    pub fill_users: &'a [String],
    /// 비밀번호 보관함 (출처, 아이디) — 팔레트용. 비밀번호 자체는 넘기지 않는다
    pub passwords: &'a [(String, String)],
    /// 로그인 칸 아래 추천 목록
    pub login_menu: Option<LoginMenu>,
    /// AI 패널에 그릴 것 (패널이 닫혀 있으면 None이어도 된다)
    pub ai: Option<AiView<'a>>,
    /// 다운로드 버튼·패널 (앱이 다운로드를 다룰 때)
    pub downloads: Option<&'a DownloadsView>,
    /// 설정 창 (열려 있을 때만)
    pub settings: Option<&'a crate::settings::SettingsView>,
    /// 확장 버튼·패널·팔레트 명령 (버튼·패널을 선언한 켜진 확장이 있을 때)
    pub ext: Option<&'a crate::extbar::ExtBarView>,
    /// 지금 탭이 OS 엔진이면 그 이름 ("Edge"·"Safari"). 주소창 옆 배지
    pub os_engine: Option<&'a str>,
    /// 이 OS에서 OS 엔진 탭을 쓸 수 있는가 (팔레트에 "OS 엔진으로 열기")
    pub os_capable: bool,
    /// 페이지에서 숨길 요소를 고르는 중 (페이지 위 배너)
    pub zapping: bool,
    /// AI 정리 진행·미리보기 카드 (페이지 위 가운데)
    pub clean: Option<crate::boost::CleanView>,
    /// 지금 탭이 읽기 모드인가
    pub reading: bool,
    /// 끌어서 검색이 켜져 있다 (팔레트 글)
    pub drag_search: bool,
    /// 지금 탭의 위험한 사이트 경고 (있으면 페이지 자리를 덮는다)
    pub danger: Option<&'a crate::danger::DangerView>,
    /// 지금 탭의 페이지가 멈췄다 (페이지 자리에 안내 카드)
    pub crashed: bool,
    /// 위험한 사이트 경고가 켜져 있다 (팔레트 글)
    pub safe_browsing: bool,
    /// 끄는 동안 마우스 옆 칩 ("검색: …"/"새 탭에서 열기")와 마우스 자리
    pub drag_hint: Option<(&'a str, egui::Pos2)>,
    /// 지금 탭에서 소리 내어 읽는 중
    pub speaking: bool,
    /// 번역 카드 (고른 글 번역)
    pub translate: Option<crate::translate::TranslateView>,
    /// 지금 탭을 AI로 번역해 두었다 ("원래대로"를 보인다)
    pub translated: bool,
    /// 이 공간에 저장한 분할 배치 이름
    pub layouts: &'a [String],
    /// 옆 패널에 고정한 웹 패널
    pub web_panels: &'a [crate::side::WebPanelView],
    /// 메모 칸 (옆 패널이 메모일 때 앱이 채운다)
    pub notes: Option<&'a crate::notes::NotesView>,
    /// 페이지 오른쪽 클릭 메뉴 (열려 있을 때)
    pub page_menu: Option<&'a crate::menu::MenuView>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAction {
    Close,
    Minimize,
    ToggleMaximize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Activate(usize),
    Close(usize),
    /// 탭 소리 끄기·켜기
    ToggleMute(usize),
    /// 탭을 끌어 옮겼다 (`to`는 옮긴 뒤의 자리)
    MoveTab {
        from: usize,
        to: usize,
    },
    NewTab,
    Back,
    Forward,
    Reload,
    /// 주소창에 입력한 그대로 (주소로 바꾸는 일은 앱이 한다)
    Navigate(String),
    Window(WindowAction),
    /// 빈 곳을 끌어 창 옮기기 시작
    DragWindow,
    /// 주소 입력을 닫았다 (키보드를 웹 페이지로 돌려준다)
    AddressClosed,
    Command(Command),
}

/// 앱이 웹 페이지 자리에 그린 것 (`draw`의 `paint_content`가 돌려준다)
#[derive(Default)]
pub struct Painted {
    /// 실제 웹 페이지가 그려진 사각형들 (모서리를 둥글게 처리한다)
    pub pages: Vec<Rect>,
    /// 새 탭의 검색칸: 팔레트를 화면 가운데가 아니라 이 자리에 붙여 연다
    pub dock: Option<Rect>,
    /// 팔레트를 연다 (미리 채울 글)
    pub open_palette: Option<String>,
    pub actions: Vec<Action>,
    /// 페이지 위에 떠 있는 UI (Peek 카드 등)
    pub covers: Vec<Rect>,
    /// 여러 페이지를 나눠 보일 때 지금 페이지의 자리 (경고·멈춤 카드는 이 안에만)
    pub active: Option<Rect>,
}

/// 키보드 포커스 테두리: Tab으로 옮긴 포커스는 강조색 테두리로 보인다 (마우스를 누르면 감춘다)
fn focus_ring(ui: &mut Ui, lk: &Look, st: &mut ChromeState) {
    let (tab, pointer) = ui.input(|i| (i.key_pressed(egui::Key::Tab), i.pointer.any_pressed()));
    if tab {
        st.kb_focus = true;
    }
    if pointer {
        st.kb_focus = false;
    }
    st.ring = None;
    if !st.kb_focus {
        return;
    }
    let ctx = ui.ctx().clone();
    let Some(r) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)) else { return };
    if !r.rect.is_positive() {
        return;
    }
    let ring = r.rect.expand(2.0);
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("eve-focus-ring")));
    p.rect_stroke(ring, crate::tokens::radius::control(), Stroke::new(2.0_f32, lk.accent), egui::StrokeKind::Outside);
    st.ring = Some(ring);
}

/// `draw`의 결과
pub struct Drawn {
    pub actions: Vec<Action>,
    /// 웹 페이지 영역
    pub content: Rect,
    /// 웹 페이지 위에 떠 있는 UI. 이 안의 마우스는 페이지로 보내지 않는다
    pub covers: Vec<Rect>,
    /// 옆 패널의 웹 패널 자리와 그 그림 자리 (앱이 페이지 그림으로 바꾼다)
    pub side_page: Option<(Rect, egui::layers::ShapeIdx)>,
}

/// UI가 프레임 사이에 기억하는 것
pub struct ChromeState {
    pub layout: TabLayout,
    pub sidebar_expanded: bool,
    pub controls: ControlsSide,
    pub maximized: bool,
    /// 반투명 유리 효과 (끄면 불투명한 단색 카드)
    pub glass: bool,
    /// 집중 모드: 웹 페이지가 창 전체를 차지하고, 가장자리에 머물면 UI가 떠오른다
    pub focus: bool,
    pub(crate) palette: PaletteState,
    /// 새 탭의 검색칸 자리 (있으면 팔레트를 거기에 붙여 연다)
    pub(crate) dock: Option<Rect>,
    /// 메모리 창이 열려 있는가
    pub memory_panel: bool,
    mem_anchor: Rect,
    /// 메뉴(더 보기) 단추 자리 (그린 장마다 새로)
    pub(crate) menu_btn: Rect,
    /// 더 보기 메뉴가 열려 있다
    pub more_open: bool,
    /// 메뉴에서 키보드·마우스로 고른 줄
    pub(crate) menu_sel: Option<usize>,
    /// 키보드(Tab)로 옮긴 포커스면 테두리를 그린다. 마우스를 누르면 감춘다
    pub(crate) kb_focus: bool,
    /// 이번에 그린 포커스 테두리 (시험용)
    pub(crate) ring: Option<Rect>,
    /// 사이트 패널이 열려 있는가
    pub site_panel: bool,
    pub(crate) site_anchor: Rect,
    /// 사용자 CSS 고치는 중인 글
    pub(crate) css_draft: Option<String>,
    /// AI 패널
    pub ai: AiUi,
    /// 다운로드 패널이 열려 있는가
    pub downloads_panel: bool,
    /// 다운로드 버튼 자리 (패널을 붙일 곳, 버튼이 없으면 `Rect::NOTHING`)
    pub dl_anchor: Rect,
    /// 확장 패널이 열려 있는가
    pub ext_panel: bool,
    /// 확장 패널에서 보고 있는 확장 (None이면 목록)
    pub ext_open: Option<String>,
    /// 확장 버튼 자리 (버튼이 없으면 `Rect::NOTHING`)
    pub ext_anchor: Rect,
    /// OS 엔진 배지 자리 (OS 엔진 탭이 아니면 `Rect::NOTHING`)
    pub os_anchor: Rect,
    /// 확장 패널 입력칸에 쓰는 중인 글 ((확장, 입력 id) → 글)
    pub(crate) ext_inputs: std::collections::HashMap<(String, String), String>,
    /// 설정 창의 AI 테마 입력칸
    pub settings_draft: String,
    /// 설정 창 자리 (그렸을 때)
    pub(crate) settings_card: Rect,
    /// 다음 장에 설정 내용을 이만큼 내린다 (시험용)
    pub(crate) settings_scroll: Option<f32>,
    focus_reveal: bool,
    edge_since: Option<f64>,
    /// 끄는 중인 탭 (번호)
    pub drag: Option<usize>,
    /// 옆 패널 메모 칸
    pub notes: crate::notes::NotesUi,
    /// 지난 장의 페이지 자리 (탭을 여기에 끌어 놓으면 분할)
    page_rect: Rect,
}

impl Default for ChromeState {
    fn default() -> Self {
        ChromeState {
            layout: TabLayout::Vertical,
            sidebar_expanded: false,
            controls: ControlsSide::for_this_os(),
            maximized: false,
            glass: true,
            focus: false,
            palette: PaletteState::default(),
            dock: None,
            memory_panel: false,
            mem_anchor: Rect::NOTHING,
            menu_btn: Rect::NOTHING,
            more_open: false,
            menu_sel: None,
            kb_focus: false,
            ring: None,
            site_panel: false,
            downloads_panel: false,
            dl_anchor: Rect::NOTHING,
            ext_panel: false,
            ext_open: None,
            ext_anchor: Rect::NOTHING,
            os_anchor: Rect::NOTHING,
            ext_inputs: Default::default(),
            settings_draft: String::new(),
            settings_card: Rect::NOTHING,
            settings_scroll: None,
            site_anchor: Rect::NOTHING,
            css_draft: None,
            ai: AiUi::default(),
            focus_reveal: false,
            edge_since: None,
            drag: None,
            notes: Default::default(),
            page_rect: Rect::NOTHING,
        }
    }
}

impl ChromeState {
    /// 주소 입력을 연다. 지금 주소를 미리 채워 두고 전체 선택한다.
    pub fn open_address(&mut self, current_url: &str) {
        let url = if current_url == "about:blank" { "" } else { current_url };
        self.palette.open_with(url, true);
    }

    /// 빈 커맨드 팔레트를 연다 (Ctrl+K)
    pub fn open_palette(&mut self) {
        self.palette.open_with("", false);
    }

    /// 글을 미리 채워 팔레트를 연다 (예: "보관함 ")
    pub fn open_palette_with(&mut self, text: &str) {
        self.palette.open_with(text, false);
    }

    pub fn close_address(&mut self) {
        self.palette.open = false;
    }

    /// 팔레트(주소 입력)가 열려 있는가
    /// 탭 끌기를 그친다 (창이 포커스를 잃었을 때)
    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    pub fn address_open(&self) -> bool {
        self.palette.open
    }
}

/// 크롬을 그리고, 사용자가 한 일과 웹 페이지 영역을 돌려준다.
/// 끄는 동안의 알약 칩. 창 밖으로 나가지 않게 안쪽으로 민다
fn drag_hint(ui: &Ui, lk: &Look, screen: Rect, text: &str, at: egui::Pos2) {
    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("eve-drag-hint")));
    let galley = p.layout_no_wrap(text.to_string(), crate::tokens::font(12.5), lk.text);
    let size = galley.size() + vec2(24.0, 12.0);
    let mut min = at + vec2(14.0, 14.0);
    min.x = min.x.min(screen.max.x - size.x - 4.0);
    min.y = min.y.min(screen.max.y - size.y - 4.0);
    let r = Rect::from_min_size(min, size);
    p.rect_filled(r, size.y / 2.0, lk.pal.float);
    p.rect_stroke(r, size.y / 2.0, egui::Stroke::new(1.5_f32, lk.accent), egui::StrokeKind::Inside);
    p.galley(pos2(r.min.x + 12.0, r.center().y - galley.size().y / 2.0), galley, lk.text);
}

pub fn draw(
    ui: &mut Ui,
    pal: &Palette,
    st: &mut ChromeState,
    f: &Frame,
    paint_content: &mut dyn FnMut(&mut Ui, &Look, Rect) -> Painted,
) -> Drawn {
    let mut out = Vec::new();
    let mut covers = Vec::new();
    let screen = ui.max_rect();
    st.menu_btn = Rect::NOTHING;
    // 창 바탕:
    // - 창 유리(기본, Windows·macOS): 칠하지 않는다 → 카드(사이드바·탭 줄·페이지)만 보이고 그 사이로 실제 바탕화면
    // - 아니면 테마 단색. 배경 그림은 새 탭 대시보드 안에서만 (`window_wallpaper`를 켜면 창 전체에)
    let see = f.see_through && st.glass;
    let chrome_bd = if f.window_wallpaper && !see { f.backdrop } else { None };
    let desk = if see { f.desk } else { None };
    let lk = Look { pal, backdrop: chrome_bd, glass: st.glass, screen, see_through: see, desk };
    let lk = &lk;
    let page_lk = Look { pal, backdrop: f.backdrop, glass: st.glass, screen, see_through: see, desk };
    let page_lk = &page_lk;
    match chrome_bd {
        _ if see => {}
        Some(bd) => bd.paint_background(ui.painter(), screen),
        None => {
            ui.painter().rect_filled(screen, 0.0_f32, pal.bg);
        }
    }
    if !st.focus {
        st.focus_reveal = false;
        st.edge_since = None;
    }

    // 옆 패널: AI 칸은 AI 정보가 있을 때만 (메모·웹 패널은 늘)
    let ai_on = st.ai.open && (st.ai.pane != crate::side::SidePane::Ai || f.ai.is_some());
    let mut ai_rect = None;
    // 경고·멈춤 카드를 놓을 자리: 타일 보기면 지금 타일, 아니면 페이지 자리 전체
    let card_area;
    let content = if st.focus {
        // 집중 모드: 페이지가 창 전체. UI는 가장자리에 머물면 떠오른다. AI 패널은 오른쪽에 붙인다
        let mut page = screen;
        if ai_on {
            let w = ai::PANEL_W.min(screen.width() * 0.5);
            ai_rect =
                Some(Rect::from_min_max(pos2(screen.max.x - w - 8.0, screen.min.y + 8.0), screen.max - vec2(8.0, 8.0)));
            page.max.x -= w + 16.0;
        }
        let painted = paint_content(ui, page_lk, page);
        card_area = painted.active;
        after_paint(ui, lk, st, f, screen, painted, !ai_on, &mut out, &mut covers);
        focus_overlay(ui, lk, st, f, screen, &mut out, &mut covers);
        page
    } else {
        let g = if st.maximized { 0.0 } else { layout::GAP };
        // 창 둘레 여백은 창을 끄는 손잡이
        drag_margins(ui, screen, g.max(4.0), &mut out);
        let content = match st.layout {
            TabLayout::Vertical => {
                let w = side_width(ui, st);
                let side = Rect::from_min_size(screen.min + vec2(g, g), vec2(w, screen.height() - 2.0 * g));
                side_panel(ui, lk, st, f, side, &mut out);
                let top = if st.controls == ControlsSide::Right {
                    // 세로 탭 + 오른쪽 버튼: 오른쪽 위에 버튼만 띄우고 콘텐츠를 내린다
                    let bar =
                        Rect::from_min_max(pos2(side.max.x + g, screen.min.y), pos2(screen.max.x, screen.min.y + 40.0));
                    drag_area(ui, bar, "corner-drag", &mut out);
                    let caps =
                        Rect::from_min_size(pos2(screen.max.x - g - 104.0, screen.min.y + 6.0), vec2(104.0, 28.0));
                    window_controls(ui, lk, caps, st, &mut out);
                    40.0
                } else {
                    g
                };
                Rect::from_min_max(pos2(side.max.x + g, screen.min.y + top), screen.max - vec2(g, g))
            }
            TabLayout::Top => {
                let strip = Rect::from_min_size(screen.min + vec2(g, g), vec2(screen.width() - 2.0 * g, layout::STRIP));
                top_strip(ui, lk, st, f, strip, &mut out);
                Rect::from_min_max(pos2(screen.min.x + g, strip.max.y + g), screen.max - vec2(g, g))
            }
        };
        // AI 패널: 페이지 오른쪽에 붙고, 페이지는 그만큼 좁아진다 (둘을 같이 본다)
        let mut content = content;
        if ai_on {
            let w = ai::PANEL_W.min(content.width() * 0.5);
            ai_rect = Some(Rect::from_min_max(pos2(content.max.x - w, content.min.y), content.max));
            content.max.x -= w + g.max(8.0);
        }
        // 웹 페이지 자리: 앱이 Servo 화면(또는 새 탭 대시보드)을 여기에 그린다 (떠 있는 UI보다 먼저)
        let painted = paint_content(ui, page_lk, content);
        card_area = painted.active;
        let maximized = st.maximized;
        after_paint(ui, lk, st, f, screen, painted, maximized, &mut out, &mut covers);
        content
    };
    page_drop(ui, lk, st, f, content, &mut out, &mut covers);

    if st.memory_panel {
        match f.memory {
            Some(m) => match memory::panel(ui, lk, f, &m, st.mem_anchor, &mut out) {
                Some(card) => {
                    covers.push(card);
                    // 바깥을 누르면 닫는다 (전체 사용량 글자를 다시 누른 것은 제외)
                    let clicked_out = ui.input(|i| i.pointer.primary_clicked())
                        && ui
                            .input(|i| i.pointer.interact_pos())
                            .is_some_and(|p| !card.contains(p) && !st.mem_anchor.contains(p));
                    if clicked_out {
                        st.memory_panel = false;
                    }
                }
                None => st.memory_panel = false,
            },
            None => st.memory_panel = false,
        }
    }
    if st.site_panel {
        match &f.site {
            Some(s) => match site::panel(ui, lk, st, s, &mut out) {
                Some(card) => {
                    covers.push(card);
                    let clicked_out = ui.input(|i| i.pointer.primary_clicked())
                        && ui
                            .input(|i| i.pointer.interact_pos())
                            .is_some_and(|p| !card.contains(p) && !st.site_anchor.contains(p));
                    if clicked_out {
                        st.site_panel = false;
                        st.css_draft = None;
                    }
                }
                None => {
                    st.site_panel = false;
                    st.css_draft = None;
                }
            },
            None => st.site_panel = false,
        }
    }
    if st.downloads_panel {
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        match f.downloads {
            Some(v) if !esc => match downloads::panel(ui, lk, st, v, &mut out) {
                Some(card) => {
                    covers.push(card);
                    let clicked_out = ui.input(|i| i.pointer.primary_clicked())
                        && ui
                            .input(|i| i.pointer.interact_pos())
                            .is_some_and(|p| !card.contains(p) && !st.dl_anchor.contains(p));
                    if clicked_out {
                        st.downloads_panel = false;
                    }
                }
                None => st.downloads_panel = false,
            },
            _ => st.downloads_panel = false,
        }
    }
    if st.ext_panel {
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        match f.ext.filter(|v| !v.entries.is_empty()) {
            Some(v) if !esc => match extbar::panel(ui, lk, st, v, &mut out) {
                Some(card) => {
                    covers.push(card);
                    let clicked_out = ui.input(|i| i.pointer.primary_clicked())
                        && ui
                            .input(|i| i.pointer.interact_pos())
                            .is_some_and(|p| !card.contains(p) && !st.ext_anchor.contains(p));
                    if clicked_out {
                        st.ext_panel = false;
                    }
                }
                None => st.ext_panel = false,
            },
            _ => st.ext_panel = false,
        }
    }
    let mut side_page = None;
    if let Some(r) = ai_rect {
        let pane = st.ai.pane;
        let body = crate::side::panel(ui, lk, pane, f, r, &mut out);
        match (pane, f.ai.as_ref()) {
            (crate::side::SidePane::Ai, Some(v)) => ai::panel(ui, lk, &mut st.ai, v, body, &mut out),
            (crate::side::SidePane::Notes, _) => {
                if let Some(v) = f.notes {
                    crate::notes::body(ui, lk, &mut st.notes, v, body, &mut out);
                }
            }
            (crate::side::SidePane::Web(k), _) if k < f.web_panels.len() => {
                let (tools, page, idx) = crate::side::web_body(ui, lk, body, &mut out);
                side_page = Some((page, idx));
                // 웹 페이지 자리는 페이지로 마우스를 보낸다: 칩·도구 줄과 테두리만 덮개
                covers.push(Rect::from_min_max(r.min, pos2(r.max.x, tools.max.y)));
                covers.push(Rect::from_min_max(pos2(r.min.x, page.max.y), r.max));
                covers.push(Rect::from_min_max(pos2(r.min.x, page.min.y), pos2(page.min.x, page.max.y)));
                covers.push(Rect::from_min_max(pos2(page.max.x, page.min.y), pos2(r.max.x, page.max.y)));
            }
            _ => {}
        }
        if side_page.is_none() {
            covers.push(r);
        }
    }
    if let Some(c) = &f.info {
        covers.push(crate::info::draw(ui, lk, content, c, &mut out));
    }
    // 멈춘 탭: 마지막 화면 대신 안내
    let card_area = card_area.unwrap_or(content);
    if f.crashed && f.danger.is_none() {
        let keys = f.settings.is_none() && !st.palette.open && !st.address_open();
        covers.push(crate::crashed::card(ui, lk, card_area, keys, &mut out));
    }
    // 위험한 사이트 경고: 그 페이지 자리 전체를 덮는다
    if let Some(v) = f.danger {
        let keys = f.settings.is_none() && !st.palette.open && !st.address_open();
        covers.push(crate::danger::card(ui, lk, card_area, v, keys, &mut out));
    }
    // 요소 고르기 배너 (페이지 위 가운데)
    if f.zapping && f.settings.is_none() {
        covers.push(crate::boost::banner(ui, lk, content, &mut out));
    } else if let Some(c) = &f.clean
        && f.settings.is_none()
    {
        covers.push(crate::boost::clean_card(ui, lk, content, c, &mut out));
    } else if let Some(t) = &f.translate
        && f.settings.is_none()
    {
        covers.push(crate::translate::card(ui, lk, content, t, &mut out));
    }
    // 설정 창: 열려 있는 동안 아래 페이지는 누를 수 없다. Esc·바깥 클릭으로 닫는다 (팔레트가 떠 있으면 팔레트 먼저)
    st.settings_card = Rect::NOTHING;
    if let Some(v) = f.settings {
        let card = settings::panel(ui, lk, st, v, &mut out);
        covers.push(screen);
        if !st.palette.open {
            let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
            let clicked_out = ui.input(|i| i.pointer.primary_clicked())
                && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| !card.contains(p));
            let closing = out.iter().any(|a| matches!(a, Action::Command(Command::CloseSettings)));
            if (esc || clicked_out) && !closing {
                out.push(Action::Command(Command::CloseSettings));
            }
        }
    }
    // 메뉴: 페이지 오른쪽 클릭 메뉴 또는 더 보기 메뉴 (설정 창·팔레트가 열려 있으면 그리지 않는다)
    if f.settings.is_some() || st.palette.open {
        st.more_open = false;
    } else if let Some(m) = f.page_menu {
        st.more_open = false;
        covers.push(crate::menu::draw(ui, lk, screen, m, &mut st.menu_sel, true, &mut out));
        covers.push(screen);
    } else if st.more_open {
        let on_page = !f.url.is_empty() && f.url != "about:blank";
        let web = f.url.starts_with("http") && f.os_engine.is_none();
        let rows = crate::menu::more_rows(on_page, web, f.reading, st.focus);
        let h = crate::menu::height(&rows);
        let b = st.menu_btn;
        let x = if b.center().x > screen.center().x { b.max.x - crate::menu::W } else { b.min.x };
        let y = if b.center().y > screen.center().y { b.min.y - 4.0 - h } else { b.max.y + 4.0 };
        let v = crate::menu::MenuView { at: pos2(x, y), rows };
        covers.push(crate::menu::draw(ui, lk, screen, &v, &mut st.menu_sel, true, &mut out));
        covers.push(screen);
    }
    if out.iter().any(|a| matches!(a, Action::Command(Command::Menu(crate::menu::MenuOp::Close)))) {
        st.more_open = false;
        st.menu_sel = None;
    }
    if st.palette.open {
        command::draw(ui, lk, st, f, &mut out);
        covers.push(screen);
    }
    // 끌어서 검색: 끄는 동안 마우스 오른쪽 아래에 무엇을 할지 (마우스를 받지 않는다, 덮개도 아님)
    if let Some((text, at)) = f.drag_hint {
        drag_hint(ui, lk, screen, text, at);
    }
    focus_ring(ui, lk, st);
    Drawn { actions: out, content, covers, side_page }
}

/// 페이지를 그린 뒤: 둥근 모서리, 링크 주소 풍선, 팔레트 붙일 자리
#[allow(clippy::too_many_arguments)]
fn after_paint(
    ui: &mut Ui,
    lk: &Look,
    st: &mut ChromeState,
    f: &Frame,
    screen: Rect,
    painted: Painted,
    edge_to_edge: bool,
    out: &mut Vec<Action>,
    covers: &mut Vec<Rect>,
) {
    // 페이지도 모서리가 둥근 카드로 보이게 (`docs/design.md` 9.1). 창을 꽉 채운 한 장이면 각지게
    // 창 유리일 때는 모서리를 칠해서 둥글게 만들 수 없다 (그 자리가 투명해야 하므로). 앱이 모서리 픽셀을 지운다
    let round = !(edge_to_edge && painted.pages.len() == 1) && !lk.see_through;
    if round {
        for page in &painted.pages {
            match lk.backdrop {
                Some(bd) => bd.round_corners(ui.painter(), screen, *page, crate::tokens::radius::page()),
                None => {
                    let mut mesh = egui::Mesh::default();
                    crate::backdrop::corner_mesh_solid(&mut mesh, *page, crate::tokens::radius::page(), lk.bg);
                    ui.painter().add(mesh);
                }
            }
        }
    }
    // 마우스를 올린 링크의 주소: 페이지 왼쪽 아래에 작게
    if let (Some(text), Some(page)) = (f.status, painted.pages.first())
        && !text.is_empty()
    {
        let shown = short_url(text);
        let g = ui.painter().layout_no_wrap(shown, crate::tokens::font(12.0), lk.text_dim);
        let w = (g.size().x + 20.0).min(page.width() * 0.6);
        let r = Rect::from_min_size(pos2(page.min.x + 8.0, page.max.y - 8.0 - 26.0), vec2(w, 26.0));
        lk.card(ui.painter(), r, 13, Depth::Float);
        ui.painter().with_clip_rect(r.shrink2(vec2(10.0, 0.0))).galley(
            pos2(r.min.x + 10.0, r.center().y - g.size().y / 2.0),
            g,
            lk.text_dim,
        );
    }
    // 로그인 저장 제안 / 채우기 (페이지 오른쪽 위)
    if let Some(page) = painted.pages.first().copied()
        && !st.palette.open
    {
        if let Some(sl) = &f.save_login {
            covers.push(site::save_login_card(ui, lk, page, sl, out));
        } else if let Some(m) = &f.login_menu {
            covers.extend(site::login_menu(ui, lk, page, m, out));
        } else if !f.fill_users.is_empty() {
            covers.extend(site::fill_chips(ui, lk, page, f.fill_users, out));
        }
    }

    st.dock = painted.dock;
    if let Some(text) = painted.open_palette {
        st.palette.open_with(&text, false);
    }
    out.extend(painted.actions);
    covers.extend(painted.covers);
}

fn side_width(ui: &Ui, st: &ChromeState) -> f32 {
    ui.ctx().animate_value_with_time(
        Id::unique("eve-side-width"),
        if st.sidebar_expanded { layout::SIDEBAR } else { layout::RAIL },
        motion::medium(),
    )
}

fn side_panel(ui: &mut Ui, lk: &Look, st: &mut ChromeState, f: &Frame, side: Rect, out: &mut Vec<Action>) {
    if st.sidebar_expanded || side.width() > layout::RAIL + 40.0 {
        sidebar(ui, lk, st, f, side, out);
    } else {
        rail(ui, lk, st, f, side, out);
    }
}

/// 집중 모드에서 가장자리(4px)에 150ms 머물면 탭 UI가 페이지 위로 떠오른다.
/// 창 버튼은 그 쪽 위 모서리에 마우스를 올리면 나타난다.
fn focus_overlay(
    ui: &mut Ui,
    lk: &Look,
    st: &mut ChromeState,
    f: &Frame,
    screen: Rect,
    out: &mut Vec<Action>,
    covers: &mut Vec<Rect>,
) {
    let g = layout::GAP;
    let now = ui.input(|i| i.time);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let (final_rect, offset) = match st.layout {
        TabLayout::Vertical => {
            let w = side_width(ui, st);
            (Rect::from_min_size(screen.min + vec2(g, g), vec2(w, screen.height() - 2.0 * g)), vec2(-(w + g), 0.0))
        }
        TabLayout::Top => (
            Rect::from_min_size(screen.min + vec2(g, g), vec2(screen.width() - 2.0 * g, layout::STRIP)),
            vec2(0.0, -(layout::STRIP + g)),
        ),
    };
    let edge = match st.layout {
        TabLayout::Vertical => Rect::from_min_max(screen.min, pos2(screen.min.x + 4.0, screen.max.y)),
        TabLayout::Top => Rect::from_min_max(screen.min, pos2(screen.max.x, screen.min.y + 4.0)),
    };
    let on_edge = pointer.is_some_and(|p| edge.contains(p));
    if on_edge && !st.focus_reveal {
        let since = *st.edge_since.get_or_insert(now);
        if now - since >= 0.15 {
            st.focus_reveal = true;
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
        }
    } else if !on_edge {
        st.edge_since = None;
    }
    if st.focus_reveal && !st.palette.open && !on_edge && !pointer.is_some_and(|p| final_rect.expand(16.0).contains(p))
    {
        st.focus_reveal = false;
    }
    // 160ms, 빠르게 시작해 부드럽게 멈춘다
    let t = ui.ctx().animate_bool_with_time_and_easing(
        Id::unique("eve-focus-reveal"),
        st.focus_reveal,
        0.16,
        egui::emath::easing::cubic_out,
    );
    if t > 0.0 {
        let r = final_rect.translate(offset * (1.0 - t));
        match st.layout {
            TabLayout::Vertical => side_panel(ui, lk, st, f, r, out),
            TabLayout::Top => top_strip(ui, lk, st, f, r, out),
        }
        covers.push(r);
    }

    // 창 버튼: 위 모서리
    let panel_has_controls = st.controls == ControlsSide::Left || st.layout == TabLayout::Top;
    if !(panel_has_controls && t > 0.0) {
        let zone = match st.controls {
            ControlsSide::Left => Rect::from_min_size(screen.min, vec2(140.0, 48.0)),
            ControlsSide::Right => Rect::from_min_size(pos2(screen.max.x - 140.0, screen.min.y), vec2(140.0, 48.0)),
        };
        let near = pointer.is_some_and(|p| zone.contains(p));
        let tc = ui.ctx().animate_bool_with_time(Id::unique("eve-focus-caps"), near, motion::short());
        if tc > 0.0 {
            let card = match st.controls {
                ControlsSide::Left => Rect::from_min_size(screen.min + vec2(g, g), vec2(96.0, 36.0)),
                ControlsSide::Right => {
                    Rect::from_min_size(pos2(screen.max.x - g - 96.0, screen.min.y + g), vec2(96.0, 36.0))
                }
            };
            let card = card.translate(vec2(0.0, -8.0 * (1.0 - tc)));
            lk.card(ui.painter(), card, 18, Depth::Panel);
            window_controls(ui, lk, card, st, out);
            covers.push(zone);
        }
    }
}

fn drag_margins(ui: &mut Ui, screen: Rect, g: f32, out: &mut Vec<Action>) {
    let bands = [
        Rect::from_min_max(screen.min, pos2(screen.max.x, screen.min.y + g)),
        Rect::from_min_max(pos2(screen.min.x, screen.max.y - g), screen.max),
        Rect::from_min_max(screen.min, pos2(screen.min.x + g, screen.max.y)),
        Rect::from_min_max(pos2(screen.max.x - g, screen.min.y), screen.max),
    ];
    for (i, r) in bands.into_iter().enumerate() {
        drag_area(ui, r, ("margin", i), out);
    }
}

fn drag_area(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, out: &mut Vec<Action>) {
    let r = ui.interact(rect, Id::unique(("eve-drag", id)), Sense::CLICK | Sense::DRAG);
    if r.double_clicked() {
        out.push(Action::Window(WindowAction::ToggleMaximize));
    } else if r.drag_started() {
        out.push(Action::DragWindow);
    }
}

fn panel(ui: &Ui, pal: &Look, rect: Rect) {
    pal.card(ui.painter(), rect, radius::panel(), Depth::Panel);
}

/// 아이콘 버튼 (32×32, 마우스를 올리면 옅은 면, 누르면 살짝 작아짐)
fn icon_button(ui: &mut Ui, pal: &Look, rect: Rect, icon: Icon, enabled: bool, label: &str) -> bool {
    let id = Id::unique(("eve-ib", label, rect.min.x as i32, rect.min.y as i32));
    let r = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let t = ui.ctx().animate_bool_with_time(id.with("h"), enabled && r.hovered(), motion::color());
    let press = if r.is_pointer_button_down_on() { 0.94 } else { 1.0 };
    let p = ui.painter();
    p.rect_filled(rect.shrink(1.0), radius::control(), lerp(Color32::TRANSPARENT, pal.hover, t));
    let color = if !enabled { pal.text_faint.gamma_multiply(0.5) } else { lerp(pal.text_dim, pal.text, t) };
    let ir = Rect::from_center_size(rect.center(), vec2(16.0, 16.0) * press);
    icons::paint(p, ir, icon, color);
    r.on_hover_text(label).clicked() && enabled
}

/// 창 버튼 — 캡슐: 평소엔 회색 점, 마우스를 올리면 색이 피어난다 (`docs/design.md` 13.2)
fn window_controls(ui: &mut Ui, pal: &Look, rect: Rect, st: &ChromeState, out: &mut Vec<Action>) {
    let order: [(WindowAction, Color32, &str); 3] = match st.controls {
        ControlsSide::Left => [
            (WindowAction::Close, Color32::from_rgb(0xFF, 0x5F, 0x57), "닫기"),
            (WindowAction::Minimize, Color32::from_rgb(0xFE, 0xBC, 0x2E), "최소화"),
            (WindowAction::ToggleMaximize, Color32::from_rgb(0x28, 0xC8, 0x40), "최대화"),
        ],
        ControlsSide::Right => [
            (WindowAction::Minimize, Color32::from_rgb(0xFE, 0xBC, 0x2E), "최소화"),
            (WindowAction::ToggleMaximize, Color32::from_rgb(0x28, 0xC8, 0x40), "최대화"),
            (WindowAction::Close, Color32::from_rgb(0xFF, 0x5F, 0x57), "닫기"),
        ],
    };
    // 점 간격은 자리에 맞춘다: 넓으면 22px, 접힌 레일(64px)처럼 좁으면 줄여서 캡슐 안 가운데에
    let step = ((rect.width() - 8.0 - 28.0) / 2.0).clamp(14.0, 22.0);
    let w = step * 2.0 + 28.0;
    let caps = Rect::from_center_size(rect.center(), vec2(w, 24.0));
    let id = Id::unique("eve-wc");
    let hover_any = ui.rect_contains_pointer(caps);
    let t = ui.ctx().animate_bool_with_time(id, hover_any, motion::short());
    let p = ui.painter();
    p.rect_filled(caps, 12.0_f32, pal.hover);
    p.rect_stroke(caps, 12.0_f32, Stroke::new(1.0_f32, pal.edge), StrokeKind::Inside);
    for (i, (action, color, label)) in order.into_iter().enumerate() {
        let c = pos2(caps.center().x + (i as f32 - 1.0) * step, caps.center().y);
        let hit = Rect::from_center_size(c, vec2(step.min(20.0), 20.0));
        let r = ui.interact(hit, id.with(i), Sense::click());
        // 30ms씩 늦게 피어난다
        let ti = ((t * motion::short() - i as f32 * 0.03) / (motion::short() - 0.06)).clamp(0.0, 1.0);
        let radius = 4.0 + 2.0 * ti;
        let fill = lerp(pal.text_faint.gamma_multiply(0.8), color, ti);
        let p = ui.painter();
        p.circle_filled(c, if r.is_pointer_button_down_on() { radius * 0.85 } else { radius }, fill);
        if ti > 0.6 {
            let glyph = Color32::from_black_alpha((160.0 * ti) as u8);
            let s = 3.0;
            match action {
                WindowAction::Close => {
                    p.line_segment([c + vec2(-s, -s), c + vec2(s, s)], Stroke::new(1.4_f32, glyph));
                    p.line_segment([c + vec2(s, -s), c + vec2(-s, s)], Stroke::new(1.4_f32, glyph));
                }
                WindowAction::Minimize => {
                    p.line_segment([c + vec2(-s, 0.0), c + vec2(s, 0.0)], Stroke::new(1.4_f32, glyph));
                }
                WindowAction::ToggleMaximize => {
                    p.line_segment([c + vec2(-s, s), c + vec2(s, -s)], Stroke::new(1.4_f32, glyph));
                    p.line_segment([c + vec2(0.5, -s), c + vec2(s, -s)], Stroke::new(1.4_f32, glyph));
                    p.line_segment([c + vec2(s, -s), c + vec2(s, -0.5)], Stroke::new(1.4_f32, glyph));
                }
            }
        }
        let label = if action == WindowAction::ToggleMaximize && st.maximized { "원래 크기로" } else { label };
        if r.on_hover_text(label).clicked() {
            out.push(Action::Window(action));
        }
    }
}

fn lamp(ui: &Ui, pal: &Look, center: egui::Pos2, l: Lamp, loading: bool, r: f32) {
    let p = ui.painter();
    match l {
        Lamp::Asleep => {
            p.circle_stroke(center, r - 0.75, Stroke::new(1.5_f32, pal.text_faint));
        }
        _ => {
            let a = match l {
                Lamp::Active => 1.0,
                Lamp::Background => 0.6,
                _ => 0.3,
            };
            // 불러오는 중이면 등불이 천천히 숨 쉰다
            let pulse = if loading {
                ui.ctx().request_repaint();
                let t = ui.input(|i| i.time) as f32;
                0.55 + 0.45 * (t * 4.0).sin().abs()
            } else {
                1.0
            };
            p.circle_filled(center, r, pal.accent.gamma_multiply(a * pulse));
        }
    }
}

/// 접힌 세로 레일 (64px)
fn rail(ui: &mut Ui, pal: &Look, st: &mut ChromeState, f: &Frame, rect: Rect, out: &mut Vec<Action>) {
    panel(ui, pal, rect);
    drag_area(ui, rect, "rail", out);
    let mut y = rect.min.y + space::M;
    if st.controls == ControlsSide::Left {
        window_controls(ui, pal, Rect::from_min_size(pos2(rect.min.x, y), vec2(rect.width(), 24.0)), st, out);
        y += 24.0 + space::L;
    }
    let x = rect.center().x;
    let row = |y: f32| Rect::from_center_size(pos2(x, y + 16.0), vec2(32.0, 32.0));
    y = space_dots(ui, pal, f, rect, y, out);
    if icon_button(ui, pal, row(y), Icon::Search, true, "검색·명령 (Ctrl+K)") {
        st.open_palette();
    }
    y += 32.0 + space::S;
    if icon_button(ui, pal, row(y), Icon::Back, f.can_go_back, "뒤로") {
        out.push(Action::Back);
    }
    if let Some(s) = &f.site {
        if !s.host.is_empty() {
            y += 32.0 + space::XS;
            let b = Rect::from_center_size(pos2(x, y + 16.0), vec2(40.0, 32.0));
            if site::shield_button(ui, pal, b, s.blocked, s.shield_enabled && s.shield_on_site) {
                st.site_anchor = b;
                st.site_panel = !st.site_panel;
            }
        }
        y += 32.0 + space::XS;
        if site::moon_button(ui, pal, row(y), s.web_dark) {
            out.push(Action::Command(Command::ToggleWebDark));
        }
    }
    st.os_anchor = Rect::NOTHING;
    if let Some(engine) = f.os_engine {
        y += 32.0 + space::XS;
        st.os_anchor = row(y);
        if osbadge::badge(ui, pal, row(y), engine, false) {
            out.push(Action::Command(Command::BackToChrome));
        }
    }
    y += 32.0 + space::XS;
    if ai::button(ui, pal, row(y), st.ai.open) {
        out.push(Action::Command(Command::ToggleAiPanel));
    }
    st.dl_anchor = Rect::NOTHING;
    if let Some(v) = f.downloads.filter(|v| v.show_button) {
        y += 32.0 + space::XS;
        st.dl_anchor = row(y);
        if downloads::button(ui, pal, row(y), v, st.downloads_panel) {
            st.downloads_panel = !st.downloads_panel;
        }
    }
    st.ext_anchor = Rect::NOTHING;
    if let Some(v) = f.ext.filter(|v| !v.entries.is_empty()) {
        y += 32.0 + space::XS;
        st.ext_anchor = row(y);
        if extbar::button(ui, pal, row(y), st.ext_panel) {
            extbar::toggle(st, v, out);
        }
    }
    y += 32.0 + space::L;

    // 탭 타일 (40×40). 선택 강조는 이전 탭에서 미끄러져 온다.
    // 다 안 들어가면 지금 탭이 늘 보이도록 보이는 범위를 옮긴다 (아래에 새 탭 버튼 자리는 남긴다)
    let tile = 40.0;
    let bottom_reserved =
        rect.max.y - space::M - 5.0 * 32.0 - 4.0 * space::XS - if f.memory.is_some() { 26.0 } else { 0.0 };
    let fit = (((bottom_reserved - 2.0 * tile - y) / (tile + space::S)).floor() + 1.0).max(1.0) as usize;
    let first = if f.active >= fit { f.active + 1 - fit } else { 0 };
    let hl_y = ui.ctx().animate_value_with_time(
        Id::unique("eve-rail-hl"),
        y + f.active.saturating_sub(first) as f32 * (tile + space::S),
        motion::medium(),
    );
    if !f.tabs.is_empty() {
        let hl = Rect::from_min_size(pos2(x - tile / 2.0, hl_y), vec2(tile, tile));
        ui.painter().rect_filled(hl, 10.0_f32, pal.selected);
        ui.painter().rect_stroke(hl, 10.0_f32, Stroke::new(1.0_f32, pal.edge_strong), StrokeKind::Inside);
    }
    for (i, t) in f.tabs.iter().enumerate().skip(first).take(fit) {
        let r = Rect::from_min_size(pos2(x - tile / 2.0, y), vec2(tile, tile));
        let id = Id::unique(("eve-rail-tab", i));
        let resp = ui.interact(r, id, Sense::click());
        let h = ui.ctx().animate_bool_with_time(id, resp.hovered() && i != f.active, motion::color());
        let p = ui.painter();
        if i != f.active {
            p.rect_filled(r, 10.0_f32, lerp(pal.hover.gamma_multiply(0.5), pal.hover, h));
            p.rect_stroke(r, 10.0_f32, Stroke::new(1.0_f32, pal.edge), StrokeKind::Inside);
        }
        let color = if i == f.active { pal.text } else { lerp(pal.text_dim, pal.text, h) };
        match t.icon {
            // 사이트 아이콘: 활성 탭은 그대로, 나머지는 살짝 흐리게 (올리면 또렷하게)
            Some(tex) => {
                let tint = if i == f.active { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.7 + 0.3 * h) };
                let ir = Rect::from_center_size(r.center(), vec2(18.0, 18.0));
                p.image(tex, ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
            }
            None => {
                p.text(r.center(), Align2::CENTER_CENTER, t.initial(), crate::tokens::font(13.0), color);
            }
        }
        lamp(ui, pal, pos2(r.min.x - 7.0, r.center().y), t.lamp, t.loading && i == f.active, 3.0);
        let resp = resp.on_hover_text(t.label());
        if resp.clicked() {
            out.push(Action::Activate(i));
        }
        if resp.middle_clicked() {
            out.push(Action::Close(i));
        }
        tab_menu(&resp, i, i == f.active, t.lamp == Lamp::Asleep, t.stack.is_some(), out);
        y += tile + space::S;
    }
    let add = Rect::from_min_size(pos2(x - tile / 2.0, y), vec2(tile, tile));
    if add.max.y <= bottom_reserved {
        let resp = ui.interact(add, Id::unique("eve-rail-add"), Sense::click());
        let h = ui.ctx().animate_bool_with_time(Id::unique("eve-rail-add-h"), resp.hovered(), motion::color());
        ui.painter().rect_stroke(
            add,
            10.0_f32,
            Stroke::new(1.0_f32, lerp(pal.edge_strong, pal.accent, h * 0.6)),
            StrokeKind::Inside,
        );
        icons::paint(ui.painter(), Rect::from_center_size(add.center(), vec2(16.0, 16.0)), Icon::Plus, pal.text_faint);
        if resp.on_hover_text("새 탭 (Ctrl+T)").clicked() {
            out.push(Action::NewTab);
        }
    }

    // 아래: 탭 위치 바꾸기, 펼치기
    let mut by = rect.max.y - space::M - 32.0;
    if icon_button(ui, pal, row(by - 16.0), Icon::Expand, true, "사이드바 펼치기") {
        st.sidebar_expanded = true;
    }
    by -= 32.0 + space::XS;
    if icon_button(ui, pal, row(by - 16.0), Icon::LayoutTop, true, "상단 탭으로 바꾸기") {
        st.layout = TabLayout::Top;
    }
    by -= 32.0 + space::XS;
    if focus_button(ui, pal, st, row(by - 16.0)) {
        out.push(Action::Command(Command::ToggleFocus));
    }
    by -= 32.0 + space::XS;
    menu_button(ui, pal, st, row(by - 16.0));
    if let Some(m) = &f.memory {
        let (r, clicked) = memory::total_label(ui, pal, m, pos2(x, by - 20.0), Align2::CENTER_BOTTOM);
        st.mem_anchor = r;
        if clicked {
            st.memory_panel = !st.memory_panel;
        }
    }
}

/// 설정 단추 (톱니). 누르면 설정 창 (Ctrl+,)
/// 메뉴(더 보기) 단추: 단축키로 하던 일과 설정을 마우스로
fn menu_button(ui: &mut Ui, pal: &Look, st: &mut ChromeState, r: Rect) {
    st.menu_btn = r;
    if st.more_open {
        ui.painter().rect_filled(r, radius::control(), pal.pal.hover);
    }
    if icon_button(ui, pal, r, Icon::More, true, "메뉴 · 설정") {
        // 페이지 메뉴가 열려 있으면 그 덮개가 이 단추를 가린다 (둘이 함께 열리지 않는다)
        st.more_open = !st.more_open;
        st.menu_sel = None;
    }
}

fn focus_button(ui: &mut Ui, pal: &Look, st: &ChromeState, r: Rect) -> bool {
    let label = if st.focus { "집중 모드 끄기 (Ctrl+Shift+F)" } else { "집중 모드 (Ctrl+Shift+F)" };
    icon_button(ui, pal, r, Icon::Focus, true, label)
}

/// 레일의 공간 점: 지금 공간은 강조색 고리, 누르면 그 공간으로
fn space_dots(ui: &mut Ui, pal: &Look, f: &Frame, rect: Rect, y: f32, out: &mut Vec<Action>) -> f32 {
    if f.spaces.len() < 2 {
        return y;
    }
    let per_row = 3usize;
    let step = 16.0;
    let mut bottom = y;
    for (i, name) in f.spaces.iter().enumerate() {
        let (row, col) = (i / per_row, i % per_row);
        let in_row = (f.spaces.len() - row * per_row).min(per_row) as f32;
        let cx = rect.center().x - (in_row - 1.0) * step / 2.0 + col as f32 * step;
        let c = pos2(cx, y + 8.0 + row as f32 * step);
        let hit = Rect::from_center_size(c, vec2(step, step));
        let id = Id::unique(("eve-space-dot", i));
        let r = ui.interact(hit, id, Sense::click());
        let h = ui.ctx().animate_bool_with_time(id, r.hovered(), motion::color());
        let p = ui.painter();
        if i == f.active_space {
            p.circle_filled(c, 3.5, pal.accent);
            p.circle_stroke(c, 6.0, Stroke::new(1.5_f32, pal.accent.gamma_multiply(0.6)));
        } else {
            p.circle_filled(c, 3.0 + h, lerp(pal.text_faint, pal.text_dim, h));
        }
        if r.on_hover_text(format!("{name} 공간")).clicked() && i != f.active_space {
            out.push(Action::Command(Command::SwitchSpace(i)));
        }
        bottom = hit.max.y;
    }
    bottom + space::M
}

/// 사이드바의 공간 줄: 이름을 글자로, 지금 공간에만 밑줄. 오른쪽 끝에 새 공간 버튼
fn space_tabs(ui: &mut Ui, pal: &Look, st: &mut ChromeState, f: &Frame, r: Rect, out: &mut Vec<Action>) {
    let font = crate::tokens::font(12.0);
    let plus = Rect::from_min_size(pos2(r.max.x - 24.0, r.center().y - 12.0), vec2(24.0, 24.0));
    let mut x = r.min.x + 4.0;
    for (i, name) in f.spaces.iter().enumerate() {
        let active = i == f.active_space;
        let g = ui.painter().layout_no_wrap(name.clone(), font.clone(), pal.text);
        let w = g.size().x;
        if x + w > plus.min.x - 8.0 {
            break;
        }
        let hit = Rect::from_min_max(pos2(x - 4.0, r.min.y), pos2(x + w + 4.0, r.max.y));
        let id = Id::unique(("eve-space-tab", i));
        let resp = ui.interact(hit, id, Sense::click());
        let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), motion::color());
        let color = if active { pal.text } else { lerp(pal.text_faint, pal.text_dim, h) };
        ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, color);
        if active {
            let uy = r.center().y + 9.0;
            ui.painter().line_segment([pos2(x, uy), pos2(x + w, uy)], Stroke::new(2.0_f32, pal.accent));
        }
        let tip = if active { "두 번 누르면 이름 바꾸기" } else { "이 공간으로" };
        let resp = resp.on_hover_text(tip);
        if resp.double_clicked() && active {
            st.palette.open_with("이름 ", false);
        } else if resp.clicked() && !active {
            out.push(Action::Command(Command::SwitchSpace(i)));
        }
        x += w + 14.0;
    }
    if icon_button(ui, pal, plus, Icon::Plus, true, "새 공간") {
        out.push(Action::Command(Command::NewSpace));
    }
}

/// 펼친 사이드바 (248px)
fn sidebar(ui: &mut Ui, pal: &Look, st: &mut ChromeState, f: &Frame, rect: Rect, out: &mut Vec<Action>) {
    panel(ui, pal, rect);
    drag_area(ui, rect, "sidebar", out);
    let inner = rect.shrink(space::M);
    let mut y = inner.min.y;

    // 맨 위 줄: 창 버튼(왼쪽일 때) + 뒤로·앞으로·새로고침
    let top_row = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), 28.0));
    if st.controls == ControlsSide::Left {
        window_controls(ui, pal, Rect::from_min_size(top_row.min, vec2(76.0, 28.0)), st, out);
    }
    let nav = |i: f32| Rect::from_min_size(pos2(top_row.max.x - (3.0 - i) * 28.0, y), vec2(28.0, 28.0));
    if icon_button(ui, pal, nav(0.0), Icon::Back, f.can_go_back, "뒤로") {
        out.push(Action::Back);
    }
    if icon_button(ui, pal, nav(1.0), Icon::Forward, f.can_go_forward, "앞으로") {
        out.push(Action::Forward);
    }
    if icon_button(ui, pal, nav(2.0), Icon::Reload, true, "새로고침 (Ctrl+R)") {
        out.push(Action::Reload);
    }
    // 다운로드: 뒤로 버튼 왼쪽 (창 버튼과 겹치지 않을 때만)
    st.dl_anchor = Rect::NOTHING;
    if let Some(v) = f.downloads.filter(|v| v.show_button) {
        let r = Rect::from_min_size(pos2(nav(0.0).min.x - 4.0 - 28.0, y), vec2(28.0, 28.0));
        let controls_end = if st.controls == ControlsSide::Left { top_row.min.x + 76.0 } else { top_row.min.x };
        if r.min.x >= controls_end + 4.0 {
            st.dl_anchor = r;
            if downloads::button(ui, pal, r, v, st.downloads_panel) {
                st.downloads_panel = !st.downloads_panel;
            }
        }
    }
    y += 28.0 + space::L;

    // 주소 (누르면 주소 입력이 열린다)
    let addr = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), 32.0));
    let resp = ui.interact(addr, Id::unique("eve-side-addr"), Sense::click());
    let h = ui.ctx().animate_bool_with_time(Id::unique("eve-side-addr-h"), resp.hovered(), motion::color());
    let p = ui.painter();
    p.rect_filled(addr, radius::control(), lerp(pal.hover, pal.selected, h));
    p.rect_stroke(addr, radius::control(), Stroke::new(1.0_f32, pal.edge_strong), StrokeKind::Inside);
    icons::paint(p, Rect::from_min_size(addr.min + vec2(8.0, 8.0), vec2(16.0, 16.0)), Icon::Search, pal.text_faint);
    let shown = if f.url.is_empty() || f.url == "about:blank" {
        "검색 또는 주소 입력".to_string()
    } else {
        short_url(f.url)
    };
    // 오른쪽: 다크·방패 버튼 자리(66), OS 엔진 탭이면 그 왼쪽에 배지
    let badge_w = if f.os_engine.is_some() { osbadge::WIDE_W + 4.0 } else { 0.0 };
    let text_rect = Rect::from_min_max(addr.min + vec2(32.0, 0.0), addr.max - vec2(72.0 + badge_w, 0.0));
    p.with_clip_rect(text_rect).text(
        pos2(text_rect.min.x, addr.center().y),
        Align2::LEFT_CENTER,
        shown,
        crate::tokens::font(13.0),
        pal.text_faint,
    );
    if resp.on_hover_text("주소 입력 (Ctrl+L) · 검색·명령 (Ctrl+K)").clicked() {
        st.open_address(f.url);
    }
    st.os_anchor = Rect::NOTHING;
    if let Some(engine) = f.os_engine {
        let b = Rect::from_min_size(
            pos2(addr.max.x - 70.0 - osbadge::WIDE_W, addr.min.y + 5.0),
            vec2(osbadge::WIDE_W, 22.0),
        );
        st.os_anchor = b;
        if osbadge::badge(ui, pal, b, engine, true) {
            out.push(Action::Command(Command::BackToChrome));
        }
    }
    if let Some(s) = &f.site {
        let mut bx = addr.max.x - 2.0;
        if !s.host.is_empty() {
            bx -= 38.0;
            let b = Rect::from_min_size(pos2(bx, addr.min.y + 2.0), vec2(38.0, 28.0));
            if site::shield_button(ui, pal, b, s.blocked, s.shield_enabled && s.shield_on_site) {
                st.site_anchor = b;
                st.site_panel = !st.site_panel;
            }
        }
        bx -= 28.0;
        let m = Rect::from_min_size(pos2(bx, addr.min.y + 2.0), vec2(28.0, 28.0));
        if site::moon_button(ui, pal, m, s.web_dark) {
            out.push(Action::Command(Command::ToggleWebDark));
        }
    }
    y += 32.0 + space::S;
    space_tabs(ui, pal, st, f, Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), 28.0)), out);
    y += 28.0 + space::S;

    // 탭 목록 (행 32px). 선택 강조가 미끄러진다. 쌓기는 머리 줄 + 들여 쓴 탭
    let row_h = layout::TAB_ROW;
    let lines = tab_rows(f.tabs, f.stacks, f.active);
    let at = lines.iter().position(|r| matches!(r, Row::Tab { i, .. } if *i == f.active));
    let indent_of = |k: usize| matches!(lines.get(k), Some(Row::Tab { indent: true, .. }));
    let hl_y = ui.ctx().animate_value_with_time(
        Id::unique("eve-side-hl"),
        y + at.unwrap_or(0) as f32 * (row_h + 2.0),
        motion::medium(),
    );
    if let Some(k) = at {
        let dx = if indent_of(k) { STACK_INDENT } else { 0.0 };
        let hl = Rect::from_min_size(pos2(inner.min.x + dx, hl_y), vec2(inner.width() - dx, row_h));
        ui.painter().rect_filled(hl, radius::control(), pal.selected);
        ui.painter().rect_stroke(hl, radius::control(), Stroke::new(1.0_f32, pal.edge), StrokeKind::Inside);
    }
    let list_bottom = inner.max.y - 32.0 - space::S - if f.memory.is_some() { 22.0 } else { 0.0 };
    let mut rows = Vec::new();
    for line in &lines {
        let r = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), row_h));
        if r.max.y > list_bottom - row_h {
            break;
        }
        match *line {
            Row::Stack { id, count, first } => {
                let name = f.stacks.iter().find(|s| s.id == id).map_or("", |s| s.name.as_str());
                let open = lines.iter().any(|l| matches!(l, Row::Tab { i, indent: true } if *i == first));
                if stack_row(ui, pal, r, id, name, count, open) {
                    out.push(Action::Command(Command::ToggleStack(id)));
                }
            }
            Row::Tab { i, indent } => {
                let r = if indent { Rect::from_min_max(pos2(r.min.x + STACK_INDENT, r.min.y), r.max) } else { r };
                let t = &f.tabs[i];
                let hit = tab_row(ui, pal, r, i, t, i == f.active, st.drag == Some(i), out);
                if hit.drag {
                    st.drag = Some(i);
                } else if hit.clicked {
                    out.push(Action::Activate(i));
                }
                rows.push((i, r));
            }
        }
        y += row_h + 2.0;
    }
    tab_drag(ui, pal, st, &rows, true, out);
    let add = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), row_h));
    if add.max.y <= list_bottom {
        let resp = ui.interact(add, Id::unique("eve-side-add"), Sense::click());
        let h = ui.ctx().animate_bool_with_time(Id::unique("eve-side-add-h"), resp.hovered(), motion::color());
        let p = ui.painter();
        p.rect_filled(add, radius::control(), lerp(Color32::TRANSPARENT, pal.hover, h));
        icons::paint(p, Rect::from_min_size(add.min + vec2(8.0, 8.0), vec2(16.0, 16.0)), Icon::Plus, pal.text_faint);
        p.text(
            add.min + vec2(32.0, row_h / 2.0),
            Align2::LEFT_CENTER,
            "새 탭",
            crate::tokens::font(13.0),
            pal.text_faint,
        );
        if resp.clicked() {
            out.push(Action::NewTab);
        }
    }

    // 아래 줄: 탭 위치 바꾸기, 접기
    let b = inner.max.y - 32.0;
    if icon_button(
        ui,
        pal,
        Rect::from_min_size(pos2(inner.max.x - 64.0 - space::XS, b), vec2(32.0, 32.0)),
        Icon::LayoutTop,
        true,
        "상단 탭으로 바꾸기",
    ) {
        st.layout = TabLayout::Top;
    }
    if focus_button(ui, pal, st, Rect::from_min_size(pos2(inner.max.x - 96.0 - 2.0 * space::XS, b), vec2(32.0, 32.0))) {
        out.push(Action::Command(Command::ToggleFocus));
    }
    menu_button(ui, pal, st, Rect::from_min_size(pos2(inner.max.x - 128.0 - 3.0 * space::XS, b), vec2(32.0, 32.0)));
    if ai::button(
        ui,
        pal,
        Rect::from_min_size(pos2(inner.max.x - 160.0 - 4.0 * space::XS, b), vec2(32.0, 32.0)),
        st.ai.open,
    ) {
        out.push(Action::Command(Command::ToggleAiPanel));
    }
    // 확장: 도구 줄의 AI 왼쪽 (맨 위 줄은 창 버튼·탐색 버튼·다운로드로 차 있다)
    st.ext_anchor = Rect::NOTHING;
    if let Some(v) = f.ext.filter(|v| !v.entries.is_empty()) {
        let r = Rect::from_min_size(pos2(inner.max.x - 192.0 - 5.0 * space::XS, b), vec2(32.0, 32.0));
        st.ext_anchor = r;
        if extbar::button(ui, pal, r, st.ext_panel) {
            extbar::toggle(st, v, out);
        }
    }
    if let Some(m) = &f.memory {
        // 도구 줄이 차 있어 그 위 한 줄에 (왼쪽)
        let (r, clicked) = memory::total_label(ui, pal, m, pos2(inner.min.x + 2.0, b - 12.0), Align2::LEFT_CENTER);
        st.mem_anchor = r;
        if clicked {
            st.memory_panel = !st.memory_panel;
        }
    }
    if icon_button(
        ui,
        pal,
        Rect::from_min_size(pos2(inner.max.x - 32.0, b), vec2(32.0, 32.0)),
        Icon::Collapse,
        true,
        "사이드바 접기",
    ) {
        st.sidebar_expanded = false;
    }
}

/// 탭 한 줄. 눌렸으면 true. 닫기 버튼은 마우스를 올렸을 때만 보인다.
/// 끈 탭을 놓을 자리
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAt {
    /// `i`번 행 앞 (`n`이면 맨 끝)
    Between(usize),
    /// `i`번 행 위 (쌓기)
    Onto(usize),
    None,
}

/// 마우스가 탭 목록의 어디에 있는가. 행의 앞쪽·뒤쪽 25%는 사이, 가운데 50%는 그 행 위.
/// 세로 목록은 y로, 가로 목록(상단 탭)은 x로 본다. 목록 밖(옆으로, 또는 행 하나 높이보다 멀리)은 None
pub fn drop_slot(rows: &[Rect], p: Pos2, vertical: bool) -> DropAt {
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return DropAt::None };
    let along = |r: &Rect| if vertical { (r.min.y, r.max.y) } else { (r.min.x, r.max.x) };
    let (pa, pc) = if vertical { (p.y, p.x) } else { (p.x, p.y) };
    let (c0, c1) = if vertical { (first.min.x, first.max.x) } else { (first.min.y, first.max.y) };
    if pc < c0 || pc > c1 {
        return DropAt::None;
    }
    let size = along(first).1 - along(first).0;
    if pa < along(first).0 - size || pa > along(last).1 + size {
        return DropAt::None;
    }
    if pa < along(first).0 {
        return DropAt::Between(0);
    }
    for (i, r) in rows.iter().enumerate() {
        let (a, b) = along(r);
        if pa < a {
            return DropAt::Between(i);
        }
        if pa <= b {
            let q = (b - a) / 4.0;
            return if pa < a + q {
                DropAt::Between(i)
            } else if pa > b - q {
                DropAt::Between(i + 1)
            } else {
                DropAt::Onto(i)
            };
        }
    }
    DropAt::Between(rows.len())
}

/// 탭 끌기: 끄는 동안 놓일 자리에 선을 긋고, 놓으면 액션을 낸다. Esc면 그친다.
/// `rows`: (탭 번호, 행 자리)
fn tab_drag(
    ui: &mut Ui,
    pal: &Look,
    st: &mut ChromeState,
    rows: &[(usize, Rect)],
    vertical: bool,
    out: &mut Vec<Action>,
) {
    let Some(from) = st.drag else { return };
    // 창 밖으로 나가면 취소한다: 밖에서 뗀 것은 창이 받지 못해 끌기가 계속 남는다
    if ui.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.latest_pos().is_none()) {
        st.drag = None;
        return;
    }
    let rects: Vec<Rect> = rows.iter().map(|r| r.1).collect();
    let pointer = ui.input(|i| i.pointer.latest_pos());
    // 페이지 위면 페이지 쪽(`page_drop`)이 맡는다
    if pointer.is_some_and(|p| st.page_rect.contains(p)) {
        return;
    }
    let slot = pointer.map_or(DropAt::None, |p| drop_slot(&rects, p, vertical));
    // 놓일 자리 표시
    let p = ui.painter();
    match slot {
        DropAt::Between(k) if !rects.is_empty() => {
            let (a, b) = if k < rects.len() {
                let r = rects[k];
                if vertical {
                    (pos2(r.min.x, r.min.y - 1.0), pos2(r.max.x, r.min.y - 1.0))
                } else {
                    (pos2(r.min.x - 2.0, r.min.y), pos2(r.min.x - 2.0, r.max.y))
                }
            } else {
                let r = rects[rects.len() - 1];
                if vertical {
                    (pos2(r.min.x, r.max.y + 1.0), pos2(r.max.x, r.max.y + 1.0))
                } else {
                    (pos2(r.max.x + 2.0, r.min.y), pos2(r.max.x + 2.0, r.max.y))
                }
            };
            p.line_segment([a, b], Stroke::new(2.0_f32, pal.accent));
        }
        DropAt::Onto(k) if rows[k].0 != from => {
            p.rect_stroke(rects[k], radius::control(), Stroke::new(2.0_f32, pal.accent), StrokeKind::Inside);
        }
        _ => {}
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    if !ui.input(|i| i.pointer.any_released() || !i.pointer.any_down()) {
        return;
    }
    st.drag = None;
    if let DropAt::Onto(k) = slot
        && rows[k].0 != from
    {
        out.push(Action::Command(Command::StackTabs { from, onto: rows[k].0 }));
    }
    if let DropAt::Between(k) = slot {
        // 목록의 k번 앞 = 탭 번호로는 rows[k]의 탭 앞 (끝이면 마지막 탭 뒤)
        let before = rows.get(k).map_or_else(|| rows.last().map_or(0, |r| r.0 + 1), |r| r.0);
        let to = if before > from { before - 1 } else { before };
        if to != from {
            out.push(Action::MoveTab { from, to });
        }
    }
}

/// 탭을 페이지 위로 끌 때: 왼쪽·오른쪽 절반에 덮개와 "…에 나란히" 글, 놓으면 `DropOnPage`.
/// 지금 탭은 자기 옆에 놓을 수 없으니 덮개도 없다. 끄는 동안 페이지는 마우스를 받지 않는다
fn page_drop(
    ui: &mut Ui,
    lk: &Look,
    st: &mut ChromeState,
    f: &Frame,
    content: Rect,
    out: &mut Vec<Action>,
    covers: &mut Vec<Rect>,
) {
    st.page_rect = content;
    let Some(tab) = st.drag else { return };
    covers.push(content);
    let pointer = ui.input(|i| i.pointer.latest_pos()).filter(|p| content.contains(*p));
    if tab == f.active || tab >= f.tabs.len() {
        // 페이지 위에서 놓으면 그냥 그친다 (목록 쪽은 페이지 위 놓기를 맡지 않는다)
        if pointer.is_some() && ui.input(|i| i.pointer.any_released() || !i.pointer.any_down()) {
            st.drag = None;
        }
        return;
    }
    let Some(p) = pointer else { return };
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        st.drag = None;
        return;
    }
    let mid = content.center().x;
    let side = if p.x < mid { Side::Left } else { Side::Right };
    let halves = [
        (Rect::from_min_max(content.min, pos2(mid - 4.0, content.max.y)), Side::Left, "왼쪽에 나란히"),
        (Rect::from_min_max(pos2(mid + 4.0, content.min.y), content.max), Side::Right, "오른쪽에 나란히"),
    ];
    let painter = ui.painter();
    for (r, s, label) in halves {
        let r = r.shrink(8.0);
        let on = s == side;
        let fill = lk.accent.gamma_multiply(if on { 0.22 } else { 0.07 });
        painter.rect_filled(r, radius::float(), fill);
        if on {
            painter.rect_stroke(r, radius::float(), Stroke::new(2.0_f32, lk.accent), StrokeKind::Inside);
        }
        let color = if on { lk.text } else { lk.text_dim };
        painter.text(r.center(), egui::Align2::CENTER_CENTER, label, crate::tokens::font(15.0), color);
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    if ui.input(|i| i.pointer.any_released() || !i.pointer.any_down()) {
        st.drag = None;
        out.push(Action::Command(Command::DropOnPage { tab, side }));
    }
}

/// 상단 탭의 쌓기 칩 오른쪽 끝 구성 수 배지 (마우스를 올리면 닫기 단추에 자리를 내준다)
fn stack_badge(ui: &Ui, pal: &Look, r: Rect, count: usize) {
    if ui.rect_contains_pointer(r) {
        return;
    }
    let p = ui.painter();
    let g = p.layout_no_wrap(count.to_string(), crate::tokens::font(10.0), pal.on_accent);
    let w = (g.size().x + 10.0).max(18.0);
    let b = Rect::from_min_size(pos2(r.max.x - 8.0 - w, r.center().y - 8.0), vec2(w, 16.0));
    p.rect_filled(b, 8.0_f32, pal.accent);
    p.galley(b.center() - g.size() / 2.0, g, pal.on_accent);
}

/// 쌓기 안 탭의 들여쓰기
const STACK_INDENT: f32 = 14.0;

/// 쌓기 머리 줄: 접힘 표시(삼각형)·이름·구성 수. 누르면 true (접고 펴기)
fn stack_row(ui: &mut Ui, pal: &Look, r: Rect, id: u32, name: &str, count: usize, open: bool) -> bool {
    let resp = ui.interact(r, Id::unique(("eve-stack", id)), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, radius::control(), pal.hover);
    }
    let c = pos2(r.min.x + 12.0, r.center().y);
    let tri = if open {
        vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)]
    } else {
        vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)]
    };
    p.add(egui::Shape::convex_polygon(tri, pal.text_dim, Stroke::NONE));
    let g = p.layout_no_wrap(count.to_string(), crate::tokens::font(11.0), pal.text_faint);
    let badge = Rect::from_center_size(pos2(r.max.x - 16.0, r.center().y), vec2((g.size().x + 10.0).max(18.0), 16.0));
    p.rect_filled(badge, 8.0_f32, pal.hover);
    p.galley(badge.center() - g.size() / 2.0, g, pal.text_faint);
    let tr = Rect::from_min_max(pos2(r.min.x + 24.0, r.min.y), pos2(badge.min.x - 6.0, r.max.y));
    let label = if name.is_empty() { "쌓기" } else { name };
    p.with_clip_rect(tr).text(
        pos2(tr.min.x, r.center().y),
        Align2::LEFT_CENTER,
        label,
        crate::tokens::font(12.5),
        pal.text_dim,
    );
    resp.on_hover_text(if open { "쌓기 접기" } else { "쌓기 펼치기" }).clicked()
}

/// 탭 행을 누른 결과
#[derive(Clone, Copy, Default)]
struct TabHit {
    clicked: bool,
    /// 끌기 시작
    drag: bool,
}

#[allow(clippy::too_many_arguments)]
fn tab_row(
    ui: &mut Ui,
    pal: &Look,
    r: Rect,
    i: usize,
    t: &TabView,
    active: bool,
    dragging: bool,
    out: &mut Vec<Action>,
) -> TabHit {
    let id = Id::unique(("eve-tab", i));
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let hovered = ui.rect_contains_pointer(r);
    let h = ui.ctx().animate_bool_with_time(id.with("h"), hovered && !active, motion::color());
    let p = ui.painter();
    p.rect_filled(r, radius::control(), lerp(Color32::TRANSPARENT, pal.hover, h));
    // 상태 점, 그 옆에 사이트 아이콘 (있을 때)
    let text_left = if let Some(tex) = t.icon {
        lamp(ui, pal, pos2(r.min.x + 8.0, r.center().y), t.lamp, t.loading, 3.0);
        let ir = Rect::from_center_size(pos2(r.min.x + 24.0, r.center().y), vec2(16.0, 16.0));
        let tint = if t.lamp == Lamp::Asleep { Color32::WHITE.gamma_multiply(0.5) } else { Color32::WHITE };
        ui.painter().image(tex, ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
        r.min.x + 38.0
    } else {
        lamp(ui, pal, pos2(r.min.x + 12.0, r.center().y), t.lamp, t.loading, 4.0);
        r.min.x + 24.0
    };
    let close = Rect::from_center_size(pos2(r.max.x - 14.0, r.center().y), vec2(22.0, 22.0));
    let mut text_max = if hovered { close.min.x - 4.0 } else { r.max.x - 8.0 };
    // 탭별 메모리는 마우스를 올렸을 때만
    if hovered {
        let label = match (t.lamp, t.memory) {
            (Lamp::Asleep, _) => Some("잠듦".to_string()),
            (_, Some(b)) => Some(memory::fmt_bytes(b)),
            _ => None,
        };
        if let Some(label) = label {
            let g = ui.painter().layout_no_wrap(label, crate::tokens::font(11.0), pal.text_faint);
            let gx = close.min.x - 4.0 - g.size().x;
            ui.painter().galley(pos2(gx, r.center().y - g.size().y / 2.0), g, pal.text_faint);
            text_max = gx - 6.0;
        }
    }
    // 소리: 스피커 (누르면 끄고 켠다). 제목 오른쪽 끝, 닫기 단추 앞
    if t.audible || t.muted {
        let sr = Rect::from_center_size(pos2(text_max - 10.0, r.center().y), vec2(18.0, 18.0));
        let sp = ui.interact(sr, id.with("snd"), Sense::click());
        let icon = if t.muted { Icon::Muted } else { Icon::Speaker };
        let c = if sp.hovered() { pal.text } else { pal.text_dim };
        icons::paint(ui.painter(), sr.shrink(2.0), icon, c);
        if sp.on_hover_text(if t.muted { "소리 켜기" } else { "소리 끄기" }).clicked() {
            out.push(Action::ToggleMute(i));
        }
        text_max = sr.min.x - 4.0;
    }
    let p = ui.painter();
    let color = if active {
        pal.text
    } else if t.lamp == Lamp::Asleep {
        pal.text_faint
    } else {
        lerp(pal.text_dim, pal.text, h)
    };
    let font = crate::tokens::font(13.0);
    let tr = Rect::from_min_max(pos2(text_left, r.min.y), pos2(text_max, r.max.y));
    p.with_clip_rect(tr).text(pos2(tr.min.x, r.center().y), Align2::LEFT_CENTER, t.label(), font, color);
    if hovered {
        let cr = ui.interact(close, id.with("x"), Sense::click());
        let ch = cr.hovered();
        if ch {
            ui.painter().rect_filled(close, 6.0_f32, pal.hover);
        }
        icons::paint(ui.painter(), close.shrink(5.0), Icon::Close, if ch { pal.text } else { pal.text_faint });
        if cr.on_hover_text("탭 닫기 (Ctrl+W)").clicked() {
            out.push(Action::Close(i));
            return TabHit::default();
        }
    }
    if dragging {
        // 끄는 탭은 옅게
        ui.painter().rect_filled(r, radius::control(), pal.hover);
    }
    if resp.middle_clicked() {
        out.push(Action::Close(i));
        return TabHit::default();
    }
    tab_menu(&resp, i, active, t.lamp == Lamp::Asleep, t.stack.is_some(), out);
    TabHit { clicked: resp.clicked(), drag: resp.drag_started_by(egui::PointerButton::Primary) }
}

/// 탭 오른쪽 클릭 메뉴
fn tab_menu(resp: &egui::Response, i: usize, active: bool, asleep: bool, stacked: bool, out: &mut Vec<Action>) {
    resp.context_menu(|ui| {
        if stacked && ui.button("쌓기에서 빼기").clicked() {
            out.push(Action::Command(Command::Unstack(i)));
            ui.close();
        }
        if !active && !asleep && ui.button("탭 재우기").clicked() {
            out.push(Action::Command(Command::SleepTab(i)));
            ui.close();
        }
        if !active && ui.button("옆에 타일로 열기").clicked() {
            out.push(Action::Command(Command::TileWith(i)));
            ui.close();
        }
        if ui.button("탭 닫기").clicked() {
            out.push(Action::Close(i));
            ui.close();
        }
    });
}

/// 상단 탭 줄 (44px)
fn top_strip(ui: &mut Ui, pal: &Look, st: &mut ChromeState, f: &Frame, rect: Rect, out: &mut Vec<Action>) {
    panel(ui, pal, rect);
    drag_area(ui, rect, "strip", out);
    let inner = rect.shrink2(vec2(space::M, 6.0));
    let mut x = inner.min.x;
    let mut right = inner.max.x;
    if st.controls == ControlsSide::Left {
        window_controls(ui, pal, Rect::from_min_size(pos2(x, inner.min.y), vec2(76.0, inner.height())), st, out);
        x += 76.0 + space::S;
    } else {
        window_controls(
            ui,
            pal,
            Rect::from_min_size(pos2(right - 76.0, inner.min.y), vec2(76.0, inner.height())),
            st,
            out,
        );
        right -= 76.0 + space::S;
    }
    let btn = |x: f32| Rect::from_min_size(pos2(x, inner.center().y - 16.0), vec2(32.0, 32.0));
    if icon_button(ui, pal, btn(x), Icon::Back, f.can_go_back, "뒤로") {
        out.push(Action::Back);
    }
    x += 32.0;
    if icon_button(ui, pal, btn(x), Icon::Forward, f.can_go_forward, "앞으로") {
        out.push(Action::Forward);
    }
    x += 32.0;
    if icon_button(ui, pal, btn(x), Icon::Reload, true, "새로고침 (Ctrl+R)") {
        out.push(Action::Reload);
    }
    x += 32.0 + space::S;
    if f.spaces.len() > 1 {
        x = space_chip(ui, pal, st, f, pos2(x, inner.center().y)) + space::S;
    }

    // 오른쪽 도구: 설정, 세로 탭으로, 주소 입력
    right -= 32.0;
    menu_button(ui, pal, st, btn(right));
    right -= 32.0;
    if icon_button(ui, pal, btn(right), Icon::LayoutSide, true, "세로 탭으로 바꾸기") {
        st.layout = TabLayout::Vertical;
    }
    right -= 32.0;
    if icon_button(ui, pal, btn(right), Icon::Search, true, "검색·명령 (Ctrl+K)") {
        st.open_palette();
    }
    if let Some(s) = &f.site {
        if !s.host.is_empty() {
            right -= 40.0;
            let b = Rect::from_min_size(pos2(right, inner.center().y - 16.0), vec2(40.0, 32.0));
            if site::shield_button(ui, pal, b, s.blocked, s.shield_enabled && s.shield_on_site) {
                st.site_anchor = b;
                st.site_panel = !st.site_panel;
            }
        }
        right -= 32.0;
        if site::moon_button(ui, pal, btn(right), s.web_dark) {
            out.push(Action::Command(Command::ToggleWebDark));
        }
    }
    st.os_anchor = Rect::NOTHING;
    if let Some(engine) = f.os_engine {
        right -= osbadge::WIDE_W + 4.0;
        let b = Rect::from_min_size(pos2(right + 2.0, inner.center().y - 12.0), vec2(osbadge::WIDE_W, 24.0));
        st.os_anchor = b;
        if osbadge::badge(ui, pal, b, engine, true) {
            out.push(Action::Command(Command::BackToChrome));
        }
    }
    st.dl_anchor = Rect::NOTHING;
    if let Some(v) = f.downloads.filter(|v| v.show_button) {
        right -= 32.0;
        st.dl_anchor = btn(right);
        if downloads::button(ui, pal, btn(right), v, st.downloads_panel) {
            st.downloads_panel = !st.downloads_panel;
        }
    }
    st.ext_anchor = Rect::NOTHING;
    if let Some(v) = f.ext.filter(|v| !v.entries.is_empty()) {
        right -= 32.0;
        st.ext_anchor = btn(right);
        if extbar::button(ui, pal, btn(right), st.ext_panel) {
            extbar::toggle(st, v, out);
        }
    }
    right -= 32.0;
    if ai::button(ui, pal, btn(right), st.ai.open) {
        out.push(Action::Command(Command::ToggleAiPanel));
    }
    right -= 32.0;
    if focus_button(ui, pal, st, btn(right)) {
        out.push(Action::Command(Command::ToggleFocus));
    }
    right -= space::S;
    if let Some(m) = &f.memory {
        let (r, clicked) = memory::total_label(ui, pal, m, pos2(right, inner.center().y), Align2::RIGHT_CENTER);
        st.mem_anchor = r;
        if clicked {
            st.memory_panel = !st.memory_panel;
        }
        right = r.min.x - space::S;
    }

    // 탭: 폭 96~200px, 남는 자리에 맞춰 줄어든다 (탭 사이 간격 4px까지 계산).
    // 그래도 다 안 들어가면 지금 탭이 늘 보이도록 보이는 범위를 옮긴다
    let gap = 4.0;
    // 쌓기는 칩 하나: 지금 탭이 든 쌓기면 지금 탭, 아니면 첫 탭. (보일 탭 번호, 쌓기 구성 수)
    let mut chips: Vec<(usize, usize)> = Vec::new();
    for line in tab_rows(f.tabs, f.stacks, usize::MAX) {
        match line {
            Row::Tab { i, .. } => chips.push((i, 1)),
            Row::Stack { count, first, .. } => {
                let shown = if (first..first + count).contains(&f.active) { f.active } else { first };
                chips.push((shown, count));
            }
        }
    }
    let at = chips.iter().position(|c| c.0 == f.active).unwrap_or(0);
    let n = chips.len().max(1);
    let avail = (right - x - 36.0).max(60.0);
    let tw = ((avail - gap * (n as f32 - 1.0)) / n as f32).clamp(96.0, 200.0).min(avail);
    let fit = (((avail + gap) / (tw + gap)).floor() as usize).max(1);
    let first = if at >= fit { at + 1 - fit } else { 0 };
    let hl_x = ui.ctx().animate_value_with_time(
        Id::unique("eve-top-hl"),
        x + (at.saturating_sub(first)) as f32 * (tw + gap),
        motion::medium(),
    );
    let h = 32.0;
    let ty = inner.center().y - h / 2.0;
    if !f.tabs.is_empty() {
        let hl = Rect::from_min_size(pos2(hl_x, ty), vec2(tw, h));
        ui.painter().rect_filled(hl, radius::control(), pal.selected);
        ui.painter().rect_stroke(hl, radius::control(), Stroke::new(1.0_f32, pal.edge), StrokeKind::Inside);
    }
    let mut rows = Vec::new();
    for &(i, count) in chips.iter().skip(first).take(fit) {
        let t = &f.tabs[i];
        let r = Rect::from_min_size(pos2(x, ty), vec2(tw, h));
        let hit = tab_row(ui, pal, r, i, t, i == f.active, st.drag == Some(i), out);
        if count > 1 {
            stack_badge(ui, pal, r, count);
        }
        if hit.drag {
            st.drag = Some(i);
        } else if hit.clicked {
            out.push(Action::Activate(i));
        }
        rows.push((i, r));
        x += tw + gap;
    }
    tab_drag(ui, pal, st, &rows, false, out);
    if icon_button(ui, pal, btn(x), Icon::Plus, true, "새 탭 (Ctrl+T)") {
        out.push(Action::NewTab);
    }
}

/// 상단 줄의 공간 이름. 누르면 공간 목록이 있는 팔레트가 열린다. 오른쪽 끝 x를 돌려준다
fn space_chip(ui: &mut Ui, pal: &Look, st: &mut ChromeState, f: &Frame, left_center: egui::Pos2) -> f32 {
    let name = f.spaces.get(f.active_space).cloned().unwrap_or_default();
    let g = ui.painter().layout_no_wrap(name, crate::tokens::font(12.0), pal.text_dim);
    let r = Rect::from_min_size(pos2(left_center.x, left_center.y - 14.0), vec2(g.size().x + 36.0, 28.0));
    let resp = ui.interact(r, Id::unique("eve-space-chip"), Sense::click());
    let h = ui.ctx().animate_bool_with_time(Id::unique("eve-space-chip-h"), resp.hovered(), motion::color());
    let p = ui.painter();
    p.rect_filled(r, 14.0_f32, lerp(pal.hover, pal.selected, h));
    icons::paint(p, Rect::from_min_size(r.min + vec2(9.0, 7.0), vec2(14.0, 14.0)), Icon::Spaces, pal.accent);
    p.galley(pos2(r.min.x + 28.0, r.center().y - g.size().y / 2.0), g, pal.text_dim);
    if resp.on_hover_text("공간 바꾸기").clicked() {
        st.palette.open_with("공간", false);
    }
    r.max.x
}

/// 사이드바에 보일 짧은 주소: 스킴과 www를 떼고, `%EB%9F%AC` 같은 인코딩을 한글로 푼다
pub fn short_url(url: &str) -> String {
    let s = url.split("://").nth(1).unwrap_or(url);
    let s = s.strip_prefix("www.").unwrap_or(s);
    percent_decode(s.trim_end_matches('/'))
}

/// 퍼센트 인코딩을 UTF-8로 푼다. 잘못된 부분은 그대로 둔다.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn tab(title: &str, url: &str) -> TabView {
        TabView {
            title: title.into(),
            url: url.into(),
            loading: false,
            lamp: Lamp::Background,
            memory: None,
            icon: None,
            audible: false,
            muted: false,
            stack: None,
        }
    }

    /// 화면 없이 크롬(탭·주소·사이드바)을 한 번 그려 웹 페이지 자리와 그린 글을 본다.
    /// egui를 올릴 때 배치가 바뀌지 않았는지 확인하는 기준
    fn draw_once(size: egui::Vec2) -> (Rect, Vec<String>) {
        let mut st = ChromeState { sidebar_expanded: true, ..Default::default() };
        let (content, _, texts) = draw_with(size, &mut st, None);
        (content, texts)
    }

    /// `draw_once`와 같되 상태와 다운로드 정보를 받고, 떠 있는 UI 자리도 돌려준다
    fn draw_with(
        size: egui::Vec2,
        st: &mut ChromeState,
        downloads: Option<&DownloadsView>,
    ) -> (Rect, Vec<Rect>, Vec<String>) {
        let shots = frames(size, st, downloads, None, vec![vec![]; 3]);
        let last = shots.into_iter().last().expect("한 장 이상");
        (last.content, last.covers, last.texts.into_iter().map(|t| t.0).collect())
    }

    /// 한 장 그린 결과
    #[test]
    fn menu_button_in_every_layout_opens_a_menu_that_reaches_settings() {
        let size = egui::vec2(1280.0, 800.0);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), size);
        let tabs: Vec<TabView> = (0..3).map(|i| tab(&format!("탭 {i}"), "https://a.example/")).collect();
        let mem = crate::memory::MemoryView { total: 300 << 20, budget: 0, sleep_after_min: 30, archived: 0 };
        let set = move |f: &mut Frame<'_>| f.memory = Some(mem);
        for (layout, expanded) in [(TabLayout::Vertical, false), (TabLayout::Vertical, true), (TabLayout::Top, false)] {
            let mut st = ChromeState { layout, sidebar_expanded: expanded, ..ChromeState::default() };
            let shots = frames_tabs(size, &mut st, &tabs, vec![vec![]; 2], &set);
            let b = st.menu_btn;
            assert!(b.is_positive() && screen.contains_rect(b), "{layout:?} {expanded}: {b:?}");
            let last = shots.last().unwrap();
            assert!(!last.content.intersects(b), "페이지 밖");
            for (t, r, _) in &last.texts {
                assert!(!r.intersects(b), "{layout:?} {expanded}: 글 {t:?}과 겹침");
            }
            // 메뉴를 열고 "설정"을 누른다 (메뉴는 화면 안, 단추와 겹치지 않는다)
            let shots = frames_tabs(size, &mut st, &tabs, click_at(b.center()), &set);
            assert!(st.more_open, "{layout:?} {expanded}: 메뉴가 열린다");
            let last = shots.last().unwrap();
            let item = last.visible("설정").expect("메뉴의 설정");
            assert!(screen.contains_rect(item) && !item.intersects(b), "{layout:?} {expanded}: {item:?}");
            assert!(last.visible("다운로드").is_some() && last.visible("집중 모드").is_some());
            let shots = frames_tabs(size, &mut st, &tabs, click_at(item.center()), &set);
            let got = shots
                .iter()
                .flat_map(|s| s.actions.iter())
                .any(|a| matches!(a, Action::Command(Command::OpenSettings(None))));
            assert!(got, "{layout:?} {expanded}");
            assert!(!st.more_open, "고르면 닫힌다");
        }
    }

    pub(crate) struct Shot {
        pub content: Rect,
        pub actions: Vec<Action>,
        pub covers: Vec<Rect>,
        /// (글, 자리, 잘라 그리는 자리)
        pub texts: Vec<(String, Rect, Rect)>,
        pub side_page: Option<(Rect, egui::layers::ShapeIdx)>,
    }

    impl Shot {
        /// 보이는(잘리지 않은) 글의 자리
        pub fn visible(&self, text: &str) -> Option<Rect> {
            self.texts.iter().find(|(t, r, clip)| t == text && clip.contains(r.center())).map(|(_, r, _)| *r)
        }
    }

    /// 화면 없이 여러 장을 그린다. 장마다 `inputs`의 입력(마우스·키)을 넣는다
    pub(crate) fn frames(
        size: egui::Vec2,
        st: &mut ChromeState,
        downloads: Option<&DownloadsView>,
        settings: Option<&crate::settings::SettingsView>,
        inputs: Vec<Vec<egui::Event>>,
    ) -> Vec<Shot> {
        frames_ext(size, st, downloads, settings, None, inputs)
    }

    /// `frames`에 확장 UI까지
    pub(crate) fn frames_ext(
        size: egui::Vec2,
        st: &mut ChromeState,
        downloads: Option<&DownloadsView>,
        settings: Option<&crate::settings::SettingsView>,
        ext: Option<&crate::extbar::ExtBarView>,
        inputs: Vec<Vec<egui::Event>>,
    ) -> Vec<Shot> {
        frames_full(size, st, downloads, settings, ext, None, inputs)
    }

    /// `frames_ext`에 OS 엔진 탭(엔진 이름)까지
    pub(crate) fn frames_full(
        size: egui::Vec2,
        st: &mut ChromeState,
        downloads: Option<&DownloadsView>,
        settings: Option<&crate::settings::SettingsView>,
        ext: Option<&crate::extbar::ExtBarView>,
        os_engine: Option<&str>,
        inputs: Vec<Vec<egui::Event>>,
    ) -> Vec<Shot> {
        frames_tweak(size, st, downloads, settings, ext, os_engine, inputs, &|_| {})
    }

    /// `frames_full`에 Frame을 시험마다 고치는 함수까지
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frames_tweak(
        size: egui::Vec2,
        st: &mut ChromeState,
        downloads: Option<&DownloadsView>,
        settings: Option<&crate::settings::SettingsView>,
        ext: Option<&crate::extbar::ExtBarView>,
        os_engine: Option<&str>,
        inputs: Vec<Vec<egui::Event>>,
        tweak: &dyn Fn(&mut Frame<'_>),
    ) -> Vec<Shot> {
        let tabs = vec![tab("GitHub", "https://github.com/"), tab("", "https://ko.wikipedia.org/wiki/Rust")];
        frames_core(size, st, downloads, settings, ext, os_engine, &tabs, &[], inputs, tweak)
    }

    /// 탭 목록까지 정해서 그린다
    pub(crate) fn frames_tabs(
        size: egui::Vec2,
        st: &mut ChromeState,
        tabs: &[TabView],
        inputs: Vec<Vec<egui::Event>>,
        tweak: &dyn Fn(&mut Frame<'_>),
    ) -> Vec<Shot> {
        frames_stacks(size, st, tabs, &[], 0, inputs, tweak)
    }

    /// 탭 목록·쌓기·지금 탭까지 정해서 그린다
    pub(crate) fn frames_stacks(
        size: egui::Vec2,
        st: &mut ChromeState,
        tabs: &[TabView],
        stacks: &[StackView],
        active: usize,
        inputs: Vec<Vec<egui::Event>>,
        tweak: &dyn Fn(&mut Frame<'_>),
    ) -> Vec<Shot> {
        let t = |f: &mut Frame<'_>| {
            f.active = active;
            tweak(f)
        };
        frames_core(size, st, None, None, None, None, tabs, stacks, inputs, &t)
    }

    #[allow(clippy::too_many_arguments)]
    fn frames_core(
        size: egui::Vec2,
        st: &mut ChromeState,
        downloads: Option<&DownloadsView>,
        settings: Option<&crate::settings::SettingsView>,
        ext: Option<&crate::extbar::ExtBarView>,
        os_engine: Option<&str>,
        tabs: &[TabView],
        stacks: &[StackView],
        inputs: Vec<Vec<egui::Event>>,
        tweak: &dyn Fn(&mut Frame<'_>),
    ) -> Vec<Shot> {
        // 디자인 값은 전역이다: 그것을 바꾸는 시험과 겹치지 않게 (기본값으로 그린다)
        let _g = crate::tokens::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let ctx = egui::Context::default();
        let pal = Palette::default_dark();
        pal.apply(&ctx);
        let spaces = vec!["개인".to_string()];
        let f = Frame {
            tabs,
            stacks,
            active: 0,
            can_go_back: true,
            can_go_forward: false,
            loading: false,
            url: "https://github.com/",
            history: &[],
            spaces: &spaces,
            active_space: 0,
            theme: "ink",
            backdrop: None,
            window_wallpaper: false,
            see_through: false,
            desk: None,
            info: None,
            status: None,
            tiled: false,
            memory: None,
            archived: &[],
            site: None,
            save_login: None,
            fill_users: &[],
            passwords: &[],
            login_menu: None,
            ai: None,
            downloads,
            settings,
            ext,
            os_engine,
            os_capable: true,
            zapping: false,
            clean: None,
            reading: false,
            drag_search: true,
            drag_hint: None,
            danger: None,
            crashed: false,
            safe_browsing: true,
            speaking: false,
            translate: None,
            translated: false,
            layouts: &[],
            web_panels: &[],
            notes: None,
            page_menu: None,
        };
        let mut f = f;
        tweak(&mut f);
        let mut shots = Vec::new();
        for (n, events) in inputs.into_iter().enumerate() {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                time: Some(n as f64 * 0.1),
                events,
                ..Default::default()
            };
            let mut shot =
                Shot { content: Rect::NOTHING, actions: vec![], covers: vec![], texts: vec![], side_page: None };
            // 앱과 같게 뿌리 Ui에 바로 그린다 (egui_glow의 `run`이 `run_ui`를 부른다)
            let mut out = ctx.run_ui(input, |ui| {
                let d = draw(ui, &pal, st, &f, &mut |_, _, _| Painted {
                    active: TEST_ACTIVE.with(|a| a.get()),
                    ..Default::default()
                });
                shot.content = d.content;
                shot.covers = d.covers;
                shot.actions = d.actions;
                shot.side_page = d.side_page;
            });
            // 그리는 쪽(GPU)이 없으니 글꼴 텍스처 갱신은 버린다 (egui 0.37은 처리하지 않은 갱신을 버리면 멈춘다)
            out.textures_delta.clear();
            for s in &out.shapes {
                collect_text(&s.shape, s.clip_rect, &mut shot.texts);
            }
            shots.push(shot);
        }
        shots
    }

    thread_local! {
        /// 시험에서 앱이 돌려줄 "지금 페이지 자리" (타일 보기 흉내)
        pub(crate) static TEST_ACTIVE: std::cell::Cell<Option<Rect>> = const { std::cell::Cell::new(None) };
    }

    fn key(key: egui::Key, shift: bool) -> egui::Event {
        let modifiers = egui::Modifiers { shift, ..Default::default() };
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn tab_key_shows_a_focus_ring_on_a_button_and_a_click_hides_it() {
        let mut st = ChromeState::default();
        let click = |pressed| egui::Event::PointerButton {
            pos: pos2(640.0, 400.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let size = vec2(1280.0, 800.0);
        let _ = frames(size, &mut st, None, None, vec![vec![], vec![key(egui::Key::Tab, false)], vec![], vec![]]);
        let ring = st.ring.expect("Tab을 누르면 포커스 테두리");
        assert!(ring.width() < 400.0 && ring.height() < 120.0, "단추 크기의 테두리 (덮개가 아니다): {ring:?}");
        let tab = || vec![key(egui::Key::Tab, false)];
        let _ = frames(size, &mut st, None, None, vec![vec![], tab(), vec![], tab(), vec![], vec![]]);
        let next = st.ring.expect("다시 Tab이면 다음 단추");
        assert_ne!(next, ring, "다음 단추로 옮겨 간다");
        let _ = frames(size, &mut st, None, None, vec![vec![], tab(), vec![], vec![click(true), click(false)], vec![]]);
        assert!(st.ring.is_none(), "마우스를 누르면 테두리를 감춘다");
    }

    #[test]
    fn tile_view_cards_stay_inside_the_active_tile() {
        let mut st = ChromeState::default();
        let tile = Rect::from_min_size(pos2(700.0, 100.0), vec2(500.0, 600.0));
        TEST_ACTIVE.with(|a| a.set(Some(tile)));
        let shots =
            frames_tweak(vec2(1280.0, 800.0), &mut st, None, None, None, None, vec![vec![]], &|f| f.crashed = true);
        TEST_ACTIVE.with(|a| a.set(None));
        let s = &shots[0];
        assert!(s.texts.iter().any(|t| t.0.contains("다시 불러오기")), "멈춤 카드가 보인다");
        let card = s.covers.iter().find(|c| tile.contains_rect(**c)).copied();
        assert!(card.is_some(), "카드는 지금 타일 안에: {:?}", s.covers);
        assert!(!s.covers.iter().any(|c| c.contains(pos2(400.0, 400.0))), "옆 타일은 덮지 않는다: {:?}", s.covers);
    }

    /// `from`에서 눌러 `to`까지 여러 장에 걸쳐 끌고 뗀다. `esc`면 떼기 전에 Esc
    pub(crate) fn drag_events(from: egui::Pos2, to: egui::Pos2, esc: bool) -> Vec<Vec<egui::Event>> {
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut v = vec![vec![], vec![egui::Event::PointerMoved(from)], vec![button(from, true)]];
        for k in 1..=6 {
            v.push(vec![egui::Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))]);
        }
        if esc {
            v.push(vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }]);
        }
        v.push(vec![button(to, false)]);
        v.push(vec![]);
        v
    }

    /// 한 곳을 누르는 입력 (그 전에 한 장 그려 자리를 잡고, 움직이고, 누르고, 뗀다)
    pub(crate) fn click_at(p: egui::Pos2) -> Vec<Vec<egui::Event>> {
        let button = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        vec![vec![], vec![egui::Event::PointerMoved(p)], vec![button(true)], vec![button(false)], vec![]]
    }

    fn collect_text(s: &egui::Shape, clip: Rect, out: &mut Vec<(String, Rect, Rect)>) {
        match s {
            egui::Shape::Text(t) => {
                out.push((t.galley.text().to_string(), Rect::from_min_size(t.pos, t.galley.size()), clip))
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| collect_text(s, clip, out)),
            _ => {}
        }
    }

    #[test]
    fn chrome_layout_baseline() {
        let (content, texts) = draw_once(egui::vec2(1280.0, 800.0));
        // egui 0.34에서 잰 값 (egui를 올려도 같아야 한다)
        const CONTENT_MIN: (f32, f32) = (264.0, 8.0);
        const CONTENT_MAX: (f32, f32) = (1272.0, 792.0);
        assert_eq!(
            content,
            Rect::from_min_max(egui::pos2(CONTENT_MIN.0, CONTENT_MIN.1), egui::pos2(CONTENT_MAX.0, CONTENT_MAX.1)),
            "{content:?}"
        );
        assert_eq!(texts, ["github.com", "개인", "GitHub", "https://ko.wikipedia.org/wiki/Rust", "새 탭"]);
    }

    #[test]
    fn downloads_panel_draws_rows_and_stays_on_screen() {
        use crate::downloads::{DlStatus, DownloadView};
        let item = |i: usize| DownloadView {
            name: format!("파일{i}.zip"),
            status: if i == 0 { DlStatus::Running } else { DlStatus::Done },
            received: 10,
            total: Some(100),
            speed: 5,
            eta: Some(18),
            risky: false,
            file_exists: true,
        };
        let v = DownloadsView {
            items: (0..8).map(item).collect(),
            more: 4,
            progress: Some(0.1),
            running: 1,
            show_button: true,
            unseen: false,
            folder: "Downloads".into(),
        };
        let size = egui::vec2(1280.0, 800.0);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, size);
        for (layout, expanded) in [(TabLayout::Vertical, true), (TabLayout::Vertical, false), (TabLayout::Top, false)] {
            let mut st =
                ChromeState { layout, sidebar_expanded: expanded, downloads_panel: true, ..Default::default() };
            let (_, covers, texts) = draw_with(size, &mut st, Some(&v));
            assert!(st.downloads_panel, "{layout:?} {expanded}: 패널이 열린 채여야 한다");
            for want in ["다운로드", "파일0.zip", "파일7.zip", "외 4개", "폴더 열기", "끝난 항목 지우기"]
            {
                assert!(texts.iter().any(|t| t == want), "{layout:?} {expanded}: {want} 없음 {texts:?}");
            }
            let card = covers.iter().find(|c| c.height() > 300.0).copied().expect("패널 카드");
            assert!(screen.contains_rect(card), "{layout:?} {expanded}: {card:?}");
            // 버튼 근처에 붙는다 (화면 가운데에 덩그러니 뜨지 않는다)
            assert!(
                card.distance_to_pos(st.dl_anchor.center()) < 24.0,
                "{layout:?} {expanded}: {card:?} {:?}",
                st.dl_anchor
            );
        }
        // 없을 때: 빈 안내
        let empty = DownloadsView {
            items: vec![],
            more: 0,
            progress: None,
            running: 0,
            show_button: false,
            unseen: false,
            folder: String::new(),
        };
        let mut st = ChromeState { downloads_panel: true, sidebar_expanded: true, ..Default::default() };
        let (_, _, texts) = draw_with(size, &mut st, Some(&empty));
        assert!(texts.iter().any(|t| t == "받은 파일이 없습니다"), "{texts:?}");
    }

    #[test]
    fn labels_fall_back_sensibly() {
        assert_eq!(tab("러스트", "https://ko.wikipedia.org").label(), "러스트");
        assert_eq!(tab("", "https://example.com/").label(), "https://example.com/");
        assert_eq!(tab(" ", "about:blank").label(), "새 탭");
    }

    #[test]
    fn initials_come_from_host() {
        assert_eq!(tab("", "https://www.github.com/x").initial(), "G");
        assert_eq!(tab("위키", "").initial(), "위");
        assert_eq!(tab("", "about:blank").initial(), "새");
        // 크롬 엔진은 빈 페이지의 제목으로 "about:blank"를 보낸다
        assert_eq!(tab("about:blank", "about:blank").label(), "새 탭");
        assert_eq!(tab("about:blank", "about:blank").initial(), "새");
    }

    #[test]
    fn short_urls() {
        assert_eq!(short_url("https://www.servo.org/"), "servo.org");
        assert_eq!(short_url("file:///tmp/a.html"), "/tmp/a.html");
        assert_eq!(
            short_url("https://ko.wikipedia.org/wiki/%EB%9F%AC%EC%8A%A4%ED%8A%B8"),
            "ko.wikipedia.org/wiki/러스트"
        );
        assert_eq!(short_url("https://a.test/100%"), "a.test/100%");
    }

    fn three() -> Vec<TabView> {
        vec![tab("하나", "https://a.test/"), tab("둘", "https://b.test/"), tab("셋", "https://c.test/")]
    }

    fn acts(shots: &[Shot]) -> Vec<Action> {
        shots.iter().flat_map(|s| s.actions.iter().cloned()).collect()
    }

    #[test]
    fn drop_slot_finds_between_and_onto() {
        let rows: Vec<Rect> =
            (0..3).map(|i| Rect::from_min_size(pos2(10.0, 100.0 + i as f32 * 34.0), vec2(200.0, 32.0))).collect();
        assert_eq!(drop_slot(&rows, pos2(50.0, 102.0), true), DropAt::Between(0), "첫 행 위쪽");
        assert_eq!(drop_slot(&rows, pos2(50.0, 116.0), true), DropAt::Onto(0), "가운데");
        assert_eq!(drop_slot(&rows, pos2(50.0, 130.0), true), DropAt::Between(1), "아래쪽");
        assert_eq!(drop_slot(&rows, pos2(50.0, 133.0), true), DropAt::Between(1), "행 사이 틈");
        assert_eq!(drop_slot(&rows, pos2(50.0, 210.0), true), DropAt::Between(3), "마지막 행 바로 아래");
        assert_eq!(drop_slot(&rows, pos2(500.0, 116.0), true), DropAt::None, "목록 밖");
        assert_eq!(drop_slot(&rows, pos2(50.0, 400.0), true), DropAt::None, "멀리 아래");
        let cols: Vec<Rect> =
            (0..2).map(|i| Rect::from_min_size(pos2(100.0 + i as f32 * 104.0, 10.0), vec2(100.0, 32.0))).collect();
        assert_eq!(drop_slot(&cols, pos2(102.0, 20.0), false), DropAt::Between(0));
        assert_eq!(drop_slot(&cols, pos2(150.0, 20.0), false), DropAt::Onto(0));
        assert_eq!(drop_slot(&cols, pos2(300.0, 20.0), false), DropAt::Between(2));
    }

    fn row_centers(shot: &Shot, names: &[&str]) -> Vec<egui::Pos2> {
        names.iter().map(|n| shot.visible(n).unwrap_or_else(|| panic!("{n}")).center()).collect()
    }

    #[test]
    fn leaving_the_window_while_dragging_a_tab_cancels_the_drag() {
        let tabs = three();
        let mut st = ChromeState { layout: TabLayout::Vertical, sidebar_expanded: true, ..Default::default() };
        let first = frames_tabs(egui::vec2(1280.0, 800.0), &mut st, &tabs, vec![vec![]; 2], &|_| {});
        let c = row_centers(&first[1], &["하나", "둘", "셋"]);
        // 끌다가 창 밖으로 나가 (떼기는 창이 받지 못한다) 다시 들어와 움직인다
        let mut ev = drag_events(c[0], c[2] + vec2(0.0, 13.0), false);
        let release = ev.len() - 2;
        ev[release] = vec![egui::Event::PointerGone];
        ev.push(vec![egui::Event::PointerMoved(c[1])]);
        ev.push(vec![]);
        let shots = frames_tabs(egui::vec2(1280.0, 800.0), &mut st, &tabs, ev, &|_| {});
        let a = acts(&shots);
        assert!(st.drag.is_none(), "끌기가 남아 있다");
        assert!(!a.iter().any(|x| matches!(x, Action::MoveTab { .. })), "{a:?}");
    }

    #[test]
    fn dragging_a_tab_moves_it() {
        let tabs = three();
        for (layout, expanded) in [(TabLayout::Vertical, true), (TabLayout::Top, false)] {
            let mut st = ChromeState { layout, sidebar_expanded: expanded, ..Default::default() };
            let first = frames_tabs(egui::vec2(1280.0, 800.0), &mut st, &tabs, vec![vec![]; 2], &|_| {});
            let c = row_centers(&first[1], &["하나", "둘", "셋"]);
            // 세로: "셋" 행의 아래쪽 25%, 상단: 마지막 탭 오른쪽 (둘 다 맨 끝으로)
            let end = if layout == TabLayout::Vertical { c[2] + vec2(0.0, 13.0) } else { c[2] + vec2(250.0, 0.0) };
            let shots = frames_tabs(egui::vec2(1280.0, 800.0), &mut st, &tabs, drag_events(c[0], end, false), &|_| {});
            let a = acts(&shots);
            assert!(a.contains(&Action::MoveTab { from: 0, to: 2 }), "{layout:?}: {a:?}");
            assert!(!a.iter().any(|x| matches!(x, Action::Activate(_))), "끌기는 고르기가 아니다: {a:?}");
        }
    }

    #[test]
    fn small_moves_click_and_esc_cancels() {
        let tabs = three();
        let mut st = ChromeState { sidebar_expanded: true, ..Default::default() };
        let first = frames_tabs(egui::vec2(1280.0, 800.0), &mut st, &tabs, vec![vec![]; 2], &|_| {});
        let c = row_centers(&first[1], &["하나", "둘", "셋"]);
        let shots = frames_tabs(
            egui::vec2(1280.0, 800.0),
            &mut st,
            &tabs,
            drag_events(c[1], c[1] + vec2(2.0, 1.0), false),
            &|_| {},
        );
        let a = acts(&shots);
        assert!(a.contains(&Action::Activate(1)), "{a:?}");
        assert!(!a.iter().any(|x| matches!(x, Action::MoveTab { .. })));
        let shots = frames_tabs(
            egui::vec2(1280.0, 800.0),
            &mut st,
            &tabs,
            drag_events(c[0], c[2] + vec2(0.0, 13.0), true),
            &|_| {},
        );
        let a = acts(&shots);
        assert!(!a.iter().any(|x| matches!(x, Action::MoveTab { .. } | Action::Activate(_))), "{a:?}");
        assert!(st.drag.is_none(), "Esc 뒤에는 끄는 중이 아니다");
    }

    #[test]
    fn dragging_a_tab_onto_the_page_splits() {
        use crate::command::Side;
        let tabs = three();
        for (layout, expanded) in [(TabLayout::Vertical, true), (TabLayout::Top, false)] {
            for (frac, side, label) in [(0.75, Side::Right, "오른쪽에 나란히"), (0.25, Side::Left, "왼쪽에 나란히")]
            {
                let mut st = ChromeState { layout, sidebar_expanded: expanded, ..Default::default() };
                let first = frames_tabs(egui::vec2(1280.0, 800.0), &mut st, &tabs, vec![vec![]; 2], &|_| {});
                let c = row_centers(&first[1], &["하나", "둘", "셋"]);
                let page = first[1].content;
                let to = pos2(page.min.x + page.width() * frac, page.center().y);
                let shots =
                    frames_tabs(egui::vec2(1280.0, 800.0), &mut st, &tabs, drag_events(c[1], to, false), &|_| {});
                let a = acts(&shots);
                assert!(a.contains(&Action::Command(Command::DropOnPage { tab: 1, side })), "{layout:?}: {a:?}");
                assert!(!a.iter().any(|x| matches!(x, Action::MoveTab { .. } | Action::Activate(_))), "{a:?}");
                // 놓기 직전: 덮개 글이 보이고, 페이지는 마우스를 받지 않는다
                let held = &shots[shots.len() - 3];
                assert!(held.visible(label).is_some(), "{layout:?} {label}");
                assert!(held.covers.iter().any(|r| r.contains_rect(page)), "{:?}", held.covers);
                assert!(st.drag.is_none());
            }
        }
    }

    #[test]
    fn dragging_the_active_tab_onto_its_page_does_nothing() {
        let tabs = three();
        let mut st = ChromeState { sidebar_expanded: true, ..Default::default() };
        let first = frames_tabs(egui::vec2(1280.0, 800.0), &mut st, &tabs, vec![vec![]; 2], &|_| {});
        let c = row_centers(&first[1], &["하나", "둘", "셋"]);
        let page = first[1].content;
        let to = pos2(page.min.x + page.width() * 0.75, page.center().y);
        let shots = frames_tabs(egui::vec2(1280.0, 800.0), &mut st, &tabs, drag_events(c[0], to, false), &|_| {});
        let a = acts(&shots);
        assert!(!a.iter().any(|x| matches!(x, Action::Command(Command::DropOnPage { .. }))), "{a:?}");
        assert!(shots[shots.len() - 3].visible("오른쪽에 나란히").is_none());
        // Esc로 그치면 아무것도 없다
        let shots = frames_tabs(egui::vec2(1280.0, 800.0), &mut st, &tabs, drag_events(c[1], to, true), &|_| {});
        assert!(acts(&shots).is_empty(), "{:?}", acts(&shots));
    }

    #[test]
    fn side_panel_narrows_page_and_switches() {
        use crate::side::{SidePane, WebPanelView};
        let tabs = three();
        let size = egui::vec2(1280.0, 800.0);
        let mut st = ChromeState { sidebar_expanded: true, ..Default::default() };
        let closed = frames_tabs(size, &mut st, &tabs, vec![vec![]; 2], &|_| {})[1].content;
        st.ai.open = true;
        st.ai.pane = SidePane::Notes;
        // 그리기 틀의 Frame 수명에 맞춘다 (시험용이라 새어도 된다)
        let webs: &'static [WebPanelView] =
            Box::leak(Box::new([WebPanelView { title: "날씨".into(), url: "https://w.test/".into() }]));
        let shots = frames_tabs(size, &mut st, &tabs, vec![vec![]; 2], &|f| f.web_panels = webs);
        let open = shots[1].content;
        assert!((closed.width() - open.width() - crate::ai::PANEL_W).abs() < 20.0, "{closed:?} {open:?}");
        let panel = Rect::from_min_max(pos2(open.max.x + 4.0, open.min.y), pos2(closed.max.x, closed.max.y));
        assert!(shots[1].covers.iter().any(|c| c.contains_rect(panel.shrink(4.0))), "{:?}", shots[1].covers);
        // 칩: AI·메모·웹·+·닫기 (AI 없이도 메모 칸은 열린다)
        let panel = shots[1].covers.iter().copied().find(|c| c.min.x >= open.max.x).unwrap();
        let c = crate::side::chips(panel, 1);
        for (r, want) in [
            (c.ai.center(), Command::ShowSide(SidePane::Ai)),
            (c.web[0].center(), Command::ShowSide(SidePane::Web(0))),
            (c.plus.unwrap().center(), Command::PinWebPanel),
            (c.close.center(), Command::CloseSide),
        ] {
            let a = acts(&frames_tabs(size, &mut st, &tabs, click_at(r), &|f| f.web_panels = webs));
            assert!(a.contains(&Action::Command(want.clone())), "{want:?}: {a:?}");
        }
    }

    #[test]
    fn notes_pane_adds_filters_and_deletes() {
        use crate::notes::{NoteView, NotesView};
        use crate::side::SidePane;
        let tabs = three();
        let size = egui::vec2(1280.0, 800.0);
        let view: &'static NotesView = Box::leak(Box::new(NotesView {
            notes: vec![NoteView {
                id: 7,
                text: "첫 메모".into(),
                source: "하나".into(),
                has_url: true,
                when: "방금".into(),
            }],
            only_page: false,
            page_count: 1,
            page_ok: true,
        }));
        let mut st = ChromeState { sidebar_expanded: true, ..Default::default() };
        st.ai.open = true;
        st.ai.pane = SidePane::Notes;
        let tw = |f: &mut Frame<'_>| f.notes = Some(view);
        let shot = frames_tabs(size, &mut st, &tabs, vec![vec![]; 2], &tw).pop().unwrap();
        assert!(shot.visible("첫 메모").is_some());
        let hint = shot.visible("메모 쓰기 · Ctrl+Enter로 더하기").expect("쓰는 칸");
        let ctrl_enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        // 빈 글은 더하지 않는다
        let mut ev = click_at(hint.center());
        ev.push(vec![ctrl_enter.clone()]);
        let a = acts(&frames_tabs(size, &mut st, &tabs, ev, &tw));
        assert!(!a.iter().any(|x| matches!(x, Action::Command(Command::AddNote(_)))), "{a:?}");
        let mut ev = click_at(hint.center());
        ev.push(vec![egui::Event::Text("새 메모".into())]);
        ev.push(vec![ctrl_enter]);
        ev.push(vec![]);
        let a = acts(&frames_tabs(size, &mut st, &tabs, ev, &tw));
        assert!(a.contains(&Action::Command(Command::AddNote("새 메모".into()))), "{a:?}");
        let only = shot.visible("이 페이지만 (1)").expect("스위치 글");
        let a = acts(&frames_tabs(size, &mut st, &tabs, click_at(only.center()), &tw));
        assert!(a.contains(&Action::Command(Command::NotesOnlyPage(true))), "{a:?}");
        let del = shot.visible("지우기").expect("지우기");
        let a = acts(&frames_tabs(size, &mut st, &tabs, click_at(del.center()), &tw));
        assert!(a.contains(&Action::Command(Command::DeleteNote(7))), "{a:?}");
        let open = shot.visible("열기").expect("열기");
        let a = acts(&frames_tabs(size, &mut st, &tabs, click_at(open.center()), &tw));
        assert!(a.contains(&Action::Command(Command::OpenNoteSource(7))), "{a:?}");
    }

    #[test]
    fn drag_hint_follows_the_pointer() {
        let tabs = three();
        let size = egui::vec2(1280.0, 800.0);
        let mut st = ChromeState { sidebar_expanded: true, ..Default::default() };
        let tw = |f: &mut Frame<'_>| f.drag_hint = Some(("검색: 이브", pos2(600.0, 400.0)));
        let shots = frames_tabs(size, &mut st, &tabs, vec![vec![]; 2], &tw);
        let r = shots[1].visible("검색: 이브").expect("끄는 동안 칩이 보인다");
        assert!(r.min.x > 600.0 && r.min.y > 400.0, "마우스 오른쪽 아래: {r:?}");
        let shots = frames_tabs(size, &mut st, &tabs, vec![vec![]; 2], &|_| {});
        assert!(shots[1].visible("검색: 이브").is_none());
    }

    #[test]
    fn web_pane_reserves_page_and_tools() {
        use crate::side::{SidePane, WebPanelView};
        let tabs = three();
        let size = egui::vec2(1280.0, 800.0);
        let webs: &'static [WebPanelView] =
            Box::leak(Box::new([WebPanelView { title: "날씨".into(), url: "https://w.test/".into() }]));
        let mut st = ChromeState { sidebar_expanded: true, ..Default::default() };
        st.ai.open = true;
        st.ai.pane = SidePane::Web(0);
        let tw = |f: &mut Frame<'_>| f.web_panels = webs;
        let mut d = None;
        let shots = frames_tabs(size, &mut st, &tabs, vec![vec![]; 2], &tw);
        let shot = &shots[1];
        // 페이지 자리: 본 페이지와 겹치지 않고, 그 자리는 덮개가 아니다 (페이지로 마우스가 간다)
        let (r, _) = shot.side_page.expect("웹 패널 자리");
        assert!(!r.intersects(shot.content), "{r:?} {:?}", shot.content);
        assert!(r.width() > 300.0 && r.height() > 500.0, "{r:?}");
        assert!(!shot.covers.iter().any(|c| c.contains(r.center())), "{:?}", shot.covers);
        // 도구 줄: 뒤로·새로 고침·탭으로 열기
        for (label, want) in
            [("뒤로", Command::SideBack), ("새로 고침", Command::SideReload), ("탭으로 열기", Command::SideToTab)]
        {
            let b = shot.visible(label).unwrap_or_else(|| panic!("{label}"));
            let a = acts(&frames_tabs(size, &mut st, &tabs, click_at(b.center()), &tw));
            assert!(a.contains(&Action::Command(want.clone())), "{label}: {a:?}");
            d = Some(b);
        }
        assert!(d.is_some_and(|b| b.max.y <= r.min.y), "도구 줄은 페이지 위");
        // 메모 칸이면 자리가 없다
        st.ai.pane = SidePane::Notes;
        assert!(frames_tabs(size, &mut st, &tabs, vec![vec![]; 2], &tw)[1].side_page.is_none());
    }

    fn stacked() -> (Vec<TabView>, Vec<StackView>) {
        let mut t = vec![
            tab("하나", "https://a.test/"),
            tab("둘", "https://b.test/"),
            tab("셋", "https://c.test/"),
            tab("넷", "https://d.test/"),
        ];
        t[1].stack = Some(7);
        t[2].stack = Some(7);
        (t, vec![StackView { id: 7, name: "읽을 거리".into(), collapsed: true }])
    }

    #[test]
    fn tab_rows_fold_stacks_but_show_the_active_tab() {
        let (t, mut s) = stacked();
        let head = Row::Stack { id: 7, count: 2, first: 1 };
        assert_eq!(tab_rows(&t, &s, 0), [Row::Tab { i: 0, indent: false }, head, Row::Tab { i: 3, indent: false }]);
        let open = vec![
            Row::Tab { i: 0, indent: false },
            head,
            Row::Tab { i: 1, indent: true },
            Row::Tab { i: 2, indent: true },
            Row::Tab { i: 3, indent: false },
        ];
        assert_eq!(tab_rows(&t, &s, 2), open, "지금 탭이 든 쌓기는 접혀 있어도 펼친다");
        s[0].collapsed = false;
        assert_eq!(tab_rows(&t, &s, 0), open);
        assert_eq!(tab_rows(&t, &[], 0).len(), 4, "쌓기 정보가 없으면 그냥 탭");
    }

    #[test]
    fn sidebar_stack_header_toggles_and_drop_onto_stacks() {
        let (t, s) = stacked();
        let mut st = ChromeState { sidebar_expanded: true, ..Default::default() };
        let first = frames_stacks(egui::vec2(1280.0, 800.0), &mut st, &t, &s, 0, vec![vec![]; 2], &|_| {});
        let head = first[1].visible("읽을 거리").expect("쌓기 줄");
        assert!(first[1].visible("2").is_some(), "구성 수");
        assert!(first[1].visible("둘").is_none(), "접힌 쌓기의 탭은 숨는다");
        let shots = frames_stacks(egui::vec2(1280.0, 800.0), &mut st, &t, &s, 0, click_at(head.center()), &|_| {});
        assert!(acts(&shots).contains(&Action::Command(Command::ToggleStack(7))));
        // "하나"를 "넷" 가운데에 놓으면 쌓기
        let a = first[1].visible("하나").expect("하나").center();
        let d = first[1].visible("넷").expect("넷").center();
        let shots = frames_stacks(egui::vec2(1280.0, 800.0), &mut st, &t, &s, 0, drag_events(a, d, false), &|_| {});
        let got = acts(&shots);
        assert!(got.contains(&Action::Command(Command::StackTabs { from: 0, onto: 3 })), "{got:?}");
    }

    #[test]
    fn top_strip_shows_one_chip_per_stack() {
        let (t, s) = stacked();
        let mut st = ChromeState { layout: TabLayout::Top, ..Default::default() };
        let shots = frames_stacks(egui::vec2(1280.0, 800.0), &mut st, &t, &s, 0, vec![vec![]; 2], &|_| {});
        let last = &shots[1];
        assert!(last.visible("둘").is_some(), "쌓기의 첫 탭");
        assert!(last.visible("셋").is_none(), "나머지는 칩 안에");
        assert!(last.visible("2").is_some(), "수 배지");
        let shots = frames_stacks(egui::vec2(1280.0, 800.0), &mut st, &t, &s, 2, vec![vec![]; 2], &|_| {});
        assert!(shots[1].visible("셋").is_some() && shots[1].visible("둘").is_none(), "지금 탭이 쌓기 칩에 보인다");
    }
}
