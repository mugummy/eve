//! OS에 있는 한글 글꼴을 찾아 egui에 등록한다.
//!
//! 글꼴 파일은 수 MB~수십 MB라서 읽어서 복사하지 않고 **메모리 매핑**한다.
//! 그러면 OS가 필요한 부분만 올리고, 다른 프로그램과 같은 파일 페이지를 공유한다.

use std::fs::File;
use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

/// (경로, 파일 안의 글꼴 번호). 앞에 있을수록 우선한다.
const CANDIDATES: &[(&str, u32)] = &[
    // Windows: 맑은 고딕
    ("C:\\Windows\\Fonts\\malgun.ttf", 0),
    // macOS: Apple SD 산돌고딕 Neo
    ("/System/Library/Fonts/AppleSDGothicNeo.ttc", 0),
    // Linux: Noto Sans CJK (KR은 보통 두 번째 글꼴)
    ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 1),
    ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 1),
    ("/usr/share/fonts/truetype/nanum/NanumGothic.ttf", 0),
];

fn map_static(path: &str) -> Option<&'static [u8]> {
    let file = File::open(path).ok()?;
    // SAFETY: 글꼴 파일은 실행 중에 바뀌지 않는다고 가정한다 (모든 브라우저가 같은 가정을 한다).
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    Some(Box::leak(Box::new(map)))
}

/// 한글 글꼴을 찾으면 그 이름을 돌려준다.
pub fn install(ctx: &egui::Context) -> Option<&'static str> {
    let mut defs = FontDefinitions::default();
    let mut found = None;
    for (path, index) in CANDIDATES {
        if let Some(bytes) = map_static(path) {
            let mut data = FontData::from_static(bytes);
            data.index = *index;
            defs.font_data.insert("system-ko".into(), Arc::new(data));
            // 한글·라틴 모두 OS 글꼴을 먼저 쓰고, 없는 글자는 egui 기본 글꼴로
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                defs.families.entry(family).or_default().insert(0, "system-ko".into());
            }
            found = Some(*path);
            break;
        }
    }
    ctx.set_fonts(defs);
    found
}
