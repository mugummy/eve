//! Eve 브라우저 UI (egui).
//!
//! - [`tokens`]: `eve-theme`의 색 토큰 → egui 색과 스타일
//! - [`fonts`]: OS 한글 글꼴을 메모리 매핑으로 불러온다 (파일 내용을 복사하지 않음)
//! - [`icons`]: 선 아이콘 세트 (`docs/design.md` 10.4)
//! - [`wallpaper`]: 기본 배경 그림 6종 (tiny-skia로 직접 그림)과 유리용 흐림
//! - [`backdrop`]: 배경 텍스처와 유리 카드 그리기
//! - [`chrome`]: 창 버튼, 탭(세로 레일·사이드바·상단 줄), 공간, 집중 모드
//! - [`dashboard`]: 새 탭 대시보드 (위젯 격자, 편집 모드)
//! - [`command`]: 커맨드 팔레트 (주소·검색·탭·기록·공간·명령)
//! - [`ai`]: AI 패널 (대화·브라우저 조작 확인·확장 만들기)
//! - [`downloads`]: 다운로드 버튼(진행 고리)과 패널
//! - [`settings`]: 설정 창 (모양·탭과 창)
//!
//! 이 크레이트는 엔진을 모른다. 화면에 그릴 정보([`chrome::Frame`])를 받고,
//! 사용자가 한 일([`chrome::Action`])과 웹 페이지를 놓을 영역을 돌려줄 뿐이다.

pub mod ai;
pub mod backdrop;
pub mod boost;
pub mod chrome;
pub mod command;
pub mod crashed;
pub mod danger;
pub mod dashboard;
pub mod downloads;
pub mod extbar;
mod fit;
pub mod fonts;
pub mod icons;
pub mod info;
pub mod memory;
pub mod menu;
pub mod notes;
pub mod osbadge;
pub mod panes;
pub mod settings;
pub mod side;
pub mod site;
pub mod tokens;
pub mod translate;
pub mod wallpaper;

pub use ai::{AiTab, AiView, ChatItem, ConfirmView, ExtDraft, ExtView, PermLevel, PermRow, ToolState};
pub use backdrop::Look;
pub use backdrop::{Backdrop, Desk};
pub use boost::CleanView;
pub use chrome::{Action, ChromeState, ControlsSide, Drawn, Frame, Lamp, Painted, TabLayout, TabView, WindowAction};
pub use command::{AiChoice, AiSetup, Command, HistoryView};
pub use downloads::{DlOp, DlStatus, DownloadView, DownloadsView};
pub use extbar::{ExtBarView, ExtEntryView, ExtNodeView};
pub use info::{InfoButton, InfoCard};
pub use memory::MemoryView;
pub use settings::{AiThemeState, SettingsPage, SettingsView};
pub use site::{LoginMenu, SaveLogin, SiteView};
pub use tokens::Palette;
