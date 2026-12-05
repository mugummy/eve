//! 설정과 세션 저장: 사람이 읽을 수 있는 `키=값` 텍스트 파일.
//!
//! - `settings.txt`: 탭 위치, 사이드바, 집중 모드, 유리 효과, 공간(이름·테마·열린 탭)
//! - `history.tsv`: 방문 기록 (최근 것이 위, 300개까지)
//!
//! 위치: Windows `%APPDATA%\Eve`, macOS `~/Library/Application Support/Eve`, 그 밖 `~/.config/eve`.
//! `--profile <폴더>`로 바꿀 수 있다. 쓸 때는 임시 파일에 쓴 뒤 이름을 바꿔, 도중에 꺼져도 파일이 깨지지 않는다.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use eve_ui::dashboard::Dashboard;

use crate::site::{self, Sites};
use crate::themefile;
use eve_ui::{HistoryView, TabLayout};

pub const HISTORY_MAX: usize = 300;

/// 저장된 탭: 주소와 제목 (다시 켜면 잠든 탭으로 복원되어 제목이 바로 보인다)
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    /// 보관함에 들어간 시각 (유닉스 초). 열린 탭은 0
    pub at: u64,
    /// OS 엔진 탭 (DRM 사이트)
    pub os: bool,
    /// 탭 쌓기 번호 (공간의 `stacks`)
    pub stack: Option<u32>,
}

impl SavedTab {
    pub fn new(url: &str, title: &str) -> Self {
        SavedTab { url: url.into(), title: title.into(), at: 0, os: false, stack: None }
    }

    fn parse(v: &str) -> Option<Self> {
        let mut it = v.split('\t');
        let url = it.next()?.trim().to_string();
        let title = it.next().unwrap_or("").trim().to_string();
        let (mut at, mut os, mut stack) = (0, false, None);
        for x in it.map(str::trim) {
            if x == "os" {
                os = true;
            } else if let Some(n) = x.strip_prefix("s=") {
                stack = n.parse().ok();
            } else if let Ok(n) = x.parse() {
                at = n;
            }
        }
        (!url.is_empty()).then_some(SavedTab { url, title, at, os, stack })
    }

    fn line(&self) -> String {
        let c = |v: &str| v.replace(['\n', '\r', '\t'], " ");
        let mut o = format!("{}\t{}", c(&self.url), c(&self.title));
        if self.at > 0 || self.os {
            o += &format!("\t{}", self.at);
        }
        if self.os {
            o += "\tos";
        }
        if let Some(n) = self.stack {
            o += &format!("\ts={n}");
        }
        o
    }
}

/// 보관함에 둘 최대 개수 (넘으면 오래된 것부터 지운다)
pub const ARCHIVE_MAX: usize = 200;

/// 공간마다 저장할 수 있는 분할 배치 수
pub const LAYOUTS_MAX: usize = 20;

/// 저장한 분할 배치: 이름, 나눔 비율, 칸마다 주소 (2~4개)
#[derive(Clone, Debug, PartialEq)]
pub struct SplitLayout {
    pub name: String,
    pub ratio: [f32; 2],
    pub urls: Vec<String>,
}

impl SplitLayout {
    /// 저장할 수 있는 주소만 남기고(http·https·file), 이름·개수를 다듬는다. 이름이 없거나 주소가 둘 안 되면 None
    fn clean(self) -> Option<SplitLayout> {
        let name: String = self.name.replace(['\n', '\r', '\t'], " ").trim().chars().take(60).collect();
        let urls: Vec<String> = self
            .urls
            .into_iter()
            .map(|u| u.trim().to_string())
            .filter(|u| ["http://", "https://", "file://"].iter().any(|p| u.starts_with(p)) && !u.contains('\t'))
            .take(eve_ui::panes::MAX_TILES)
            .collect();
        let ratio = [self.ratio[0].clamp(0.2, 0.8), self.ratio[1].clamp(0.2, 0.8)];
        (!name.is_empty() && urls.len() >= 2).then_some(SplitLayout { name, ratio, urls })
    }

    fn parse(v: &str) -> Option<SplitLayout> {
        let mut f = v.split('\t');
        let name = f.next()?.to_string();
        let r: Vec<f32> = f.next()?.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        let [a, b] = r[..] else { return None };
        SplitLayout { name, ratio: [a, b], urls: f.map(str::to_string).collect() }.clean()
    }

    fn line(&self) -> String {
        format!("{}\t{:.3},{:.3}\t{}", self.name, self.ratio[0], self.ratio[1], self.urls.join("\t"))
    }
}

/// 웹 패널을 고정한다: http·https 주소만, 같은 주소는 하나, `MAX_WEB_PANELS`개까지
pub fn pin_web_panel(list: &mut Vec<eve_ui::side::WebPanelView>, url: &str, title: &str) -> Result<(), &'static str> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.contains(['\t', '\n']) {
        return Err("웹 주소만 옆 패널에 둘 수 있습니다");
    }
    if list.iter().any(|w| w.url == url) {
        return Err("이미 옆 패널에 있습니다");
    }
    if list.len() >= eve_ui::side::MAX_WEB_PANELS {
        return Err("웹 패널은 6개까지입니다");
    }
    let title: String = title.replace(['\n', '\r', '\t'], " ").trim().chars().take(60).collect();
    list.push(eve_ui::side::WebPanelView { title, url: url.to_string() });
    Ok(())
}

/// 배치를 저장한다: 같은 이름이면 덮어쓰고, 아니면 더한다 (가득 찼으면 false). 저장할 수 없는 배치도 false
/// 배치를 저장하지 못한 이유
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutRefused {
    /// 저장할 수 있는 웹 주소(http·https·file)가 둘보다 적다 (또는 이름이 비었다)
    TooFewWeb,
    /// 공간의 배치가 `LAYOUTS_MAX`개로 가득 찼다 (같은 이름 덮어쓰기는 된다)
    Full,
}

pub fn save_layout(list: &mut Vec<SplitLayout>, l: SplitLayout) -> Result<(), LayoutRefused> {
    let l = l.clean().ok_or(LayoutRefused::TooFewWeb)?;
    if let Some(old) = list.iter_mut().find(|o| o.name == l.name) {
        *old = l;
        return Ok(());
    }
    if list.len() >= LAYOUTS_MAX {
        return Err(LayoutRefused::Full);
    }
    list.push(l);
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpaceCfg {
    pub name: String,
    /// 기본 테마 이름, 그림 파일이면 "file"
    pub theme: String,
    pub file: Option<String>,
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    /// 오래 안 쓴 잠든 탭 (탭 목록에서는 숨기고, 팔레트·메모리 창에서 찾는다)
    pub archive: Vec<SavedTab>,
    /// 새 탭 대시보드 (배치와 위젯 내용)
    pub dash: Dashboard,
    /// 타일로 나란히 보는 탭 번호 (2~4개, 없으면 빈 목록)
    pub tiles: Vec<usize>,
    /// 탭 쌓기 (번호, 이름, 접힘)
    pub stacks: Vec<(u32, String, bool)>,
    /// 저장한 분할 배치
    pub layouts: Vec<SplitLayout>,
    /// 타일 나눔 비율 (가로, 세로)
    pub ratio: [f32; 2],
    /// 밝기: 배경 따라 / 어둡게 / 밝게
    pub mode: eve_theme::ModeChoice,
    /// 강조 색상각을 바꿈 (없으면 테마 색)
    pub accent: Option<f64>,
    /// "내 색"(theme=color)의 색상각
    pub hue: f64,
    /// 빛무리 테마(theme=glow)의 색 재료와 배경 색
    pub spec: Option<eve_theme::ThemeSpec>,
    pub glow: Vec<(u8, u8, u8)>,
}

impl SpaceCfg {
    pub fn new(name: &str, theme: &str) -> Self {
        SpaceCfg {
            name: name.into(),
            theme: theme.into(),
            file: None,
            tabs: Vec::new(),
            active: 0,
            archive: Vec::new(),
            dash: Dashboard::default(),
            tiles: Vec::new(),
            stacks: Vec::new(),
            layouts: Vec::new(),
            ratio: [0.5, 0.5],
            mode: eve_theme::ModeChoice::FollowBackground,
            accent: None,
            hue: 262.0,
            spec: None,
            glow: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub layout: TabLayout,
    pub sidebar: bool,
    pub focus: bool,
    pub glass: bool,
    /// 꾸미기의 디자인 값 (모든 공간에 하나). 유리 켬/끔은 `glass`를 따른다
    pub style: eve_ui::tokens::Style,
    pub spaces: Vec<SpaceCfg>,
    pub active_space: usize,
    /// 메모리 표시 (끄면 숫자는 사라지고 등불 점만 남는다)
    pub show_memory: bool,
    /// 이 시간(분) 동안 안 본 탭은 재운다. 0이면 끔
    pub sleep_after_min: u32,
    /// 잠든 채 이 시간(시간)이 지나면 보관함으로. 0이면 끔
    pub archive_after_h: u32,
    /// Eve 전체 메모리 예산 (MB). 0이면 RAM의 25%
    pub budget_mb: u32,
    /// 광고·추적 차단
    pub shield: bool,
    /// 광고 차단을 끈 사이트 (호스트)
    pub shield_allow: Vec<String>,
    /// 사이트별 꾸미기
    pub sites: Sites,
    /// 웹 페이지 다크 모드 (모든 사이트. 사이트별 예외는 `sites`)
    pub web_dark: bool,
    /// 비밀번호 저장을 묻지 않을 사이트 (출처)
    pub never_save: Vec<String>,
    /// AI 연결 (키는 보관함에 따로)
    pub ai: eve_ai::Config,
    /// 배경 그림을 창 전체에도 깐다 (기본: 새 탭에만)
    pub window_wallpaper: bool,
    /// 창 버튼을 오른쪽에 둔다 (기본: 왼쪽 — 웹 화면을 넓게)
    pub controls_right: bool,
    /// 엔진이 바뀌어(0.1.0 Servo → 크롬 엔진) 사이트에 다시 로그인해야 한다는 안내를 보였는가.
    /// 0.1.0의 파일에는 없으므로 false → 첫 실행에 한 번 보인다
    pub engine_notice_shown: bool,
    /// 새 버전을 하루 한 번 확인한다
    pub update_check: bool,
    /// 마지막으로 확인한 때 (유닉스 초)
    pub update_last: u64,
    /// 건너뛰기로 한 버전 ("0.2.0")
    pub update_skip: String,
    /// 저작권 보호 영상 사이트를 OS 엔진 탭으로 자동으로 연다 (Windows·macOS)
    pub os_engine_auto: bool,
    /// 페이지에서 글자를 고르면 검색·번역·AI 칩을 띄운다
    pub pick_chip: bool,
    /// 고른 글·링크를 끌어 놓으면 새 탭에서 검색·열기
    pub drag_search: bool,
    /// 위험한 사이트(공개 악성·피싱 목록)로 가기 전에 경고한다
    pub safe_browsing: bool,
    /// 옆 패널에 고정한 웹 패널 (최대 `side::MAX_WEB_PANELS`)
    pub web_panels: Vec<eve_ui::side::WebPanelView>,
    /// 옆 패널을 마지막으로 둔 상태 (None이면 닫힘)
    pub side: Option<eve_ui::side::SidePane>,
    /// AI가 할 수 있는 일의 범위
    pub ai_perms: eve_ai::perm::Permissions,
    /// 화면 속 화면을 마지막으로 둔 자리 (실제 픽셀, 모니터 좌표)
    pub pip: Option<PipPlace>,
}

/// 화면 속 화면 창의 자리와 크기 (실제 픽셀)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PipPlace {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl PipPlace {
    /// `x,y,w,h`. 하나라도 깨지면 None
    fn parse(v: &str) -> Option<PipPlace> {
        let p: Vec<&str> = v.split(',').map(str::trim).collect();
        let [x, y, w, h] = p[..] else { return None };
        Some(PipPlace { x: x.parse().ok()?, y: y.parse().ok()?, w: w.parse().ok()?, h: h.parse().ok()? })
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            layout: TabLayout::Vertical,
            sidebar: false,
            focus: false,
            glass: true,
            style: eve_ui::tokens::Style::default(),
            spaces: vec![SpaceCfg::new("개인", "ink")],
            active_space: 0,
            show_memory: true,
            sleep_after_min: 30,
            archive_after_h: 24,
            budget_mb: 0,
            shield: true,
            shield_allow: Vec::new(),
            sites: Sites::new(),
            web_dark: false,
            never_save: Vec::new(),
            ai: eve_ai::Config::claude(),
            window_wallpaper: false,
            controls_right: false,
            engine_notice_shown: false,
            update_check: true,
            update_last: 0,
            update_skip: String::new(),
            os_engine_auto: true,
            pick_chip: true,
            drag_search: true,
            safe_browsing: true,
            web_panels: Vec::new(),
            side: None,
            ai_perms: eve_ai::perm::Permissions::default(),
            pip: None,
        }
    }
}

fn flag(v: &str) -> bool {
    matches!(v.trim(), "true" | "1" | "yes" | "on")
}

impl Settings {
    /// 모르는 키와 잘못된 값은 건너뛴다 (예전·새 버전 파일도 읽히게)
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings { spaces: Vec::new(), ..Settings::default() };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "[space]" {
                s.spaces.push(SpaceCfg::new("공간", "ink"));
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match (s.spaces.last_mut(), k) {
                (Some(sp), "name") if !v.is_empty() => sp.name = v.to_string(),
                (Some(sp), "theme") if !v.is_empty() => sp.theme = v.to_string(),
                (Some(sp), "mode") => sp.mode = themefile::parse_mode(v).unwrap_or(sp.mode),
                (Some(sp), "accent") => sp.accent = themefile::parse_hue(v),
                (Some(sp), "hue") => sp.hue = themefile::parse_hue(v).unwrap_or(sp.hue),
                (Some(sp), "spec") => sp.spec = themefile::parse_spec(v),
                (Some(sp), "glow") => sp.glow = themefile::parse_glow(v.split(',')),
                (None, k) if k.starts_with("style.") => {
                    themefile::apply_style(&mut s.style, &k["style.".len()..], v);
                }
                (Some(sp), "file") => sp.file = (!v.is_empty()).then(|| v.to_string()),
                (Some(sp), "tab") => sp.tabs.extend(SavedTab::parse(v)),
                (Some(sp), "archived") => sp.archive.extend(SavedTab::parse(v)),
                (Some(sp), "stack") => {
                    let f: Vec<&str> = v.split('\t').collect();
                    if let [id, name, folded] = f[..]
                        && let Ok(id) = id.trim().parse::<u32>()
                        && sp.stacks.len() < 100
                    {
                        let name: String = name.trim().chars().take(40).collect();
                        sp.stacks.push((id, name, folded.trim() == "1"));
                    }
                }
                (Some(sp), "split") => {
                    if sp.layouts.len() < LAYOUTS_MAX
                        && let Some(l) = SplitLayout::parse(v)
                    {
                        sp.layouts.push(l);
                    }
                }
                (Some(sp), "active") => sp.active = v.parse().unwrap_or(0),
                (Some(sp), "tiles") => sp.tiles = v.split(',').filter_map(|x| x.trim().parse().ok()).collect(),
                (Some(sp), "ratio") => {
                    let r: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if let [a, b] = r[..] {
                        sp.ratio = [a.clamp(0.2, 0.8), b.clamp(0.2, 0.8)];
                    }
                }
                (Some(sp), k) if k == "dash" || k.starts_with("dash.") => {
                    sp.dash.apply_line(k, v);
                }
                (None, "layout") => s.layout = if v == "top" { TabLayout::Top } else { TabLayout::Vertical },
                (None, "sidebar") => s.sidebar = flag(v),
                (None, "focus") => s.focus = flag(v),
                (None, "glass") => s.glass = flag(v),
                (None, "active_space") => s.active_space = v.parse().unwrap_or(0),
                (None, "show_memory") => s.show_memory = flag(v),
                (None, "sleep_after_min") => s.sleep_after_min = v.parse().unwrap_or(30),
                (None, "archive_after_h") => s.archive_after_h = v.parse().unwrap_or(24),
                (None, "budget_mb") => s.budget_mb = v.parse().unwrap_or(0),
                (None, "shield") => s.shield = flag(v),
                (None, "web_dark") => s.web_dark = flag(v),
                (None, "window_wallpaper") => s.window_wallpaper = flag(v),
                (None, "controls_right") => s.controls_right = flag(v),
                (None, "engine_notice") => s.engine_notice_shown = flag(v),
                (None, "update_check") => s.update_check = flag(v),
                (None, "os_engine_auto") => s.os_engine_auto = flag(v),
                (None, "pick_chip") => s.pick_chip = flag(v),
                (None, "drag_search") => s.drag_search = flag(v),
                (None, "safe_browsing") => s.safe_browsing = flag(v),
                (None, "web_panel") => {
                    let (url, title) = v.split_once('\t').unwrap_or((v, ""));
                    let _ = pin_web_panel(&mut s.web_panels, url, title);
                }
                (None, "side") => {
                    use eve_ui::side::SidePane;
                    s.side = match v {
                        "ai" => Some(SidePane::Ai),
                        "notes" => Some(SidePane::Notes),
                        _ => v.strip_prefix("web:").and_then(|n| n.parse().ok()).map(SidePane::Web),
                    };
                }
                (None, "update_last") => s.update_last = v.trim().parse().unwrap_or(0),
                (None, "pip") => s.pip = PipPlace::parse(v),
                (None, "update_skip") => s.update_skip = v.trim().to_string(),
                (None, k) if s.ai_perms.apply_line(k, v) => {}
                (None, "never_save") if !v.is_empty() => s.never_save.push(v.to_string()),
                (None, "ai_kind") => {
                    if let Some(k) = eve_ai::Kind::from_key(v.trim()) {
                        s.ai.kind = k;
                    }
                }
                (None, "ai_model") if !v.trim().is_empty() => s.ai.model = v.trim().to_string(),
                (None, "ai_base") if !v.trim().is_empty() => s.ai.base_url = v.trim().to_string(),
                (None, "ai_effort") if !v.trim().is_empty() => s.ai.effort = v.trim().to_string(),
                (None, "shield_allow") if !v.is_empty() => s.shield_allow.push(v.to_ascii_lowercase()),
                (None, k) if k.starts_with("site.") => {
                    site::apply_line(&mut s.sites, k, v);
                }
                _ => {}
            }
        }
        if s.spaces.is_empty() {
            s.spaces = Settings::default().spaces;
        }
        s.style.glass = s.glass;
        for sp in &mut s.spaces {
            if sp.theme == "file" && sp.file.is_none() {
                sp.theme = "ink".into();
            }
            sp.active = sp.active.min(sp.tabs.len().saturating_sub(1));
            if sp.archive.len() > ARCHIVE_MAX {
                let cut = sp.archive.len() - ARCHIVE_MAX;
                sp.archive.drain(..cut);
            }
            // 타일은 열린 탭 안에서, 겹치지 않게, 2~4개
            let n = sp.tabs.len();
            let mut seen = Vec::new();
            sp.tiles.retain(|&t| {
                t < n && !seen.contains(&t) && {
                    seen.push(t);
                    true
                }
            });
            sp.tiles.truncate(eve_ui::panes::MAX_TILES);
            if sp.tiles.len() < 2 {
                sp.tiles.clear();
            }
        }
        s.active_space = s.active_space.min(s.spaces.len() - 1);
        if let Some(eve_ui::side::SidePane::Web(n)) = s.side
            && n >= s.web_panels.len()
        {
            s.side = None;
        }
        s
    }

    pub fn to_text(&self) -> String {
        let mut o = String::from("# Eve 설정. 직접 고쳐도 됩니다 (브라우저를 끈 상태에서).\n");
        let b = |v: bool| if v { "true" } else { "false" };
        o += &format!("layout={}\n", if self.layout == TabLayout::Top { "top" } else { "vertical" });
        o += &format!("sidebar={}\nfocus={}\nglass={}\n", b(self.sidebar), b(self.focus), b(self.glass));
        for (k, v) in themefile::style_pairs(&self.style) {
            o += &format!("style.{k}={v}\n");
        }
        o += &format!("active_space={}\n", self.active_space);
        o += &format!(
            "show_memory={}\nsleep_after_min={}\narchive_after_h={}\nbudget_mb={}\n",
            b(self.show_memory),
            self.sleep_after_min,
            self.archive_after_h,
            self.budget_mb
        );
        o += &format!(
            "shield={}\nweb_dark={}\nwindow_wallpaper={}\ncontrols_right={}\nengine_notice={}\n",
            b(self.shield),
            b(self.web_dark),
            b(self.window_wallpaper),
            b(self.controls_right),
            b(self.engine_notice_shown)
        );
        o += &format!(
            "update_check={}\nupdate_last={}\nupdate_skip={}\nos_engine_auto={}\npick_chip={}\ndrag_search={}\nsafe_browsing={}\n",
            b(self.update_check),
            self.update_last,
            self.update_skip,
            b(self.os_engine_auto),
            b(self.pick_chip),
            b(self.drag_search),
            b(self.safe_browsing)
        );
        for w in &self.web_panels {
            o += &format!("web_panel={}\t{}\n", w.url, w.title.replace(['\n', '\r', '\t'], " "));
        }
        o += &format!(
            "side={}\n",
            match self.side {
                None => "off".to_string(),
                Some(eve_ui::side::SidePane::Ai) => "ai".into(),
                Some(eve_ui::side::SidePane::Notes) => "notes".into(),
                Some(eve_ui::side::SidePane::Web(n)) => format!("web:{n}"),
            }
        );
        o += &format!(
            "ai_kind={}\nai_model={}\nai_base={}\nai_effort={}\n",
            self.ai.kind.key(),
            self.ai.model,
            self.ai.base_url,
            self.ai.effort
        );
        if let Some(p) = self.pip {
            o += &format!("pip={},{},{},{}\n", p.x, p.y, p.w, p.h);
        }
        for l in self.ai_perms.to_lines() {
            o += &l;
            o.push('\n');
        }
        for n in &self.never_save {
            o += &format!("never_save={n}\n");
        }
        for h in &self.shield_allow {
            o += &format!("shield_allow={h}\n");
        }
        for l in site::to_lines(&self.sites) {
            o += &l;
            o.push('\n');
        }
        for sp in &self.spaces {
            // 줄바꿈이 들어가면 파일 구조가 깨지므로 지운다
            let clean = |v: &str| v.replace(['\n', '\r'], " ");
            o += &format!("\n[space]\nname={}\ntheme={}\n", clean(&sp.name), clean(&sp.theme));
            if let Some(f) = &sp.file {
                o += &format!("file={}\n", clean(f));
            }
            o += &format!("mode={}\nhue={}\n", themefile::mode_key(sp.mode), sp.hue);
            if let Some(a) = sp.accent {
                o += &format!("accent={a}\n");
            }
            if let Some(spec) = &sp.spec {
                o += &format!("spec={}\n", themefile::spec_line(spec));
            }
            if !sp.glow.is_empty() {
                let list: Vec<String> = sp.glow.iter().map(|c| themefile::hex(*c)).collect();
                o += &format!("glow={}\n", list.join(","));
            }
            o += &format!("active={}\n", sp.active);
            for t in &sp.tabs {
                o += &format!("tab={}\n", t.line());
            }
            for t in &sp.archive {
                o += &format!("archived={}\n", t.line());
            }
            for (id, name, folded) in &sp.stacks {
                o += &format!("stack={id}\t{}\t{}\n", name.replace(['\n', '\r', '\t'], " "), u8::from(*folded));
            }
            for l in &sp.layouts {
                o += &format!("split={}\n", l.line());
            }
            if !sp.tiles.is_empty() {
                let list: Vec<String> = sp.tiles.iter().map(|t| t.to_string()).collect();
                o += &format!("tiles={}\nratio={:.3},{:.3}\n", list.join(","), sp.ratio[0], sp.ratio[1]);
            }
            if sp.dash != Dashboard::default() {
                for line in sp.dash.to_lines() {
                    o += &line;
                    o.push('\n');
                }
            }
        }
        o
    }
}

pub fn parse_history(text: &str) -> Vec<HistoryView> {
    text.lines()
        .filter_map(|l| {
            let (url, title) = l.split_once('\t').unwrap_or((l, ""));
            (!url.trim().is_empty()).then(|| HistoryView { url: url.trim().into(), title: title.trim().into() })
        })
        .take(HISTORY_MAX)
        .collect()
}

pub fn history_text(h: &[HistoryView]) -> String {
    h.iter()
        .take(HISTORY_MAX)
        .map(|v| format!("{}\t{}\n", v.url.replace(['\t', '\n'], " "), v.title.replace(['\t', '\n'], " ")))
        .collect()
}

/// 방문 기록에 넣는다: 같은 주소는 맨 위로 옮긴다
pub fn remember(h: &mut Vec<HistoryView>, url: &str, title: &str) {
    if url.is_empty() || url == "about:blank" {
        return;
    }
    h.retain(|v| v.url != url);
    h.insert(0, HistoryView { url: url.into(), title: title.into() });
    h.truncate(HISTORY_MAX);
}

/// 설정 폴더
pub fn default_dir() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "windows") {
        env("APPDATA").map(|d| d.join("Eve"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|d| d.join("Library/Application Support/Eve"))
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config"))).map(|d| d.join("eve"))
    }
}

pub fn read(dir: &Path, name: &str) -> Option<String> {
    fs::read_to_string(dir.join(name)).ok()
}

pub fn write(dir: &Path, name: &str, text: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{name}.tmp"));
    fs::write(&tmp, text)?;
    fs::rename(&tmp, dir.join(name))
}

#[cfg(test)]
mod tests {

    #[test]
    fn stacks_round_trip() {
        let mut s = Settings::default();
        let mut a = SavedTab::new("https://a.test/", "A");
        a.stack = Some(3);
        let mut b = SavedTab::new("https://b.test/", "B");
        b.stack = Some(3);
        s.spaces[0].tabs = vec![a, b, SavedTab::new("https://c.test/", "C")];
        s.spaces[0].stacks = vec![(3, "읽을 거리".into(), true)];
        let back = Settings::parse(&s.to_text());
        assert_eq!(back.spaces[0].tabs.iter().map(|t| t.stack).collect::<Vec<_>>(), [Some(3), Some(3), None]);
        assert_eq!(back.spaces[0].stacks, [(3, "읽을 거리".to_string(), true)]);
        let old = Settings::parse("[space]\ntab=https://a.test/\tA\n");
        assert!(old.spaces[0].tabs[0].stack.is_none() && old.spaces[0].stacks.is_empty(), "옛 파일");
        let bad = Settings::parse("[space]\nstack=x:y:1\nstack=5\n");
        assert!(bad.spaces[0].stacks.is_empty(), "잘못된 줄은 버린다");
    }

    #[test]
    fn split_layouts_round_trip() {
        let mut s = Settings::default();
        let l = SplitLayout {
            name: "조사".into(),
            ratio: [0.6, 0.5],
            urls: vec!["https://a.test/".into(), "file:///tmp/b.html".into()],
        };
        s.spaces[0].layouts = vec![l.clone()];
        let back = Settings::parse(&s.to_text());
        assert_eq!(back.spaces[0].layouts, [l]);
        // 옛 파일·잘못된 줄: 이름 없음, 주소 하나, 이상한 주소는 버린다
        assert!(Settings::parse("[space]\ntab=https://a.test/\tA\n").spaces[0].layouts.is_empty());
        let bad = Settings::parse(
            "[space]\nsplit=\t0.5,0.5\thttps://a.test/\thttps://b.test/\nsplit=하나\t0.5,0.5\thttps://a.test/\nsplit=나쁜\t0.5,0.5\tjavascript:alert(1)\thttps://b.test/\n",
        );
        assert!(bad.spaces[0].layouts.is_empty(), "{:?}", bad.spaces[0].layouts);
        // 공간당 20개
        let many: String =
            (0..25).map(|i| format!("split=배치{i}\t0.5,0.5\thttps://a.test/\thttps://b.test/\n")).collect();
        assert_eq!(Settings::parse(&format!("[space]\n{many}")).spaces[0].layouts.len(), LAYOUTS_MAX);
    }

    #[test]
    fn saving_a_layout_overwrites_same_name() {
        let l = |n: &str, u: &str| SplitLayout {
            name: n.into(),
            ratio: [0.5, 0.5],
            urls: vec![u.into(), "https://z.test/".into()],
        };
        let mut v = vec![l("가", "https://a.test/")];
        assert_eq!(save_layout(&mut v, l("나", "https://b.test/")), Ok(()));
        assert_eq!(save_layout(&mut v, l("가", "https://c.test/")), Ok(()));
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].urls[0], "https://c.test/", "같은 이름은 덮어쓴다");
        let mut full: Vec<SplitLayout> = (0..LAYOUTS_MAX).map(|i| l(&i.to_string(), "https://a.test/")).collect();
        assert_eq!(save_layout(&mut full, l("새", "https://a.test/")), Err(LayoutRefused::Full), "가득 차면 안 넣는다");
        assert_eq!(save_layout(&mut full, l("3", "https://b.test/")), Ok(()), "가득 차도 덮어쓰기는 된다");
        // 가득 찼어도 주소가 모자라면 이유는 "주소 모자람" (가득 찼다는 알림이 아니라)
        let short = SplitLayout {
            name: "새".into(),
            ratio: [0.5, 0.5],
            urls: vec!["https://a.test/".into(), "about:blank".into()],
        };
        assert_eq!(save_layout(&mut full, short), Err(LayoutRefused::TooFewWeb));
        // 저장할 수 없는 주소(새 탭·about:)는 빼고, 둘이 안 되면 저장하지 않는다
        assert_eq!(
            save_layout(
                &mut v,
                SplitLayout {
                    name: "x".into(),
                    ratio: [0.5, 0.5],
                    urls: vec!["https://a.test/".into(), "about:blank".into()]
                }
            ),
            Err(LayoutRefused::TooFewWeb)
        );
    }

    #[test]
    fn old_settings_file_shows_engine_notice_once() {
        // 0.1.0(Servo)이 쓴 파일에는 engine_notice가 없다 → 한 번 알린다
        let old = "sidebar=1\nfocus=0\nglass=1\nshield=1\nweb_dark=0\n";
        let mut s = Settings::parse(old);
        assert!(!s.engine_notice_shown);
        s.engine_notice_shown = true;
        let back = Settings::parse(&s.to_text());
        assert!(back.engine_notice_shown);
        assert_eq!(back.glass, s.glass, "다른 값은 그대로");
    }

    use super::*;

    #[test]
    fn pip_place_round_trips() {
        let s = Settings { pip: Some(PipPlace { x: -1500, y: 40, w: 640, h: 360 }), ..Settings::default() };
        assert_eq!(Settings::parse(&s.to_text()).pip, s.pip);
        assert_eq!(Settings::parse("pip=1,2,x,4\n").pip, None, "깨진 값은 버린다");
        assert_eq!(Settings::parse("").pip, None);
    }

    #[test]
    fn web_panels_round_trip_and_limits() {
        use eve_ui::side::SidePane;
        let mut s = Settings::default();
        assert!(pin_web_panel(&mut s.web_panels, "https://w.test/", "날씨").is_ok());
        assert!(pin_web_panel(&mut s.web_panels, "https://w.test/", "또").is_err(), "같은 주소는 하나");
        assert!(pin_web_panel(&mut s.web_panels, "about:blank", "x").is_err(), "웹 주소만");
        s.side = Some(SidePane::Web(0));
        let back = Settings::parse(&s.to_text());
        assert_eq!(back.web_panels, s.web_panels);
        assert_eq!(back.side, Some(SidePane::Web(0)));
        let old = Settings::parse("");
        assert!(old.web_panels.is_empty() && old.side.is_none(), "옛 설정 파일");
        // 잘못된 줄·없는 웹 패널 번호는 버린다
        let bad = Settings::parse("web_panel=javascript:x\tx\nside=web:3\n");
        assert!(bad.web_panels.is_empty() && bad.side.is_none(), "{:?}", bad.side);
        assert_eq!(Settings::parse("side=notes\n").side, Some(SidePane::Notes));
        let mut full = Vec::new();
        for i in 0..eve_ui::side::MAX_WEB_PANELS {
            pin_web_panel(&mut full, &format!("https://{i}.test/"), "").unwrap();
        }
        assert!(pin_web_panel(&mut full, "https://x.test/", "").is_err(), "가득 참");
    }

    #[test]
    fn safe_browsing_defaults_on_and_round_trips() {
        assert!(Settings::default().safe_browsing, "기본은 켬");
        assert!(Settings::parse("pick_chip=0\n").safe_browsing, "옛 설정 파일도 켬");
        let s = Settings { safe_browsing: false, ..Settings::default() };
        assert!(!Settings::parse(&s.to_text()).safe_browsing);
    }

    #[test]
    fn drag_search_defaults_on_and_round_trips() {
        assert!(Settings::default().drag_search, "기본은 켬");
        assert!(Settings::parse("pick_chip=0\n").drag_search, "옛 설정 파일도 켬");
        let s = Settings { drag_search: false, ..Settings::default() };
        assert!(!Settings::parse(&s.to_text()).drag_search);
    }

    #[test]
    fn pick_chip_defaults_on_and_round_trips() {
        assert!(Settings::default().pick_chip, "기본은 켬");
        assert!(Settings::parse("").pick_chip, "옛 설정 파일도 켬");
        let s = Settings { pick_chip: false, ..Settings::default() };
        assert!(!Settings::parse(&s.to_text()).pick_chip);
    }

    #[test]
    fn os_engine_tab_round_trips() {
        let t =
            SavedTab {
                url: "https://www.netflix.com/".into(), title: "넷플릭스".into(), at: 0, os: true, stack: None
            };
        assert_eq!(t.line(), "https://www.netflix.com/\t넷플릭스\t0\tos");
        assert_eq!(SavedTab::parse(&t.line()), Some(t));
        // 예전 줄은 크롬 엔진
        assert!(!SavedTab::parse("https://a.test/\tA").unwrap().os);
        assert!(!SavedTab::parse("https://a.test/\tA\t17").unwrap().os);
    }

    #[test]
    fn round_trip() {
        let mut s = Settings {
            layout: TabLayout::Top,
            glass: false,
            style: eve_ui::tokens::Style { glass: false, ..eve_ui::tokens::Style::default() },
            active_space: 1,
            ..Settings::default()
        };
        let mut work = SpaceCfg::new("업무", "file");
        work.file = Some("C:\\사진\\산.jpg".into());
        work.tabs = vec![SavedTab::new("https://github.com/", "GitHub"), SavedTab::new("https://servo.org/", "")];
        work.archive = vec![SavedTab {
            url: "https://old.test/".into(),
            title: "옛 탭".into(),
            at: 1_790_000_000,
            os: false,
            stack: None,
        }];
        s.show_memory = false;
        s.sleep_after_min = 15;
        s.shield = false;
        s.shield_allow = vec!["mysite.test".into()];
        s.never_save = vec!["https://bank.test".into()];
        s.web_dark = true;
        s.window_wallpaper = true;
        s.controls_right = true;
        s.update_check = false;
        s.os_engine_auto = false;
        s.update_last = 1_790_000_000;
        s.update_skip = "0.2.0".into();
        s.ai_perms.set(eve_ai::perm::Act::Click, eve_ai::perm::Policy::Ask);
        s.ai_perms.block_site("bank.test");
        s.ai = eve_ai::Config::local();
        s.ai.model = "qwen2.5".into();
        s.sites.insert(
            "news.test".into(),
            site::SiteCfg {
                dark: Some(true),
                unlock: true,
                css: "a{}\nb{}".into(),
                hide: vec!["#ad".into()],
                font: site::SiteFont::Serif,
                hue: 90,
            },
        );
        work.active = 1;
        work.tiles = vec![0, 1];
        work.ratio = [0.625, 0.5];
        work.dash.memo = "회의 준비\n자료 확인".into();
        work.dash.add_favorite("https://servo.org/", "Servo");
        s.spaces.push(work);
        assert_eq!(Settings::parse(&s.to_text()), s);
    }

    #[test]
    fn tolerates_bad_files() {
        let s = Settings::parse("garbage\nlayout=sideways\nactive_space=9\n[space]\ntheme=file\nactive=5\nfuture=1\n");
        assert_eq!(s.layout, TabLayout::Vertical);
        assert_eq!(s.spaces.len(), 1);
        assert_eq!(s.active_space, 0);
        assert_eq!(s.spaces[0].theme, "ink", "파일 없는 file 테마는 기본으로");
        assert_eq!(s.spaces[0].active, 0);
        let s = Settings::parse("[space]\ntab=a:\ntab=b:\ntiles=0,0,7\n");
        assert!(s.spaces[0].tiles.is_empty(), "잘못된 타일은 버린다");
        assert_eq!(Settings::parse(""), Settings::default());
    }

    #[test]
    fn history_moves_repeats_to_top() {
        let mut h = parse_history("https://a.test/\tA\nhttps://b.test/\tB\n\n");
        assert_eq!(h.len(), 2);
        remember(&mut h, "https://b.test/", "B2");
        remember(&mut h, "about:blank", "");
        assert_eq!(h[0].title, "B2");
        assert_eq!(h.len(), 2);
        assert_eq!(parse_history(&history_text(&h))[1].url, "https://a.test/");
    }

    #[test]
    fn writes_atomically() {
        let dir = std::env::temp_dir().join(format!("eve-settings-test-{}", std::process::id()));
        write(&dir, "settings.txt", "a=1\n").unwrap();
        write(&dir, "settings.txt", "a=2\n").unwrap();
        assert_eq!(read(&dir, "settings.txt").unwrap(), "a=2\n");
        assert!(!dir.join("settings.txt.tmp").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_keep_style_and_space_look() {
        use eve_theme::{Mode, ModeChoice, ThemeSpec};
        use eve_ui::tokens::{Corners, Motion, Style, TextSize};
        let style = Style {
            corners: Corners::Sharp,
            text: TextSize::Small,
            motion: Motion::Slow,
            blur: 16,
            opacity: 20,
            edge_light: false,
            ..Style::default()
        };
        let mut s = Settings { style, ..Settings::default() };
        let mut sp = SpaceCfg::new("AI", "glow");
        sp.mode = ModeChoice::Force(Mode::Light);
        sp.accent = Some(12.5);
        sp.hue = 210.0;
        sp.glow = vec![(1, 2, 3), (250, 128, 0)];
        sp.spec = Some(ThemeSpec {
            mode: Mode::Dark,
            neutral_hue: 10.0,
            neutral_chroma: 0.02,
            accent_hue: 20.0,
            accent_chroma: 0.1,
        });
        s.spaces.push(sp);
        let back = Settings::parse(&s.to_text());
        assert_eq!(back.style, s.style);
        assert_eq!(back.spaces, s.spaces);
    }

    #[test]
    fn old_settings_without_look_fields_load_defaults() {
        let s = Settings::parse("glass=0\n[space]\nname=개인\ntheme=dusk\n");
        assert_eq!(
            s.style,
            eve_ui::tokens::Style { glass: false, ..eve_ui::tokens::Style::default() },
            "유리 켬/끔은 예전 키를 따른다"
        );
        let sp = &s.spaces[0];
        assert_eq!(
            (sp.mode, sp.accent, sp.glow.is_empty(), sp.spec),
            (eve_theme::ModeChoice::FollowBackground, None, true, None)
        );
    }
}
