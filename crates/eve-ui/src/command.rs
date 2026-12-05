//! 커맨드 팔레트 (`docs/design.md` 4.4): 주소·검색, 열린 탭, 기록, 공간, 명령을 한 입력창에서.
//!
//! - 키보드: ↑↓로 고르고 Enter로 실행, Esc로 닫기
//! - 마우스: 행에 올리면 강조, 누르면 실행. 바깥을 누르면 닫힌다
//! - 한글 초성으로도 찾는다 ("ㅅㄹ" → "새로고침")

use egui::{Align2, Color32, CornerRadius, Id, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::chrome::{Action, Frame, TabLayout};
use crate::icons::{self, Icon};
use crate::tokens::{lerp, motion, radius};
use crate::wallpaper;

/// 페이지의 어느 쪽 (끌어서 분할)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// 앱이 처리할 명령
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    CloseTab,
    SetLayout(TabLayout),
    ToggleSidebar,
    /// 창 버튼(닫기·최소화·최대화)을 왼쪽 ↔ 오른쪽
    ToggleControlsSide,
    ToggleFocus,
    ToggleGlass,
    /// 기본 테마 이름 (지금 공간에 적용)
    Theme(String),
    /// 그림 파일을 배경으로 (지금 공간에 적용)
    WallpaperFile(String),
    NewSpace,
    SwitchSpace(usize),
    RenameSpace(String),
    CloseSpace,
    /// 즐겨찾기에 추가 (None이면 지금 페이지)
    AddFavorite(Option<String>),
    EditDashboard,
    /// 지금 탭 옆에 이 탭을 타일로
    TileWith(usize),
    /// `from` 탭을 `onto` 탭과 쌓는다 (`onto`가 쌓기면 그 쌓기에 더한다)
    StackTabs {
        from: usize,
        onto: usize,
    },
    /// 탭을 페이지 위에 끌어 놓았다: 지금 탭(타일이면 지금 칸)의 `side` 쪽에 나란히
    DropOnPage {
        tab: usize,
        side: Side,
    },
    /// 지금 타일 배치를 이 이름으로 저장 (같은 이름이면 덮어쓴다)
    SaveLayout(String),
    /// 저장한 배치 열기 (공간의 배치 번호)
    OpenLayout(usize),
    /// 저장한 배치 지우기
    DeleteLayout(usize),
    /// 탭을 쌓기에서 뺀다
    Unstack(usize),
    /// 쌓기를 접고 편다
    ToggleStack(u32),
    /// 쌓기 이름 바꾸기
    RenameStack(u32, String),
    Untile,
    /// 이 주소를 미리보기(Peek)로
    Peek(String),
    /// 이 탭을 재운다 (웹뷰를 내리고 주소·썸네일만 남김)
    SleepTab(usize),
    /// 지금 보는 탭을 빼고 모두 재운다
    SleepUnused,
    /// 안 본 지 이만큼(분) 지나면 재운다. 0이면 끔
    SetSleepAfter(u32),
    ToggleMemory,
    ToggleMemoryPanel,
    /// 팔레트에 보관함 목록을 띄운다
    ShowArchive,
    /// 보관함의 탭을 다시 연다
    RestoreArchived(usize),
    ClearArchive,
    /// 광고 차단 전체 켬/끔
    ToggleShield,
    /// 지금 사이트에서 광고 차단 켬/끔
    ToggleShieldSite,
    ToggleSiteDark,
    ToggleSiteUnlock,
    SetSiteCss(String),
    ToggleSitePanel,
    /// 페이지에서 눌러 숨길 요소 고르기 시작 / 끝
    ZapStart,
    ZapEnd,
    /// 이 사이트에서 숨긴 요소를 모두 다시 보이기
    UnhideAll,
    /// 이 사이트의 글꼴 ("original"·"sans"·"serif"·"mono")
    SetSiteFont(String),
    /// 이 사이트의 색 돌리기 (0이면 원래 색)
    SetSiteHue(u16),
    /// AI에게 이 사이트를 깔끔하게 (숨길 요소를 골라 미리 보기) / 미리 본 것을 저장 / 되돌리기·멈추기·닫기
    AiCleanSite,
    AiCleanApply,
    AiCleanUndo,
    /// 읽기 모드 켜기/끄기 (F9)
    ToggleReader,
    /// AI로 이 페이지 요약 (읽기 모드 맨 위에)
    AiSummarize,
    /// 소리 내어 읽기 시작 / 멈추기
    ReadAloud,
    ReadAloudStop,
    /// AI로 지금 페이지의 보이는 글을 번역한다
    TranslatePage,
    /// 페이지 번역을 원래대로
    TranslateRestore,
    /// AI로 고른 글을 번역한다 (카드에 보인다)
    TranslateSelection,
    /// 번역 카드의 글을 복사
    TranslateCopy,
    /// 번역 카드를 닫는다 (번역 중이면 멈춘다)
    TranslateClose,
    /// 제안한 로그인을 저장 / 안 함
    SaveLogin,
    DismissLogin,
    /// 저장된 로그인 중 i번째로 채우기 (지금 사이트 기준)
    FillLogin(usize),
    /// 팔레트에 비밀번호 목록
    ShowPasswords,
    /// 보관함 전체 i번째 비밀번호를 클립보드로 / 지우기
    CopyPassword(usize),
    DeletePassword(usize),
    /// 웹 페이지 다크 모드 (모든 사이트) 켬/끔
    ToggleWebDark,
    /// 새 비밀번호 칸에 만들어 둔 강력한 비밀번호를 넣는다
    UseGeneratedPassword,
    /// 이 사이트에서는 비밀번호 저장을 묻지 않는다
    NeverSaveSite,
    /// 배경 그림을 창 전체에도 깔기 / 새 탭에만
    ToggleWindowWallpaper,
    /// 글자를 고르면 검색 칩 켜고 끄기 (설정)
    TogglePickChip,
    /// 끌어서 검색 켜고 끄기 (글·링크를 끌어 놓으면 새 탭에서 검색·열기)
    ToggleDragSearch,
    /// 멈춘 탭의 페이지를 새로 연다
    ReloadCrashed,
    /// 위험한 사이트 경고: 안전한 곳으로 돌아가기 / 위험을 알고 계속 / 경고 켜고 끄기
    DangerBack,
    DangerProceed,
    ToggleSafeBrowsing,
    /// 업데이트: 지금 확인 / 설치 / 바뀐 점 보기 / 나중에 / 이 버전 건너뛰기 / 자동 확인 켬·끔
    UpdateCheckNow,
    UpdateInstall,
    UpdateNotes,
    UpdateSkip,
    /// 알림 카드 닫기
    InfoClose,
    ToggleUpdateCheck,
    /// Eve 정보 (버전·라이선스)
    ShowAbout,
    /// 이 주소를 새 탭으로
    OpenUrl(String),
    /// 지금 탭을 OS 엔진(Edge·Safari)으로 / 크롬 엔진으로 되돌리기 / 기본 브라우저로 열기 (저작권 보호 영상)
    OpenInOsEngine,
    BackToChrome,
    OpenInDefaultBrowser,
    /// AI 패널 열기/닫기
    ToggleAiPanel,
    /// 옆 패널에서 이것을 본다 (이미 보고 있으면 닫는다)
    ShowSide(crate::side::SidePane),
    CloseSide,
    /// 지금 페이지를 옆 패널에 고정
    PinWebPanel,
    /// 웹 패널 n번을 옆 패널에서 뺀다
    UnpinWebPanel(usize),
    /// 웹 패널: 뒤로 / 새로 고침 / 지금 주소를 탭으로 열기
    SideBack,
    SideReload,
    SideToTab,
    /// 메모를 더한다 (지금 페이지 주소·제목을 붙인다)
    AddNote(String),
    /// 메모 글을 고친다 (빈 글이면 지운다)
    EditNote(u64, String),
    DeleteNote(u64),
    /// 메모를 남긴 페이지를 새 탭으로
    OpenNoteSource(u64),
    /// 메모 칸에 지금 페이지 메모만 보이기
    NotesOnlyPage(bool),
    /// 다운로드 패널 열기/닫기
    ToggleDownloads,
    /// 다운로드 목록 i번째에 할 일
    Download(usize, crate::downloads::DlOp),
    /// 끝난 다운로드를 목록에서 지운다 (파일은 남는다)
    ClearDownloads,
    OpenDownloadFolder,
    /// AI에게 묻는다 (패널을 열고 보낸다)
    AiAsk(String),
    /// 받는 중인 답을 멈춘다
    AiStop,
    /// 확인이 필요한 동작에 대한 답
    AiConfirm(AiChoice),
    /// 동작 종류의 권한 (act: "payment" 등, policy: "allow"/"ask"/"block")
    AiSetPerm {
        act: String,
        policy: String,
    },
    /// AI를 쓰지 않을 사이트 더하기/빼기
    AiBlockSite(String),
    AiUnblockSite(String),
    /// 카드 번호·주민번호 가리기 켬/끔
    AiToggleMask,
    /// AI 권한 설정을 연다
    AiShowPermissions,
    /// 대화를 비운다
    AiNewChat,
    /// AI 설정 저장
    AiSetup(AiSetup),
    /// 말로 설명한 확장을 만든다
    AiMakeExtension(String),
    /// 검토한 확장을 설치 (사용자가 고친 JS·CSS·브라우저 코드)
    ExtInstall {
        js: String,
        css: String,
        background: String,
    },
    /// 확장 패널 열기·닫기 (팔레트 "확장 패널")
    ToggleExtPanel,
    /// 확장 버튼 패널에서 이 확장을 열었다 (`button` 사건)
    ExtButton(String),
    /// 확장 패널의 조작 (버튼·항목은 value 없음, 토글은 "true"/"false", 입력은 글)
    ExtUi {
        ext: String,
        id: String,
        value: Option<String>,
    },
    /// 확장이 팔레트에 더한 명령
    ExtCommand {
        ext: String,
        id: String,
    },
    /// 만든 확장을 버린다 / 다시 만든다
    ExtDiscard,
    ExtRetry,
    ExtToggle(usize),
    ExtDelete(usize),
    /// 패널의 확장 탭을 연다
    ShowExtensions,
    /// 설정 창을 연다 (None이면 지난번 항목)
    OpenSettings(Option<crate::settings::SettingsPage>),
    CloseSettings,
    /// 디자인 값 (모서리·글자·움직임·유리·흐림·불투명도·가장자리 빛)
    SetStyle(crate::tokens::Style),
    /// 지금 공간의 밝기 (자동/어둡게/밝게)
    SetMode(eve_theme::ModeChoice),
    /// 지금 공간의 강조색 색상각 (None이면 테마 색)
    SetAccent(Option<f32>),
    /// "내 색" 테마의 색상각
    SetHue(f32),
    /// 지금 공간의 테마를 다운로드 폴더에 `.evetheme`로
    ThemeExport,
    /// 이 `.evetheme` 파일을 지금 공간에
    ThemeImport(String),
    /// 말로 설명한 테마를 AI가 만든다 (미리보기)
    AiTheme(String),
    AiThemeApply,
    AiThemeUndo,
    /// 모양을 기본값으로 (디자인 값과 지금 공간의 밝기·강조색)
    ResetLook,
    /// 메뉴(오른쪽 클릭·더 보기)가 시키는 일
    Menu(crate::menu::MenuOp),
    /// 검색·명령 팔레트를 연다 (더 보기 메뉴)
    OpenPalette,
}

/// 확인 카드에서 고른 것
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiChoice {
    Deny,
    /// 이번 한 번만
    Once,
    /// 이 대화 동안 같은 종류는 묻지 않는다 (민감한 종류는 해당 없음)
    Session,
}

/// AI 설정 (키는 비어 있으면 바꾸지 않는다)
#[derive(Clone, PartialEq)]
pub struct AiSetup {
    /// "claude" / "openai"
    pub kind: String,
    pub model: String,
    pub base_url: String,
    pub effort: String,
    pub key: String,
}

// 키가 로그에 찍히지 않게
impl std::fmt::Debug for AiSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiSetup")
            .field("kind", &self.kind)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("effort", &self.effort)
            .field("key", &if self.key.is_empty() { "" } else { "***" })
            .finish()
    }
}

/// 팔레트에 보일 기록 한 줄
#[derive(Clone, Debug)]
pub struct HistoryView {
    pub title: String,
    pub url: String,
}

#[derive(Default)]
pub(crate) struct PaletteState {
    pub open: bool,
    pub text: String,
    pub focus_pending: bool,
    pub select_all: bool,
    pub sel: usize,
    last_text: String,
}

impl PaletteState {
    pub fn open_with(&mut self, text: &str, select_all: bool) {
        self.open = true;
        self.text = text.to_string();
        self.focus_pending = true;
        self.select_all = select_all;
        self.sel = 0;
        self.last_text = self.text.clone();
    }
}

enum Run {
    Act(Action),
    /// 입력창 내용을 바꾸고 팔레트는 열어 둔다 (예: "이름 " 을 채워 새 이름을 받기)
    Prefill(&'static str),
}

struct Item {
    section: &'static str,
    title: String,
    detail: String,
    hint: String,
    icon: Option<Icon>,
    run: Run,
    score: i32,
}

/// 단축키 표시: macOS는 ⌘
pub(crate) fn key(s: &str) -> String {
    if cfg!(target_os = "macos") { s.replace("Ctrl+", "⌘") } else { s.to_string() }
}

const CHOSUNG: [char; 19] =
    ['ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ'];

/// 한글 음절은 초성으로, 나머지는 그대로
fn chosung(s: &str) -> String {
    s.chars()
        .map(|c| {
            let u = c as u32;
            if (0xAC00..=0xD7A3).contains(&u) { CHOSUNG[((u - 0xAC00) / 588) as usize] } else { c }
        })
        .collect()
}

/// 검색어가 글에 얼마나 맞는지. 안 맞으면 None.
/// 1) 그대로 포함 (앞일수록 높게) 2) 초성 포함 3) 글자가 차례로 나옴
pub fn score(query: &str, text: &str) -> Option<i32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let t = text.to_lowercase();
    if let Some(pos) = t.find(&q) {
        let at_word = pos == 0 || t[..pos].ends_with([' ', '/', '.', '-', ':']);
        return Some(1000 - pos.min(500) as i32 + if at_word { 200 } else { 0 });
    }
    if q.chars().all(|c| CHOSUNG.contains(&c) || c == ' ') && chosung(&t).contains(&q) {
        return Some(600);
    }
    let mut it = t.chars().enumerate();
    let mut last = 0usize;
    let mut gaps = 0usize;
    for qc in q.chars().filter(|c| *c != ' ') {
        let (i, _) = it.by_ref().find(|(_, c)| *c == qc)?;
        gaps += i.saturating_sub(last + 1);
        last = i;
    }
    Some(300 - gaps.min(250) as i32)
}

fn looks_like_address(q: &str) -> bool {
    !q.contains(' ') && (q.contains("://") || q.starts_with("localhost") || q.contains('.') && !q.ends_with('.'))
}

fn is_image_path(q: &str) -> bool {
    let l = q.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp"].iter().any(|e| l.ends_with(e))
}

fn is_theme_path(q: &str) -> bool {
    q.to_lowercase().ends_with(".evetheme")
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches(|c| c == '"' || c == '\'').to_string()
}

fn build(f: &Frame, layout: TabLayout, sidebar: bool, focus: bool, glass: bool, q: &str) -> Vec<Item> {
    let q = q.trim();
    let mut items = Vec::new();
    let push = |items: &mut Vec<Item>, section, title: String, detail: String, hint: String, icon, run| {
        items.push(Item { section, title, detail, hint, icon, run, score: 0 });
    };

    // 특별한 입력: "배경 <파일>", "이름 <새 이름>"
    if let Some(rest) = q.strip_prefix("배경 ").or_else(|| q.strip_prefix("bg ")) {
        let path = unquote(rest);
        if !path.is_empty() {
            push(
                &mut items,
                "",
                format!("이 그림을 배경으로: {path}"),
                String::new(),
                "Enter".into(),
                Some(Icon::Theme),
                Run::Act(Action::Command(Command::WallpaperFile(path))),
            );
            return items;
        }
    }
    if let Some(rest) = q.strip_prefix("이름 ").or_else(|| q.strip_prefix("name ")) {
        let name = rest.trim().to_string();
        if !name.is_empty() {
            push(
                &mut items,
                "",
                format!("이 공간 이름을 '{name}'(으)로 바꾸기"),
                String::new(),
                "Enter".into(),
                Some(Icon::Spaces),
                Run::Act(Action::Command(Command::RenameSpace(name))),
            );
            return items;
        }
    }
    if let Some(rest) = q.strip_prefix("즐겨찾기 ").or_else(|| q.strip_prefix("fav ")) {
        let url = rest.trim().to_string();
        if !url.is_empty() {
            push(
                &mut items,
                "",
                format!("즐겨찾기에 추가: {url}"),
                String::new(),
                "Enter".into(),
                Some(Icon::Plus),
                Run::Act(Action::Command(Command::AddFavorite(Some(url)))),
            );
            return items;
        }
    }
    if let Some(rest) = q.strip_prefix("배치 저장 ").or_else(|| q.strip_prefix("save layout ")) {
        let name: String = rest.trim().chars().take(60).collect();
        if f.tiled && !name.is_empty() {
            push(
                &mut items,
                "",
                format!("이 배치를 «{name}»(으)로 저장"),
                String::new(),
                "Enter".into(),
                Some(Icon::Split),
                Run::Act(Action::Command(Command::SaveLayout(name))),
            );
        }
        return items;
    }
    if let Some(rest) = q.strip_prefix("쌓기 이름 ").or_else(|| q.strip_prefix("stack name ")) {
        let name: String = rest.trim().chars().take(40).collect();
        if let (Some(id), false) = (f.tabs.get(f.active).and_then(|t| t.stack), name.is_empty()) {
            push(
                &mut items,
                "",
                format!("쌓기 이름을 «{name}»(으)로"),
                String::new(),
                String::new(),
                Some(Icon::Folder),
                Run::Act(Action::Command(Command::RenameStack(id, name))),
            );
        }
        return items;
    }
    if let Some(rest) = q.strip_prefix("쌓기 ").or_else(|| q.strip_prefix("stack ")) {
        for (i, t) in f.tabs.iter().enumerate() {
            if i != f.active && score(rest, t.label()).or_else(|| score(rest, &t.url)).is_some() {
                push(
                    &mut items,
                    "",
                    format!("이 탭과 쌓기: {}", t.label()),
                    crate::chrome::short_url(&t.url),
                    String::new(),
                    Some(Icon::Folder),
                    Run::Act(Action::Command(Command::StackTabs { from: f.active, onto: i })),
                );
            }
        }
        return items;
    }
    if let Some(rest) = q.strip_prefix("타일 ").or_else(|| q.strip_prefix("tile ")) {
        for (i, t) in f.tabs.iter().enumerate() {
            if i != f.active && score(rest, t.label()).or_else(|| score(rest, &t.url)).is_some() {
                push(
                    &mut items,
                    "",
                    format!("옆에 타일로: {}", t.label()),
                    crate::chrome::short_url(&t.url),
                    String::new(),
                    Some(Icon::Split),
                    Run::Act(Action::Command(Command::TileWith(i))),
                );
            }
        }
        return items;
    }
    let delete = q.strip_prefix("비밀번호 지우기").or_else(|| q.strip_prefix("password delete"));
    if let Some(rest) = delete.or_else(|| q.strip_prefix("비밀번호")).or_else(|| q.strip_prefix("password")) {
        let rest = rest.trim();
        for (i, (origin, user)) in f.passwords.iter().enumerate() {
            let host = origin.split("://").nth(1).unwrap_or(origin);
            if rest.is_empty() || score(rest, host).or_else(|| score(rest, user)).is_some() {
                let (hint, cmd) = if delete.is_some() {
                    ("지우기", Command::DeletePassword(i))
                } else {
                    ("Enter: 비밀번호 복사", Command::CopyPassword(i))
                };
                push(
                    &mut items,
                    "",
                    user.clone(),
                    host.to_string(),
                    hint.into(),
                    Some(Icon::Key),
                    Run::Act(Action::Command(cmd)),
                );
            }
        }
        if items.is_empty() {
            push(
                &mut items,
                "",
                "저장된 비밀번호가 없습니다".into(),
                "로그인하면 저장할지 물어봅니다".into(),
                String::new(),
                Some(Icon::Key),
                Run::Act(Action::AddressClosed),
            );
        } else if delete.is_none() && rest.is_empty() {
            push(
                &mut items,
                "",
                "비밀번호 지우기…".into(),
                String::new(),
                String::new(),
                Some(Icon::Close),
                Run::Prefill("비밀번호 지우기 "),
            );
        }
        return items;
    }
    if let Some(rest) = q.strip_prefix("보관함").or_else(|| q.strip_prefix("archive")) {
        let rest = rest.trim();
        for (i, h) in f.archived.iter().enumerate().rev() {
            if rest.is_empty() || score(rest, &h.title).or_else(|| score(rest, &h.url)).is_some() {
                push(
                    &mut items,
                    "",
                    if h.title.is_empty() { crate::chrome::short_url(&h.url) } else { h.title.clone() },
                    crate::chrome::short_url(&h.url),
                    "다시 열기".into(),
                    Some(Icon::Plus),
                    Run::Act(Action::Command(Command::RestoreArchived(i))),
                );
            }
        }
        if !f.archived.is_empty() && rest.is_empty() {
            push(
                &mut items,
                "",
                "보관함 비우기".into(),
                format!("{}개", f.archived.len()),
                String::new(),
                Some(Icon::Close),
                Run::Act(Action::Command(Command::ClearArchive)),
            );
        }
        if !items.is_empty() || rest.is_empty() {
            return items;
        }
    }
    if let Some(rest) = q.strip_prefix("확장 만들기").or_else(|| q.strip_prefix("ext ")) {
        let what = rest.trim().to_string();
        push(
            &mut items,
            "",
            if what.is_empty() {
                "만들고 싶은 기능을 적어 주세요".into()
            } else {
                format!("확장 만들기: {what}")
            },
            "예: 유튜브에서 쇼츠 숨기기".into(),
            "Enter".into(),
            Some(Icon::Puzzle),
            if what.is_empty() {
                Run::Act(Action::Command(Command::ShowExtensions))
            } else {
                Run::Act(Action::Command(Command::AiMakeExtension(what)))
            },
        );
        return items;
    }
    if let Some(rest) = q.strip_prefix("ai ").or_else(|| q.strip_prefix("AI ")).or_else(|| q.strip_prefix("에이아이 "))
    {
        let what = rest.trim().to_string();
        if !what.is_empty() {
            push(
                &mut items,
                "",
                format!("AI에게 묻기: {what}"),
                String::new(),
                "Enter".into(),
                Some(Icon::Sparkle),
                Run::Act(Action::Command(Command::AiAsk(what))),
            );
            return items;
        }
    }
    if let Some(rest) = q.strip_prefix("미리보기 ").or_else(|| q.strip_prefix("peek ")) {
        let url = rest.trim().to_string();
        if !url.is_empty() {
            push(
                &mut items,
                "",
                format!("미리보기로 열기: {url}"),
                String::new(),
                "Enter".into(),
                Some(Icon::Search),
                Run::Act(Action::Command(Command::Peek(url))),
            );
            return items;
        }
    }
    // "테마 <파일>" 또는 `.evetheme` 경로만: 테마 가져오기 ("테마 새벽" 같은 이름 찾기는 그대로)
    let theme_file =
        q.strip_prefix("테마 ").or_else(|| q.strip_prefix("theme ")).map(unquote).filter(|p| is_theme_path(p));
    if let Some(path) = theme_file.or_else(|| Some(unquote(q)).filter(|p| is_theme_path(p))) {
        push(
            &mut items,
            "",
            format!("이 테마를 지금 공간에: {path}"),
            String::new(),
            "Enter".into(),
            Some(Icon::Theme),
            Run::Act(Action::Command(Command::ThemeImport(path))),
        );
        return items;
    }
    if !q.is_empty() && is_image_path(q) {
        let path = unquote(q);
        push(
            &mut items,
            "",
            format!("이 그림을 배경으로: {path}"),
            String::new(),
            String::new(),
            Some(Icon::Theme),
            Run::Act(Action::Command(Command::WallpaperFile(path))),
        );
    }
    if !q.is_empty() {
        let (title, icon) = if looks_like_address(q) {
            (format!("{q} 열기"), Icon::Forward)
        } else {
            (format!("'{q}' 검색"), Icon::Search)
        };
        push(&mut items, "", title, String::new(), "Enter".into(), Some(icon), Run::Act(Action::Navigate(q.into())));
    }

    let scored = |items: &mut Vec<Item>, mut it: Item, texts: &[&str], cap_section: &'static str| {
        let s = texts.iter().filter_map(|t| score(q, t)).max();
        if let Some(s) = s {
            it.score = s;
            it.section = cap_section;
            items.push(it);
        }
    };

    for (i, t) in f.tabs.iter().enumerate() {
        if q.is_empty() && i == f.active {
            continue;
        }
        let it = Item {
            section: "탭",
            title: t.label().to_string(),
            detail: if t.url == "about:blank" { String::new() } else { crate::chrome::short_url(&t.url) },
            hint: if i == f.active { "지금 탭".into() } else { String::new() },
            icon: None,
            run: Run::Act(Action::Activate(i)),
            score: 0,
        };
        scored(&mut items, it, &[t.label(), &t.url], "탭");
    }
    for h in f.history.iter() {
        if f.tabs.iter().any(|t| t.url == h.url) {
            continue;
        }
        let it = Item {
            section: "기록",
            title: if h.title.is_empty() { crate::chrome::short_url(&h.url) } else { h.title.clone() },
            detail: crate::chrome::short_url(&h.url),
            hint: String::new(),
            icon: None,
            run: Run::Act(Action::Navigate(h.url.clone())),
            score: 0,
        };
        scored(&mut items, it, &[&h.title, &h.url], "기록");
    }
    if !q.is_empty() {
        for (i, h) in f.archived.iter().enumerate().rev() {
            let it = Item {
                section: "보관함",
                title: if h.title.is_empty() { crate::chrome::short_url(&h.url) } else { h.title.clone() },
                detail: crate::chrome::short_url(&h.url),
                hint: String::new(),
                icon: None,
                run: Run::Act(Action::Command(Command::RestoreArchived(i))),
                score: 0,
            };
            scored(&mut items, it, &[&h.title, &h.url], "보관함");
        }
    }
    for (i, s) in f.spaces.iter().enumerate() {
        if i == f.active_space {
            continue;
        }
        let it = Item {
            section: "공간",
            title: format!("{s} 공간으로"),
            detail: String::new(),
            hint: String::new(),
            icon: Some(Icon::Spaces),
            run: Run::Act(Action::Command(Command::SwitchSpace(i))),
            score: 0,
        };
        scored(&mut items, it, &[s, "공간 space"], "공간");
    }

    let c = |title: &str, words: &str, hint: &str, icon: Icon, run: Run| Item {
        section: "명령",
        title: title.to_string(),
        detail: words.to_string(),
        hint: key(hint),
        icon: Some(icon),
        run,
        score: 0,
    };
    let cmd = |x: Command| Run::Act(Action::Command(x));
    let mut cmds = vec![
        c("새 탭", "new tab", "Ctrl+T", Icon::Plus, Run::Act(Action::NewTab)),
        c("탭 닫기", "close tab", "Ctrl+W", Icon::Close, cmd(Command::CloseTab)),
        if layout == TabLayout::Vertical {
            c("상단 탭으로 바꾸기", "top tabs layout", "", Icon::LayoutTop, cmd(Command::SetLayout(TabLayout::Top)))
        } else {
            c(
                "세로 탭으로 바꾸기",
                "vertical tabs layout",
                "",
                Icon::LayoutSide,
                cmd(Command::SetLayout(TabLayout::Vertical)),
            )
        },
        c(
            if sidebar { "사이드바 접기" } else { "사이드바 펼치기" },
            "sidebar",
            "Ctrl+\\",
            if sidebar { Icon::Collapse } else { Icon::Expand },
            cmd(Command::ToggleSidebar),
        ),
        c(
            if focus { "집중 모드 끄기" } else { "집중 모드 켜기" },
            "focus zen",
            "Ctrl+Shift+F",
            Icon::Focus,
            cmd(Command::ToggleFocus),
        ),
        c(
            if glass { "유리 효과 끄기" } else { "유리 효과 켜기" },
            "glass blur 반투명 투명 창 유리 바탕화면 비침 acrylic vibrancy",
            "",
            Icon::Theme,
            cmd(Command::ToggleGlass),
        ),
        c(
            if f.window_wallpaper {
                "창 배경 그림 끄기 (새 탭에만)"
            } else {
                "창 배경에도 그림 쓰기"
            },
            "wallpaper background 배경 그림 창",
            "",
            Icon::Theme,
            cmd(Command::ToggleWindowWallpaper),
        ),
        c(
            "창 버튼 위치 바꾸기 (왼쪽 ↔ 오른쪽)",
            "window buttons controls close minimize 닫기 최소화 최대화 창 버튼 위치",
            "",
            Icon::LayoutSide,
            cmd(Command::ToggleControlsSide),
        ),
        c("새 공간 만들기", "new space 공간", "", Icon::Spaces, cmd(Command::NewSpace)),
        c("공간 이름 바꾸기", "rename space 공간", "", Icon::Spaces, Run::Prefill("이름 ")),
        c("배경 그림 파일 열기", "wallpaper image 이미지 사진", "", Icon::Theme, Run::Prefill("배경 ")),
        c(
            "이 페이지를 즐겨찾기에 추가",
            "bookmark favorite 북마크",
            "Ctrl+D",
            Icon::Plus,
            cmd(Command::AddFavorite(None)),
        ),
        c("대시보드 편집", "dashboard widget 위젯 새 탭", "", Icon::Edit, cmd(Command::EditDashboard)),
        c("다른 탭과 나란히 보기 (타일)", "tile split 분할 나란히", "", Icon::Split, Run::Prefill("타일 ")),
        c("다른 탭과 쌓기", "stack group 쌓기 묶기 그룹", "", Icon::Folder, Run::Prefill("쌓기 ")),
        c("링크 미리보기 (Peek)", "peek preview 미리보기", "Shift+클릭", Icon::Search, Run::Prefill("미리보기 ")),
        c("안 쓰는 탭 모두 재우기", "sleep memory 메모리 절약", "", Icon::Collapse, cmd(Command::SleepUnused)),
        c(
            "다운로드",
            "downloads 다운로드 받은 파일",
            crate::downloads::shortcut_label(),
            Icon::Download,
            cmd(Command::ToggleDownloads),
        ),
        c("다운로드 폴더 열기", "downloads folder 다운로드 폴더", "", Icon::Folder, cmd(Command::OpenDownloadFolder)),
        c("메모리 창 열기", "memory 메모리 사용량", "", Icon::Focus, cmd(Command::ToggleMemoryPanel)),
        c(
            if f.memory.is_some() { "메모리 표시 끄기" } else { "메모리 표시 켜기" },
            "memory 메모리 표시",
            "",
            Icon::Focus,
            cmd(Command::ToggleMemory),
        ),
        c("보관함 보기", "archive 보관함 오래된 탭", "", Icon::Spaces, Run::Prefill("보관함 ")),
        c(
            if f.site.as_ref().is_some_and(|s| s.shield_enabled) {
                "광고 차단 끄기"
            } else {
                "광고 차단 켜기"
            },
            "adblock shield 광고 추적",
            "",
            Icon::Shield,
            cmd(Command::ToggleShield),
        ),
        c(
            "사이트 설정 (광고 차단·다크 모드·복사 막기)",
            "site settings dark 다크 사이트",
            "",
            Icon::Shield,
            cmd(Command::ToggleSitePanel),
        ),
        c("비밀번호 보기", "password 비밀번호 로그인", "", Icon::Key, Run::Prefill("비밀번호 ")),
        c(
            if f.site.as_ref().is_some_and(|s| s.web_dark) {
                "웹 페이지 다크 모드 끄기"
            } else {
                "웹 페이지 다크 모드 켜기"
            },
            "dark mode 다크 어둡게 밤 night",
            "Ctrl+Shift+D",
            Icon::Moon,
            cmd(Command::ToggleWebDark),
        ),
    ];
    cmds.push(c(
        "AI 도우미",
        "ai assistant chat 인공지능 질문 에이전트",
        "Ctrl+J",
        Icon::Sparkle,
        cmd(Command::ToggleAiPanel),
    ));
    cmds.push(c(
        "옆 패널: 메모",
        "side panel notes memo 옆 패널 메모 사이드바",
        "Ctrl+Shift+M",
        Icon::Note,
        cmd(Command::ShowSide(crate::side::SidePane::Notes)),
    ));
    cmds.push(c(
        "옆 패널: AI",
        "side panel ai 옆 패널 사이드바",
        "Ctrl+J",
        Icon::Sparkle,
        cmd(Command::ShowSide(crate::side::SidePane::Ai)),
    ));
    for (i, w) in f.web_panels.iter().enumerate() {
        let name = crate::side::label(w);
        cmds.push(c(
            &format!("옆 패널: {name}"),
            "side panel web 옆 패널 웹 패널 사이드바",
            "",
            Icon::Expand,
            cmd(Command::ShowSide(crate::side::SidePane::Web(i))),
        ));
        cmds.push(c(
            &format!("옆 패널에서 빼기: {name}"),
            "unpin side panel 옆 패널 빼기",
            "",
            Icon::Close,
            cmd(Command::UnpinWebPanel(i)),
        ));
    }
    if (f.url.starts_with("https://") || f.url.starts_with("http://"))
        && f.web_panels.len() < crate::side::MAX_WEB_PANELS
    {
        cmds.push(c(
            "이 사이트를 옆 패널에",
            "pin side panel web 옆 패널 고정 사이드바",
            "",
            Icon::Plus,
            cmd(Command::PinWebPanel),
        ));
    }
    cmds.push(c("AI에게 묻기…", "ai ask 질문 요약", "", Icon::Sparkle, Run::Prefill("ai ")));
    cmds.push(c(
        "확장 만들기…",
        "extension make create 확장 기능 스크립트",
        "",
        Icon::Puzzle,
        Run::Prefill("확장 만들기 "),
    ));
    cmds.push(c("확장 관리", "extensions manage 확장 목록", "", Icon::Puzzle, cmd(Command::ShowExtensions)));
    if f.ext.is_some_and(|e| !e.entries.is_empty()) {
        cmds.push(c("확장 패널", "extensions panel 확장 버튼 패널", "", Icon::Puzzle, cmd(Command::ToggleExtPanel)));
    }
    for (ext, id, title) in f.ext.map(|e| e.commands.as_slice()).unwrap_or(&[]) {
        cmds.push(c(
            title,
            "extension command 확장 명령",
            "",
            Icon::Puzzle,
            cmd(Command::ExtCommand { ext: ext.clone(), id: id.clone() }),
        ));
    }
    cmds.push(c("업데이트 확인", "update 업데이트 새 버전", "", Icon::Reload, cmd(Command::UpdateCheckNow)));
    cmds.push(c("Eve 정보", "about version license 버전 라이선스 정보", "", Icon::Sparkle, cmd(Command::ShowAbout)));
    cmds.push(c(
        "설정",
        "settings preferences options 설정 환경설정 옵션",
        "Ctrl+,",
        Icon::Gear,
        cmd(Command::OpenSettings(None)),
    ));
    cmds.push(c(
        "꾸미기",
        "customize appearance theme look 꾸미기 테마 모양 색 강조색 모서리 글자 크기",
        "",
        Icon::Theme,
        cmd(Command::OpenSettings(Some(crate::settings::SettingsPage::Look))),
    ));
    cmds.push(c(
        "테마 내보내기",
        "theme export share 테마 내보내기 파일 공유 evetheme",
        "",
        Icon::Download,
        cmd(Command::ThemeExport),
    ));
    cmds.push(c(
        "AI 권한 설정",
        "ai permission 권한 결제 비밀번호 개인정보 허용 막기",
        "",
        Icon::Shield,
        cmd(Command::AiShowPermissions),
    ));
    if f.site.as_ref().is_some_and(|s| !s.host.is_empty()) {
        let s = f.site.as_ref().expect("위에서 확인");
        cmds.push(c(
            if s.dark { "이 사이트만 밝게 보기" } else { "이 사이트만 어둡게 보기" },
            "dark mode 다크 어둡게",
            "",
            Icon::Theme,
            cmd(Command::ToggleSiteDark),
        ));
        cmds.push(c(
            if s.unlock { "복사·선택 막기 다시 두기" } else { "복사·선택 막기 풀기" },
            "unlock copy right click 우클릭 복사",
            "",
            Icon::Shield,
            cmd(Command::ToggleSiteUnlock),
        ));
        if f.zapping {
            cmds.push(c(
                "요소 숨기기 끝내기",
                "zap hide element stop 요소 숨기기 끝내기 고르기",
                "",
                Icon::Close,
                cmd(Command::ZapEnd),
            ));
        } else {
            cmds.push(c(
                "요소 숨기기 (눌러서 고르기)",
                "zap hide element block 요소 숨기기 지우기 가리기 고르기",
                "",
                Icon::Edit,
                cmd(Command::ZapStart),
            ));
        }
        cmds.push(c(
            "AI로 이 사이트 깔끔하게",
            "ai clean declutter boost 깔끔하게 정리 광고 팝업 숨기기",
            "",
            Icon::Sparkle,
            cmd(Command::AiCleanSite),
        ));
        if s.hidden > 0 {
            cmds.push(c(
                "숨긴 요소 모두 다시 보이기",
                "unhide show all 숨긴 요소 다시 보이기 되돌리기",
                "",
                Icon::Reload,
                cmd(Command::UnhideAll),
            ));
        }
        for (key, label) in crate::site::FONTS {
            if s.font != key {
                cmds.push(c(
                    &format!("이 사이트 글꼴: {label}"),
                    "font typeface 글꼴 서체 고딕 명조 고정폭 원래",
                    "",
                    Icon::Edit,
                    cmd(Command::SetSiteFont(key.to_string())),
                ));
            }
        }
        let hues = crate::site::HUES;
        let next = hues.iter().position(|h| *h == s.hue).map_or(hues[1], |i| hues[(i + 1) % hues.len()].max(hues[1]));
        cmds.push(c(
            "이 사이트 색 바꾸기",
            "color hue tint 색 바꾸기 색상 돌리기",
            "",
            Icon::Theme,
            cmd(Command::SetSiteHue(next)),
        ));
        if s.hue != 0 {
            cmds.push(c(
                "이 사이트 색 원래대로",
                "color hue reset 색 원래대로 되돌리기",
                "",
                Icon::Theme,
                cmd(Command::SetSiteHue(0)),
            ));
        }
    }
    if f.danger.is_some() {
        cmds.push(c(
            "위험 경고 무시하고 열기",
            "danger warning proceed 위험 경고 무시 계속 열기",
            "",
            Icon::Shield,
            cmd(Command::DangerProceed),
        ));
    }
    cmds.push(c(
        if f.safe_browsing { "위험한 사이트 경고 끄기" } else { "위험한 사이트 경고 켜기" },
        "safe browsing phishing malware 위험한 사이트 경고 피싱 악성",
        "",
        Icon::Shield,
        cmd(Command::ToggleSafeBrowsing),
    ));
    cmds.push(c(
        if f.drag_search { "끌어서 검색 끄기" } else { "끌어서 검색 켜기" },
        "drag search 끌어서 검색 드래그 끌어 놓기 링크 새 탭",
        "",
        Icon::Search,
        cmd(Command::ToggleDragSearch),
    ));
    if f.url.starts_with("http") && f.os_engine.is_none() {
        cmds.push(c(
            if f.reading { "읽기 모드 닫기" } else { "읽기 모드" },
            "reader reading mode 읽기 모드 본문 깔끔하게 보기",
            "F9",
            Icon::Note,
            cmd(Command::ToggleReader),
        ));
        cmds.push(c(
            "AI로 이 페이지 요약",
            "ai summary summarize 요약 정리 핵심 읽기",
            "",
            Icon::Sparkle,
            cmd(Command::AiSummarize),
        ));
        if !f.speaking {
            cmds.push(c(
                "소리 내어 읽기",
                "read aloud speak tts 소리 내어 읽기 음성 듣기",
                "",
                Icon::Speaker,
                cmd(Command::ReadAloud),
            ));
        }
    }
    if f.url.starts_with("http") && f.os_engine.is_none() {
        cmds.push(c(
            "AI로 이 페이지 번역",
            "translate page ai 번역 페이지 한국어 영어 옮기기",
            "",
            Icon::Sparkle,
            cmd(Command::TranslatePage),
        ));
        cmds.push(c(
            "AI로 고른 글 번역",
            "translate selection ai 번역 고른 글 선택 옮기기",
            "",
            Icon::Sparkle,
            cmd(Command::TranslateSelection),
        ));
    }
    if f.translated {
        cmds.push(c(
            "번역 원래대로",
            "translate restore original 번역 원래대로 원문 되돌리기",
            "",
            Icon::Sparkle,
            cmd(Command::TranslateRestore),
        ));
    }
    if f.speaking {
        cmds.push(c(
            "소리 내어 읽기 멈추기",
            "stop speaking tts 소리 내어 읽기 멈추기 그만",
            "",
            Icon::Muted,
            cmd(Command::ReadAloudStop),
        ));
    }
    if f.url.starts_with("http") {
        if f.os_engine.is_some() {
            cmds.push(c(
                "크롬 엔진으로 되돌리기",
                "chrome engine back 크롬 엔진 되돌리기",
                "",
                Icon::Back,
                cmd(Command::BackToChrome),
            ));
        } else if f.os_capable {
            cmds.push(c(
                "OS 엔진으로 열기 (DRM 영상)",
                "os engine drm edge safari netflix 넷플릭스 저작권 영상 엔진",
                "",
                Icon::Play,
                cmd(Command::OpenInOsEngine),
            ));
        }
        cmds.push(c(
            "기본 브라우저로 열기",
            "default browser external edge safari 기본 브라우저 바깥",
            "",
            Icon::Expand,
            cmd(Command::OpenInDefaultBrowser),
        ));
    }
    if f.tabs.get(f.active).is_some_and(|t| t.stack.is_some()) {
        cmds.push(c("쌓기에서 빼기", "unstack 쌓기에서 빼기 풀기", "", Icon::Folder, cmd(Command::Unstack(f.active))));
        cmds.push(c("쌓기 이름 바꾸기", "rename stack 쌓기 이름", "", Icon::Folder, Run::Prefill("쌓기 이름 ")));
    }
    if f.tiled {
        cmds.push(c("타일 해제", "untile split 분할", "", Icon::Split, cmd(Command::Untile)));
        cmds.push(c("배치 저장", "save layout split 배치 저장 분할", "", Icon::Split, Run::Prefill("배치 저장 ")));
    }
    for (i, n) in f.layouts.iter().enumerate() {
        cmds.push(c(
            &format!("배치: {n}"),
            "layout open split 배치 열기 분할",
            "",
            Icon::Split,
            cmd(Command::OpenLayout(i)),
        ));
    }
    for (i, n) in f.layouts.iter().enumerate() {
        cmds.push(c(
            &format!("배치 지우기: {n}"),
            "delete layout 배치 지우기",
            "",
            Icon::Close,
            cmd(Command::DeleteLayout(i)),
        ));
    }
    if f.spaces.len() > 1 {
        cmds.push(c("이 공간 닫기", "close space 공간", "", Icon::Close, cmd(Command::CloseSpace)));
    }
    for (id, name) in wallpaper::BUILTIN {
        if id != f.theme {
            cmds.push(c(
                &format!("테마: {name}"),
                &format!("theme 테마 {id}"),
                "",
                Icon::Theme,
                cmd(Command::Theme(id.into())),
            ));
        }
    }
    for mut it in cmds {
        let words = std::mem::take(&mut it.detail);
        let title = it.title.clone();
        scored(&mut items, it, &[&title, &words], "명령");
    }

    // 칸마다 점수 순, 칸 순서: (이동) 탭 · 기록 · 공간 · 명령
    let order = |s: &str| match s {
        "" => 0,
        "탭" => 1,
        "기록" => 2,
        "보관함" => 3,
        "공간" => 4,
        _ => 5,
    };
    items.sort_by(|a, b| order(a.section).cmp(&order(b.section)).then(b.score.cmp(&a.score)));
    let caps = if q.is_empty() { [9, 5, 3, 0, 3, 5] } else { [9, 4, 4, 3, 3, 6] };
    let mut count = [0usize; 6];
    items.retain(|i| {
        let k = order(i.section);
        count[k] += 1;
        count[k] <= caps[k]
    });
    // 입력이 탭·공간·명령 이름의 앞부분과 맞으면 그것을 맨 위로 (Enter 한 번에 실행). 검색은 두 번째 줄로
    if !q.is_empty()
        && !looks_like_address(q)
        && !is_image_path(q)
        && let Some(best) = (0..items.len())
            .filter(|&i| !items[i].section.is_empty() && items[i].score >= 1100)
            .max_by_key(|&i| (items[i].score, std::cmp::Reverse(i)))
    {
        let it = items.remove(best);
        items.insert(0, it);
    }
    items.truncate(12);
    items
}

const ROW: f32 = 36.0;
const HEAD: f32 = 26.0;
const INPUT: f32 = 52.0;

/// 팔레트를 그린다. 덮은 영역(배경 어둡게 깐 화면 전체)을 돌려준다.
pub(crate) fn draw(ui: &mut Ui, lk: &Look, st: &mut crate::chrome::ChromeState, f: &Frame, out: &mut Vec<Action>) {
    let screen = lk.screen;
    let (layout, sidebar, focus, glass) = (st.layout, st.sidebar_expanded, st.focus, st.glass);
    let dock = st.dock;
    let ps = &mut st.palette;
    if ps.text != ps.last_text {
        ps.sel = 0;
        ps.last_text = ps.text.clone();
    }
    let items = build(f, layout, sidebar, focus, glass, &ps.text);

    // 방향키는 입력칸보다 먼저 가져간다 (입력칸의 커서가 움직이지 않게)
    let (down, up) = ui
        .input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::ArrowUp)));
    if !items.is_empty() {
        if down {
            ps.sel = (ps.sel + 1) % items.len();
        }
        if up {
            ps.sel = (ps.sel + items.len() - 1) % items.len();
        }
        ps.sel = ps.sel.min(items.len() - 1);
    }

    let scrim = ui.interact(screen, Id::unique("eve-pal-scrim"), Sense::click());
    if dock.is_none() {
        ui.painter().rect_filled(screen, 0.0_f32, Color32::from_black_alpha(90));
    }

    let w = match dock {
        // 새 탭: 검색칸 폭에 맞춘다
        Some(d) => d.width().max(420.0).min(screen.width() - 32.0) + 16.0,
        None => (screen.width() - 48.0).min(640.0),
    };
    let mut list_h = 0.0;
    let mut prev = None;
    for it in &items {
        if prev != Some(it.section) && !it.section.is_empty() {
            list_h += HEAD;
        }
        prev = Some(it.section);
        list_h += ROW;
    }
    let pad = if items.is_empty() { 0.0 } else { 8.0 };
    let max_h = screen.height() * 0.72;
    let card_h = (INPUT + list_h + pad * 2.0).min(max_h);
    let card = match dock {
        // 입력줄이 검색칸 바로 위에 오게. 아래 자리가 모자라면 위로 올린다
        Some(d) => {
            let top = (d.center().y - INPUT / 2.0).min(screen.max.y - 8.0 - card_h).max(screen.min.y + 8.0);
            let left = (d.min.x - 8.0).min(screen.max.x - 8.0 - w).max(screen.min.x + 8.0);
            Rect::from_min_size(pos2(left, top), vec2(w, card_h))
        }
        None => Rect::from_min_size(
            pos2(screen.center().x - w / 2.0, screen.min.y + screen.height() * 0.2),
            vec2(w, card_h),
        ),
    };
    let p = ui.painter().clone();
    lk.card(&p, card, radius::float(), Depth::Float);
    icons::paint(&p, Rect::from_min_size(card.min + vec2(18.0, 16.0), vec2(20.0, 20.0)), Icon::Search, lk.text_faint);

    // 입력칸
    let edit_rect = Rect::from_min_max(card.min + vec2(48.0, 10.0), pos2(card.max.x - 16.0, card.min.y + INPUT - 10.0));
    let edit_id = Id::unique("eve-pal-edit");
    let mut child = ui
        .new_child(egui::UiBuilder::new().max_rect(edit_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let resp = child.add(
        egui::TextEdit::singleline(&mut ps.text)
            .id(edit_id)
            .frame(egui::Frame::NONE)
            .font(crate::tokens::font(15.0))
            .text_color(lk.text)
            .hint_text("검색어, 주소, 탭, 명령")
            .desired_width(edit_rect.width()),
    );
    if ps.focus_pending {
        resp.request_focus();
        if let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), edit_id) {
            let n = ps.text.chars().count();
            let from = if ps.select_all { 0 } else { n };
            let range = egui::text::CCursorRange::two(egui::text::CCursor::new(from), egui::text::CCursor::new(n));
            state.cursor.set_char_range(Some(range));
            state.store(ui.ctx(), edit_id);
        }
        ps.focus_pending = false;
    }

    // 결과
    if !items.is_empty() {
        p.line_segment(
            [pos2(card.min.x + 1.0, card.min.y + INPUT), pos2(card.max.x - 1.0, card.min.y + INPUT)],
            egui::Stroke::new(1.0_f32, lk.edge),
        );
    }
    let list_clip = Rect::from_min_max(pos2(card.min.x, card.min.y + INPUT), card.max - vec2(0.0, pad));
    let mut y = card.min.y + INPUT + pad;
    let mut prev = None;
    let mut clicked = None;
    let pointer_moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
    for (i, it) in items.iter().enumerate() {
        if prev != Some(it.section) && !it.section.is_empty() {
            if y + HEAD <= list_clip.max.y {
                p.text(
                    pos2(card.min.x + 20.0, y + HEAD / 2.0 + 2.0),
                    Align2::LEFT_CENTER,
                    it.section,
                    crate::tokens::font(11.0),
                    lk.text_faint,
                );
            }
            y += HEAD;
        }
        prev = Some(it.section);
        let row = Rect::from_min_size(pos2(card.min.x + 8.0, y), vec2(w - 16.0, ROW));
        y += ROW;
        if row.max.y > list_clip.max.y + 0.5 {
            break;
        }
        let r = ui.interact(row, Id::unique(("eve-pal-row", i)), Sense::click());
        if r.hovered() && pointer_moved {
            ps.sel = i;
        }
        let on = ps.sel == i;
        let t = ui.ctx().animate_bool_with_time(Id::unique(("eve-pal-row-h", i)), on, motion::color());
        p.rect_filled(row, CornerRadius::same(radius::control()), lerp(Color32::TRANSPARENT, lk.selected, t));
        let mut tx = row.min.x + 12.0;
        if let Some(icon) = it.icon {
            icons::paint(
                &p,
                Rect::from_min_size(pos2(tx, row.center().y - 8.0), vec2(16.0, 16.0)),
                icon,
                if on { lk.text } else { lk.text_dim },
            );
        } else {
            p.circle_filled(pos2(tx + 8.0, row.center().y), 3.5, lk.accent.gamma_multiply(if on { 1.0 } else { 0.6 }));
        }
        tx += 28.0;
        let right = if it.hint.is_empty() {
            row.max.x - 12.0
        } else {
            let g = p.layout_no_wrap(it.hint.clone(), crate::tokens::font(11.0), lk.text_faint);
            let hw = g.size().x;
            p.galley(pos2(row.max.x - 12.0 - hw, row.center().y - g.size().y / 2.0), g, lk.text_faint);
            row.max.x - 24.0 - hw
        };
        let title_font = crate::tokens::font(13.0);
        let tg = p.layout_no_wrap(it.title.clone(), title_font, if on { lk.text } else { lk.text_dim });
        let title_w = tg.size().x.min((right - tx) * if it.detail.is_empty() { 1.0 } else { 0.62 });
        let clip = Rect::from_min_max(pos2(tx, row.min.y), pos2(tx + title_w, row.max.y));
        p.with_clip_rect(clip).galley(pos2(tx, row.center().y - tg.size().y / 2.0), tg, lk.text);
        if !it.detail.is_empty() {
            let dx = tx + title_w + 10.0;
            let clip = Rect::from_min_max(pos2(dx, row.min.y), pos2(right, row.max.y));
            p.with_clip_rect(clip).text(
                pos2(dx, row.center().y),
                Align2::LEFT_CENTER,
                &it.detail,
                crate::tokens::font(12.0),
                lk.text_faint,
            );
        }
        if r.clicked() {
            clicked = Some(i);
        }
    }

    let enter = ui.input(|i| i.key_pressed(Key::Enter));
    let esc = ui.input(|i| i.key_pressed(Key::Escape));
    let run = clicked.or(if enter { Some(ps.sel) } else { None });
    if let Some(i) = run
        && let Some(it) = items.into_iter().nth(i)
    {
        match it.run {
            Run::Prefill(s) => ps.open_with(s, false),
            Run::Act(a) => {
                ps.open = false;
                out.push(a);
                out.push(Action::AddressClosed);
            }
        }
    } else if esc || (scrim.clicked() && !ui.rect_contains_pointer(card)) {
        ps.open = false;
        out.push(Action::AddressClosed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::{Lamp, TabView};

    #[test]
    fn scoring() {
        assert!(score("git", "GitHub").unwrap() > score("git", "legit").unwrap());
        assert_eq!(score("ㅅㄹ", "새로고침"), Some(600));
        assert!(score("ghb", "github").is_some());
        assert_eq!(score("xyz", "github"), None);
        assert_eq!(score("", "무엇이든"), Some(0));
        assert!(score("상단", "상단 탭으로 바꾸기").is_some());
    }

    #[test]
    fn chosung_of_mixed_text() {
        assert_eq!(chosung("새 탭 abc"), "ㅅ ㅌ abc");
    }

    fn frame<'a>(tabs: &'a [TabView], hist: &'a [HistoryView], spaces: &'a [String]) -> Frame<'a> {
        Frame {
            tabs,
            stacks: &[],
            active: 0,
            can_go_back: false,
            can_go_forward: false,
            loading: false,
            url: "",
            history: hist,
            spaces,
            active_space: 0,
            theme: "ink",
            backdrop: None,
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
            downloads: None,
            settings: None,
            window_wallpaper: false,
            see_through: false,
            desk: None,
            info: None,
            ext: None,
            os_engine: None,
            os_capable: false,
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
        }
    }

    #[test]
    fn palette_offers_zap_commands_on_sites() {
        let spaces = ["개인".to_string()];
        let has =
            |r: &[Item], want: &Command| r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(c)) if c == want));
        let mut f = frame(&[], &[], &spaces);
        f.site = Some(crate::boost::tests::site(0));
        assert!(has(&build(&f, TabLayout::Vertical, false, false, true, "요소 숨기기"), &Command::ZapStart));
        assert!(!has(&build(&f, TabLayout::Vertical, false, false, true, "다시 보이기"), &Command::UnhideAll));
        f.site = Some(crate::boost::tests::site(2));
        assert!(has(&build(&f, TabLayout::Vertical, false, false, true, "다시 보이기"), &Command::UnhideAll));
        f.zapping = true;
        assert!(has(&build(&f, TabLayout::Vertical, false, false, true, "숨기기 끝내기"), &Command::ZapEnd));
    }

    #[test]
    fn palette_offers_danger_proceed_only_while_warning() {
        let spaces = ["개인".to_string()];
        let mut f = frame(&[], &[], &spaces);
        let has = |f: &Frame, q: &str, c: &Command| {
            build(f, TabLayout::Vertical, false, false, true, q)
                .iter()
                .find(|i| matches!(&i.run, Run::Act(Action::Command(x)) if x == c))
                .map(|i| i.title.clone())
        };
        assert!(has(&f, "위험 경고", &Command::DangerProceed).is_none(), "경고가 없으면 없다");
        let v: &'static crate::danger::DangerView = Box::leak(Box::new(crate::danger::DangerView {
            host: "a.test".into(),
            url: "https://a.test/".into(),
            phishing: true,
        }));
        f.danger = Some(v);
        assert_eq!(has(&f, "위험 경고", &Command::DangerProceed).as_deref(), Some("위험 경고 무시하고 열기"));
        f.safe_browsing = true;
        assert_eq!(has(&f, "위험한 사이트", &Command::ToggleSafeBrowsing).as_deref(), Some("위험한 사이트 경고 끄기"));
        f.safe_browsing = false;
        assert_eq!(has(&f, "위험한 사이트", &Command::ToggleSafeBrowsing).as_deref(), Some("위험한 사이트 경고 켜기"));
    }

    #[test]
    fn palette_toggles_drag_search() {
        let spaces = ["개인".to_string()];
        let mut f = frame(&[], &[], &spaces);
        let title = |f: &Frame| {
            build(f, TabLayout::Vertical, false, false, true, "끌어서 검색")
                .iter()
                .find(|i| matches!(&i.run, Run::Act(Action::Command(Command::ToggleDragSearch))))
                .map(|i| i.title.clone())
        };
        f.drag_search = true;
        assert_eq!(title(&f).as_deref(), Some("끌어서 검색 끄기"));
        f.drag_search = false;
        assert_eq!(title(&f).as_deref(), Some("끌어서 검색 켜기"));
    }

    #[test]
    fn palette_offers_reader_on_web_pages() {
        let spaces = ["개인".to_string()];
        let find = |r: &[Item], want: &Command| {
            r.iter().find(|i| matches!(&i.run, Run::Act(Action::Command(c)) if c == want)).map(|i| i.title.clone())
        };
        let mut f = frame(&[], &[], &spaces);
        assert!(
            find(&build(&f, TabLayout::Vertical, false, false, true, "읽기 모드"), &Command::ToggleReader).is_none(),
            "웹 페이지가 아니면 없다"
        );
        f.url = "https://news.test/a";
        assert_eq!(
            find(&build(&f, TabLayout::Vertical, false, false, true, "읽기 모드"), &Command::ToggleReader).as_deref(),
            Some("읽기 모드")
        );
        f.reading = true;
        assert_eq!(
            find(&build(&f, TabLayout::Vertical, false, false, true, "읽기 모드"), &Command::ToggleReader).as_deref(),
            Some("읽기 모드 닫기")
        );
        assert!(find(&build(&f, TabLayout::Vertical, false, false, true, "요약"), &Command::AiSummarize).is_some());
        assert!(find(&build(&f, TabLayout::Vertical, false, false, true, "소리 내어"), &Command::ReadAloud).is_some());
        assert!(
            find(&build(&f, TabLayout::Vertical, false, false, true, "소리 내어"), &Command::ReadAloudStop).is_none()
        );
        f.speaking = true;
        let r = build(&f, TabLayout::Vertical, false, false, true, "소리 내어");
        assert!(find(&r, &Command::ReadAloud).is_none(), "읽는 중이면 멈추기만");
        assert_eq!(find(&r, &Command::ReadAloudStop).as_deref(), Some("소리 내어 읽기 멈추기"));
        let r = build(&f, TabLayout::Vertical, false, false, true, "번역");
        assert!(find(&r, &Command::TranslatePage).is_some());
        assert!(find(&r, &Command::TranslateSelection).is_some());
        assert!(find(&r, &Command::TranslateRestore).is_none(), "번역하지 않았으면 원래대로는 없다");
        f.translated = true;
        let r = build(&f, TabLayout::Vertical, false, false, true, "번역");
        assert_eq!(find(&r, &Command::TranslateRestore).as_deref(), Some("번역 원래대로"));
    }

    #[test]
    fn palette_offers_ai_clean_on_sites() {
        let spaces = ["개인".to_string()];
        let has =
            |r: &[Item], want: &Command| r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(c)) if c == want));
        let mut f = frame(&[], &[], &spaces);
        assert!(
            !has(&build(&f, TabLayout::Vertical, false, false, true, "깔끔하게"), &Command::AiCleanSite),
            "사이트가 없으면 없다"
        );
        f.site = Some(crate::boost::tests::site(0));
        assert!(has(&build(&f, TabLayout::Vertical, false, false, true, "깔끔하게"), &Command::AiCleanSite));
    }

    #[test]
    fn palette_offers_font_and_hue_on_sites() {
        let spaces = ["개인".to_string()];
        let has =
            |r: &[Item], want: &Command| r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(c)) if c == want));
        let mut f = frame(&[], &[], &spaces);
        f.site = Some(crate::boost::tests::site(0));
        assert!(has(
            &build(&f, TabLayout::Vertical, false, false, true, "글꼴 명조"),
            &Command::SetSiteFont("serif".into())
        ));
        assert!(
            !has(
                &build(&f, TabLayout::Vertical, false, false, true, "글꼴 원래"),
                &Command::SetSiteFont("original".into())
            ),
            "이미 원래 글꼴"
        );
        assert!(has(
            &build(&f, TabLayout::Vertical, false, false, true, "색 바꾸기"),
            &Command::SetSiteHue(crate::site::HUES[1])
        ));
        let mut s = crate::boost::tests::site(0);
        s.hue = crate::site::HUES[1];
        f.site = Some(s);
        assert!(has(&build(&f, TabLayout::Vertical, false, false, true, "색 원래대로"), &Command::SetSiteHue(0)));
    }

    #[test]
    fn palette_offers_os_engine_by_tab_kind() {
        let spaces = ["개인".to_string()];
        let has =
            |r: &[Item], want: &Command| r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(c)) if c == want));
        let mut f = frame(&[], &[], &spaces);
        f.url = "https://www.netflix.com/";
        f.os_capable = true;
        let r = build(&f, TabLayout::Vertical, false, false, true, "엔진");
        assert!(has(&r, &Command::OpenInOsEngine));
        assert!(!has(&r, &Command::BackToChrome));
        let r = build(&f, TabLayout::Vertical, false, false, true, "기본 브라우저");
        assert!(has(&r, &Command::OpenInDefaultBrowser));

        f.os_engine = Some("Edge");
        let r = build(&f, TabLayout::Vertical, false, false, true, "엔진");
        assert!(has(&r, &Command::BackToChrome));
        assert!(!has(&r, &Command::OpenInOsEngine));

        // OS 엔진을 쓸 수 없는 OS·웹 주소가 아닌 탭: "OS 엔진으로 열기"가 없다
        f.os_engine = None;
        f.os_capable = false;
        let r = build(&f, TabLayout::Vertical, false, false, true, "엔진");
        assert!(!has(&r, &Command::OpenInOsEngine));
        f.os_capable = true;
        f.url = "about:blank";
        let r = build(&f, TabLayout::Vertical, false, false, true, "엔진");
        assert!(!has(&r, &Command::OpenInOsEngine));
        assert!(!has(
            &build(&f, TabLayout::Vertical, false, false, true, "기본 브라우저"),
            &Command::OpenInDefaultBrowser
        ));
    }

    #[test]
    fn palette_lists_extension_commands() {
        let spaces = ["개인".to_string()];
        let ext = crate::extbar::ExtBarView {
            entries: vec![crate::extbar::ExtEntryView {
                ext: "memo".into(),
                name: "메모".into(),
                title: "메모".into(),
                icon: Icon::Note,
                panel: vec![],
            }],
            commands: vec![("memo".into(), "new".into(), "메모: 새 메모".into())],
        };
        let mut f = frame(&[], &[], &spaces);
        f.ext = Some(&ext);
        let run = |q: &str| build(&f, TabLayout::Vertical, false, false, true, q);
        let r = run("새 메모");
        assert!(
            matches!(&r[0].run, Run::Act(Action::Command(Command::ExtCommand { ext, id })) if ext == "memo" && id == "new"),
            "{}",
            r[0].title
        );
        assert_eq!(r[0].title, "메모: 새 메모");
        let r = run("확장 패널");
        assert!(matches!(r[0].run, Run::Act(Action::Command(Command::ToggleExtPanel))), "{}", r[0].title);
    }

    #[test]
    fn palette_results() {
        let tabs = [
            TabView {
                title: "GitHub".into(),
                url: "https://github.com/".into(),
                loading: false,
                lamp: Lamp::Active,
                memory: None,
                icon: None,
                audible: false,
                muted: false,
                stack: None,
            },
            TabView {
                title: "러스트".into(),
                url: "https://ko.wikipedia.org/".into(),
                loading: false,
                lamp: Lamp::Background,
                memory: None,
                icon: None,
                audible: false,
                muted: false,
                stack: None,
            },
        ];
        let hist = [HistoryView { title: "Servo".into(), url: "https://servo.org/".into() }];
        let spaces = ["개인".to_string(), "업무".to_string()];
        let f = frame(&tabs, &hist, &spaces);

        let r = build(&f, TabLayout::Vertical, false, false, true, "git");
        // 이름 앞부분이 맞는 탭이 먼저, 검색은 그 다음
        assert_eq!(r[0].title, "GitHub");
        assert!(matches!(r[0].run, Run::Act(Action::Activate(0))));
        assert_eq!(r[1].title, "'git' 검색");

        let r = build(&f, TabLayout::Vertical, false, false, true, "itsy");
        assert_eq!(r[0].title, "'itsy' 검색");

        let r = build(&f, TabLayout::Vertical, false, false, true, "새벽");
        assert_eq!(r[0].title, "테마: 새벽");

        let r = build(&f, TabLayout::Vertical, false, false, true, "example.com");
        assert_eq!(r[0].title, "example.com 열기");

        let r = build(&f, TabLayout::Vertical, false, false, true, "업무");
        assert!(r.iter().any(|i| matches!(i.run, Run::Act(Action::Command(Command::SwitchSpace(1))))));

        let r = build(&f, TabLayout::Vertical, false, false, true, "focus");
        assert_eq!(r[0].title, "집중 모드 켜기");
        let r = build(&f, TabLayout::Vertical, false, false, true, "ㅈㅈ");
        assert!(r.iter().any(|i| i.title == "집중 모드 켜기"), "{:?}", r.iter().map(|i| &i.title).collect::<Vec<_>>());

        let r = build(&f, TabLayout::Vertical, false, false, true, "타일 러스");
        assert!(matches!(r[0].run, Run::Act(Action::Command(Command::TileWith(1)))), "{:?}", r[0].title);
        assert_eq!(r.len(), 1, "지금 탭은 제외");

        let r = build(&f, TabLayout::Vertical, false, false, true, "peek example.com");
        assert!(matches!(&r[0].run, Run::Act(Action::Command(Command::Peek(u))) if u == "example.com"));

        let r = build(&f, TabLayout::Vertical, false, false, true, "이름 업무2");
        assert!(matches!(&r[0].run, Run::Act(Action::Command(Command::RenameSpace(n))) if n == "업무2"));

        let r = build(&f, TabLayout::Vertical, false, false, true, "배경 \"C:\\사진\\a.jpg\"");
        assert!(matches!(&r[0].run, Run::Act(Action::Command(Command::WallpaperFile(p))) if p == "C:\\사진\\a.jpg"));

        // 빈 입력: 지금 탭은 빼고 다른 탭, 기록, 명령
        let r = build(&f, TabLayout::Vertical, false, false, true, "");
        assert_eq!(r[0].title, "러스트");
        assert!(r.iter().any(|i| i.section == "기록"));
        assert!(r.iter().any(|i| i.section == "명령"));
        assert!(r.len() <= 12);
    }

    #[test]
    fn palette_opens_settings_and_imports_themes() {
        let spaces = ["개인".to_string()];
        let f = frame(&[], &[], &spaces);
        let run = |q: &str| build(&f, TabLayout::Vertical, false, false, true, q);
        let r = run("꾸미기");
        assert!(
            matches!(
                r[0].run,
                Run::Act(Action::Command(Command::OpenSettings(Some(crate::settings::SettingsPage::Look))))
            ),
            "{}",
            r[0].title
        );
        let r = run("설정");
        assert!(r.iter().any(|i| matches!(i.run, Run::Act(Action::Command(Command::OpenSettings(_))))));
        let r = run("테마 내보내기");
        assert!(matches!(r[0].run, Run::Act(Action::Command(Command::ThemeExport))), "{}", r[0].title);
        let r = run("테마 /a/b.evetheme");
        assert!(matches!(&r[0].run, Run::Act(Action::Command(Command::ThemeImport(p))) if p == "/a/b.evetheme"));
        let r = run("\"C:\\테마\\벚꽃.EVETHEME\"");
        assert!(
            matches!(&r[0].run, Run::Act(Action::Command(Command::ThemeImport(p))) if p == "C:\\테마\\벚꽃.EVETHEME")
        );
        // 테마 이름 찾기는 그대로
        let r = run("테마 새벽");
        assert!(r.iter().any(|i| i.title == "테마: 새벽"));
    }

    #[test]
    fn palette_saves_and_opens_layouts() {
        let spaces = ["개인".to_string()];
        let tabs = vec![crate::chrome::tests::tab("하나", "https://a.test/")];
        let names = ["조사".to_string(), "글쓰기".to_string()];
        let mut f = frame(&tabs, &[], &spaces);
        let r = build(&f, TabLayout::Vertical, false, false, true, "배치 저장");
        assert!(!r.iter().any(|i| matches!(i.run, Run::Prefill(p) if p == "배치 저장 ")), "타일이 아니면 저장 없음");
        f.tiled = true;
        let r = build(&f, TabLayout::Vertical, false, false, true, "배치 저장");
        assert!(r.iter().any(|i| matches!(i.run, Run::Prefill(p) if p == "배치 저장 ")));
        let r = build(&f, TabLayout::Vertical, false, false, true, "배치 저장 아침 뉴스");
        assert!(
            matches!(&r[0].run, Run::Act(Action::Command(Command::SaveLayout(n))) if n == "아침 뉴스"),
            "{}",
            r[0].title
        );
        f.layouts = &names;
        let r = build(&f, TabLayout::Vertical, false, false, true, "배치 글쓰기");
        assert!(r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(Command::OpenLayout(1))))));
        let r = build(&f, TabLayout::Vertical, false, false, true, "배치 지우기");
        assert!(r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(Command::DeleteLayout(0))))));
        assert!(r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(Command::DeleteLayout(1))))));
    }

    #[test]
    fn palette_side_panel() {
        use crate::side::{SidePane, WebPanelView};
        let spaces = ["개인".to_string()];
        let tabs = vec![crate::chrome::tests::tab("하나", "https://a.test/x")];
        let webs = [WebPanelView { title: "날씨".into(), url: "https://w.test/".into() }];
        let mut f = frame(&tabs, &[], &spaces);
        f.url = "https://a.test/x";
        f.web_panels = &webs;
        let has = |f: &Frame, q: &str, want: &Command| {
            build(f, TabLayout::Vertical, false, false, true, q)
                .iter()
                .any(|i| matches!(&i.run, Run::Act(Action::Command(c)) if c == want))
        };
        assert!(has(&f, "옆 패널 메모", &Command::ShowSide(SidePane::Notes)));
        assert!(has(&f, "옆 패널 날씨", &Command::ShowSide(SidePane::Web(0))));
        assert!(has(&f, "이 사이트를 옆 패널에", &Command::PinWebPanel));
        assert!(has(&f, "옆 패널에서 빼기", &Command::UnpinWebPanel(0)));
        f.url = "about:blank";
        assert!(!has(&f, "이 사이트를 옆 패널에", &Command::PinWebPanel), "웹 주소일 때만");
    }

    #[test]
    fn palette_stacks_tabs() {
        let spaces = ["개인".to_string()];
        let mut tabs = vec![
            crate::chrome::tests::tab("하나", "https://a.test/"),
            crate::chrome::tests::tab("둘", "https://b.test/"),
        ];
        let f = frame(&tabs, &[], &spaces);
        let r = build(&f, TabLayout::Vertical, false, false, true, "쌓기 둘");
        assert!(r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(Command::StackTabs { from: 0, onto: 1 })))));
        let r = build(&f, TabLayout::Vertical, false, false, true, "쌓기");
        assert!(r.iter().any(|i| matches!(i.run, Run::Prefill(p) if p == "쌓기 ")), "다른 탭과 쌓기");
        assert!(!r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(Command::Unstack(_))))));
        tabs[0].stack = Some(3);
        tabs[1].stack = Some(3);
        let f = frame(&tabs, &[], &spaces);
        let r = build(&f, TabLayout::Vertical, false, false, true, "쌓기에서");
        assert!(r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(Command::Unstack(0))))));
        let r = build(&f, TabLayout::Vertical, false, false, true, "쌓기 이름 일");
        assert!(
            r.iter().any(|i| matches!(&i.run, Run::Act(Action::Command(Command::RenameStack(3, n))) if *n == "일"))
        );
    }
}
