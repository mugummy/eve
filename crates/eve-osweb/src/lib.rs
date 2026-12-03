//! OS 엔진 탭.
//!
//! 크롬 엔진(CEF)에는 저작권 보호 영상(DRM)의 서명이 없어 넷플릭스 같은 곳은 재생을 거부한다.
//! 그런 탭만 OS 내장 엔진(Windows WebView2·macOS WKWebView)으로 연다: 애플·마이크로소프트가 재생 허가를 가진 엔진이라
//! 돈 들이지 않고 합법적으로 재생된다. 웹뷰는 Eve 창 안의 자식 창으로, 페이지 자리에 놓는다.
//!
//! - [`sites`] — 자동으로 OS 엔진으로 여는 사이트
//! - [`layout`] — 떠 있는 UI를 비켜 줄 자리 (자식 창은 Eve가 그린 UI 위에 올라오므로)
//! - [`probe`] — OS 엔진이 어떤 DRM을 지원하는지 묻는 시험 페이지
//! - [`view`] — 웹뷰 (Windows·macOS만)

pub mod layout;
pub mod probe;
pub mod sites;
pub mod view;

pub use layout::{Rect, carve};
pub use view::{OsEvent, OsView, OsWeb, engine_name, supported};
