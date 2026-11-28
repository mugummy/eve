//! Eve 브라우저 UI (egui).
//!
//! - [`tokens`]: `eve-theme`의 색 토큰 → egui 색과 스타일
//! - [`fonts`]: OS 한글 글꼴을 메모리 매핑으로 불러온다 (파일 내용을 복사하지 않음)
//! - [`icons`]: 선 아이콘 세트 (`docs/design.md` 10.4)
//! - [`chrome`]: 창 버튼, 탭(세로 레일·사이드바·상단 줄), 주소 입력
//!
//! 이 크레이트는 엔진을 모른다. 화면에 그릴 정보([`chrome::Frame`])를 받고,
//! 사용자가 한 일([`chrome::Action`])과 웹 페이지를 놓을 영역을 돌려줄 뿐이다.

pub mod chrome;
pub mod fonts;
pub mod icons;
pub mod tokens;

pub use chrome::{Action, ChromeState, ControlsSide, Frame, Lamp, TabLayout, TabView, WindowAction};
pub use tokens::Palette;
