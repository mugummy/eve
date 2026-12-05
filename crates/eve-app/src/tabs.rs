//! 탭: 깨어 있으면 엔진 페이지가 있고, 잠들면 주소·제목·썸네일·스크롤 위치만 남는다 (`docs/architecture.md` 3장).
//!
//! - 탭을 떠날 때 마지막 화면을 작은 JPEG(가로 480px)로 저장한다. 숨긴 페이지는 다시 그려지지 않으므로
//!   보이는 동안 찍어 둬야 한다
//! - 깨우면 썸네일을 먼저 보여 주고 그 뒤에서 다시 불러온 다음, 스크롤 위치를 되돌린다
//! - 소리를 재생 중이거나 입력을 고치는 중인 탭은 재우지 않는다 (주기적으로 페이지에 물어본다)

use eve_engine::PageId;
use eve_lifecycle::Guards;

use crate::window::PageState;

pub type TabId = eve_lifecycle::TabId;

/// 썸네일 가로 크기
pub const THUMB_W: u32 = 480;

pub struct Tab {
    pub id: TabId,
    /// 없으면 잠든 탭
    pub page: Option<PageId>,
    /// 잠든 탭의 주소·제목 (깨어 있는 동안에는 `refresh_from`으로 페이지 상태에서 옮겨 둔다)
    pub url: String,
    pub title: String,
    /// 마지막 화면 (JPEG)
    pub thumb: Option<Vec<u8>>,
    pub thumb_tex: Option<egui::TextureHandle>,
    pub scroll: (i32, i32),
    /// 깨우는 중: 다 불러올 때까지 썸네일을 덮어 보여 주고, 다 불러오면 스크롤을 되돌린다
    pub waking: bool,
    /// 마지막으로 물어본 보호 조건
    pub guard: Probe,
    /// OS 엔진 탭이다 (깨우면 OS 엔진으로, 세션에도 남는다)
    pub os_want: bool,
    /// OS 엔진 웹뷰가 떠 있다 (`Browser::os_views`에 있다)
    pub os_live: bool,
    /// 탭 쌓기 번호 (공간의 쌓기 목록). 같은 쌓기의 탭은 늘 붙어 있다
    pub stack: Option<u32>,
    /// 사용자가 크롬 엔진으로 되돌렸다: 이 탭은 다시 자동으로 바꾸지 않는다
    pub no_auto_os: bool,
}

impl Tab {
    pub fn awake(id: TabId, page: PageId) -> Self {
        let mut t = Tab::asleep(id, String::new(), String::new());
        t.page = Some(page);
        t
    }

    pub fn asleep(id: TabId, url: String, title: String) -> Self {
        Tab {
            id,
            page: None,
            url,
            title,
            thumb: None,
            thumb_tex: None,
            scroll: (0, 0),
            waking: false,
            guard: Probe::default(),
            os_want: false,
            os_live: false,
            no_auto_os: false,
            stack: None,
        }
    }

    pub fn is_asleep(&self) -> bool {
        self.page.is_none() && !self.os_live
    }

    /// 페이지 상태의 주소·제목을 옮겨 둔다 (빈 값은 옮기지 않는다: 불러오기 전)
    pub fn refresh_from(&mut self, s: &PageState) {
        if !s.url.is_empty() {
            self.url = s.url.clone();
        }
        if !s.title.is_empty() {
            self.title = s.title.clone();
        }
    }

    pub fn url_or_blank(&self) -> String {
        if self.url.is_empty() { "about:blank".into() } else { self.url.clone() }
    }

    pub fn is_blank(&self) -> bool {
        self.url.is_empty() || self.url == "about:blank"
    }

    /// 보관함에 넣을 것 (OS 엔진 탭이면 꺼낼 때도 OS 엔진으로). 빈 탭은 `None`
    pub fn archived(&self, at: u64) -> Option<crate::settings::SavedTab> {
        (!self.is_blank()).then(|| crate::settings::SavedTab {
            url: self.url.clone(),
            title: self.title.clone(),
            at,
            os: self.os_want || self.os_live,
            stack: None,
        })
    }
}

/// 페이지에 물어본 결과
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub audio: bool,
    /// 영상 재생 중 (소리를 꺼도)
    pub video: bool,
    pub form: bool,
    pub scroll: (i32, i32),
    /// JS 메모리 (바이트, `performance.memory.usedJSHeapSize`, 크롬이 개인정보 보호로 뭉갠 값). 메모리 창의 탭별 값
    pub heap: u64,
}

/// 재우면 안 되는 이유: 소리·전체 화면 중(엔진이 알림), 입력을 고침·소리(페이지가 알려 줌), 고정
pub fn guards_of(s: &PageState, p: &Probe, pinned: bool) -> Guards {
    Guards {
        playing_audio: s.audio || p.audio,
        playing_video: p.video,
        sharing_screen: s.fullscreen,
        form_dirty: p.form,
        pinned_awake: pinned,
    }
}

/// 소리가 나는 탭 (탭에 소리 아이콘): 엔진이 알린 소리, 또는 페이지 물음의 소리
pub fn audible(s: &PageState, p: Option<&Probe>) -> bool {
    s.audio || p.is_some_and(|p| p.audio)
}

/// 소리 재생 중인지, 입력을 고쳤는지, 스크롤 위치, JS 메모리. 결과는 "1,0,0,1200,52428800" 같은 글자
pub const PROBE_JS: &str = "(function(){try{\
var a=[].slice.call(document.querySelectorAll('audio,video')).some(function(m){return !m.paused&&!m.muted&&m.currentTime>0});\
var f=[].slice.call(document.querySelectorAll('input,textarea')).some(function(e){\
return e.type!=='hidden'&&e.type!=='submit'&&e.type!=='button'&&e.type!=='checkbox'&&e.type!=='radio'&&e.value!==e.defaultValue});\
var m=(performance.memory&&performance.memory.usedJSHeapSize)||0;\
var v=[].slice.call(document.querySelectorAll('video')).some(function(x){return !x.paused&&x.currentTime>0});\
return [a?1:0,f?1:0,Math.round(window.scrollX),Math.round(window.scrollY),m,v?1:0].join(',');\
}catch(e){return '0,0,0,0,0,0'}})()";

pub fn parse_probe(s: &str) -> Option<Probe> {
    let v: Vec<i64> = s.trim().trim_matches('"').split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    // 예전 형식(4·5개)이면 JS 메모리·영상은 0
    let (a, f, x, y, m, vid) = match v[..] {
        [a, f, x, y] => (a, f, x, y, 0, 0),
        [a, f, x, y, m] => (a, f, x, y, m, 0),
        [a, f, x, y, m, vid] => (a, f, x, y, m, vid),
        _ => return None,
    };
    Some(Probe {
        audio: a == 1,
        video: vid == 1,
        form: f == 1,
        scroll: (x.clamp(0, 1 << 24) as i32, y.clamp(0, 1 << 24) as i32),
        heap: m.max(0) as u64,
    })
}

/// 깨운 뒤 스크롤 되돌리기
pub fn scroll_js(scroll: (i32, i32)) -> String {
    format!("window.scrollTo({}, {})", scroll.0, scroll.1)
}

/// 화면을 가로 480px JPEG로. 빈 화면(한 가지 색)은 저장하지 않는다
pub fn encode_thumb(img: &image::RgbaImage) -> Option<Vec<u8>> {
    if img.width() == 0 || img.height() == 0 {
        return None;
    }
    let first = img.get_pixel(0, 0);
    let step = (img.width() * img.height() / 997).max(1);
    let uniform = img.pixels().step_by(step as usize).all(|p| p == first);
    if uniform {
        return None;
    }
    let small = image::imageops::thumbnail(img, THUMB_W.min(img.width()), {
        let h = (img.height() as u64 * THUMB_W.min(img.width()) as u64 / img.width() as u64) as u32;
        h.max(1)
    });
    let rgb = image::DynamicImage::ImageRgba8(small).to_rgb8();
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 72);
    enc.encode_image(&rgb).ok()?;
    Some(out)
}

pub fn decode_thumb(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

/// `from`번을 `to`번 자리로 옮기고, 지금 탭(`active`)의 새 번호를 돌려준다. 범위 밖이면 그대로
pub fn move_item<T>(v: &mut Vec<T>, from: usize, to: usize, active: usize) -> usize {
    if from >= v.len() || to >= v.len() || from == to {
        return active;
    }
    let x = v.remove(from);
    v.insert(to, x);
    if active == from {
        to
    } else if from < active && active <= to {
        active - 1
    } else if to <= active && active < from {
        active + 1
    } else {
        active
    }
}

/// 쌓기를 바로잡는다: 쌓기마다 처음 붙어 있는 무리만 남기고(떨어진 구성은 풀고), 하나만 남은 쌓기는 푼다
pub fn fix_stacks(ids: &mut [Option<u32>]) {
    let mut seen: Vec<u32> = Vec::new();
    let mut i = 0;
    while i < ids.len() {
        let Some(id) = ids[i] else {
            i += 1;
            continue;
        };
        let end = (i..ids.len()).find(|&k| ids[k] != Some(id)).unwrap_or(ids.len());
        if seen.contains(&id) || end - i < 2 {
            ids[i..end].iter_mut().for_each(|x| *x = None);
        } else {
            seen.push(id);
        }
        i = end;
    }
}

/// `pick`을 `ids`에서 빼고, 같은 쌓기 `id`의 마지막 구성 뒤(없으면 `fallback` 앞)에 넣은 새 순서
fn order_with(ids: &[Option<u32>], pick: usize, id: u32, anchor: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..ids.len()).filter(|&k| k != pick).collect();
    // anchor가 든 무리의 끝
    let at = order.iter().position(|&k| k == anchor).unwrap_or(order.len().saturating_sub(1));
    let mut end = at;
    while end + 1 < order.len() && ids[order[end + 1]] == Some(id) {
        end += 1;
    }
    order.insert((end + 1).min(order.len()), pick);
    order
}

fn reorder(ids: &mut [Option<u32>], order: &[usize], active: usize) -> usize {
    let old = ids.to_vec();
    for (k, &o) in order.iter().enumerate() {
        ids[k] = old[o];
    }
    order.iter().position(|&o| o == active).unwrap_or(active)
}

/// `from` 탭을 `onto` 탭과 쌓는다 (`onto`가 쌓기가 아니면 새 쌓기 `new_id`). `from`은 그 쌓기의 끝으로 간다.
/// 돌려주는 것: 옛 번호의 새 순서, 지금 탭의 새 번호
pub fn stack_onto(
    ids: &mut [Option<u32>],
    from: usize,
    onto: usize,
    new_id: u32,
    active: usize,
) -> (Vec<usize>, usize) {
    if from >= ids.len() || onto >= ids.len() || from == onto {
        return ((0..ids.len()).collect(), active);
    }
    let id = ids[onto].unwrap_or(new_id);
    ids[onto] = Some(id);
    ids[from] = Some(id);
    let order = order_with(ids, from, id, onto);
    let active = reorder(ids, &order, active);
    fix_stacks(ids);
    (order, active)
}

/// 탭 `i`를 쌓기에서 빼고 쌓기 바로 뒤로 옮긴다
pub fn unstack(ids: &mut [Option<u32>], i: usize, active: usize) -> (Vec<usize>, usize) {
    let Some(id) = ids.get(i).copied().flatten() else { return ((0..ids.len()).collect(), active) };
    ids[i] = None;
    let anchor = (0..ids.len()).rev().find(|&k| ids[k] == Some(id));
    let order = match anchor {
        Some(a) => order_with(ids, i, id, a),
        None => (0..ids.len()).collect(),
    };
    let active = reorder(ids, &order, active);
    fix_stacks(ids);
    (order, active)
}

/// 끌어 옮긴 뒤: 쌓기 한가운데에 놓였으면 그 쌓기에 들고, 자기 쌓기에서 떨어졌으면 빠진다
pub fn after_move(ids: &mut [Option<u32>], to: usize) {
    let left = to.checked_sub(1).and_then(|k| ids.get(k).copied().flatten());
    let right = ids.get(to + 1).copied().flatten();
    if left.is_some() && left == right {
        ids[to] = left;
    } else if ids[to].is_some() && ids[to] != left && ids[to] != right {
        ids[to] = None;
    }
    fix_stacks(ids);
}

/// `order`(옛 번호의 새 순서)대로 줄을 다시 세운다
/// 저장한 배치를 열 때 칸마다 쓸 탭: 같은 주소의 탭이 있으면 그 번호 (한 탭은 한 칸에만), 없으면 None (새로 연다)
pub fn layout_slots(open: &[&str], wanted: &[String]) -> Vec<Option<usize>> {
    let mut used = vec![false; open.len()];
    wanted
        .iter()
        .map(|w| {
            let k = open.iter().enumerate().position(|(k, u)| !used[k] && *u == w)?;
            used[k] = true;
            Some(k)
        })
        .collect()
}

pub fn apply_order<T>(v: &mut Vec<T>, order: &[usize]) {
    if order.len() != v.len() {
        return;
    }
    let mut old: Vec<Option<T>> = v.drain(..).map(Some).collect();
    for &o in order {
        if let Some(x) = old[o].take() {
            v.push(x);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn layout_reuses_open_tabs() {
        let open = ["https://a.test/", "https://b.test/", "https://a.test/"];
        let want = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(layout_slots(&open, &want(&["https://b.test/", "https://c.test/"])), [Some(1), None]);
        // 같은 주소가 두 칸이면 열린 탭 둘을 쓰고, 모자라면 새로
        assert_eq!(
            layout_slots(&open, &want(&["https://a.test/", "https://a.test/", "https://a.test/"])),
            [Some(0), Some(2), None]
        );
    }

    #[test]
    fn moving_into_a_stack_joins_it() {
        let mut ids = vec![Some(2), None, Some(2), None];
        // 쌓기 [0,1?] 사이에 놓인 1번은 쌓기 2에 든다
        after_move(&mut ids, 1);
        assert_eq!(ids, [Some(2), Some(2), Some(2), None]);
        let mut ids = vec![None, Some(2), Some(2), Some(2)];
        after_move(&mut ids, 0);
        assert_eq!(ids, [None, Some(2), Some(2), Some(2)], "쌓기 밖 탭은 그대로");
        let mut ids = vec![Some(2), None, Some(2), Some(2)];
        after_move(&mut ids, 0);
        assert_eq!(ids, [None, None, Some(2), Some(2)], "쌓기에서 떨어져 나가면 빠진다");
        let mut v = vec!['a', 'b', 'c'];
        apply_order(&mut v, &[2, 0, 1]);
        assert_eq!(v, ['c', 'a', 'b']);
    }

    #[test]
    fn stacks_stay_together_and_singletons_dissolve() {
        let mut v = vec![Some(1), Some(1), None, Some(1), Some(2), Some(2), Some(3)];
        fix_stacks(&mut v);
        assert_eq!(v, [Some(1), Some(1), None, None, Some(2), Some(2), None], "떨어진 구성·혼자 남은 쌓기는 풀린다");
    }

    #[test]
    fn stacking_moves_next_to_the_target() {
        // [a, b, c(s5), d(s5), e]: a를 d에 쌓으면 a는 d 뒤로 가서 쌓기 5에 든다
        let mut ids = vec![None, None, Some(5), Some(5), None];
        let (order, active) = stack_onto(&mut ids, 0, 3, 9, 0);
        assert_eq!(order, [1, 2, 3, 0, 4], "옛 번호의 새 순서");
        assert_eq!(ids, [None, Some(5), Some(5), Some(5), None]);
        assert_eq!(active, 3, "지금 탭도 따라간다");
        // 쌓기가 아닌 탭에 쌓으면 새 쌓기 (new_id)
        let mut ids = vec![None, None, None];
        let (order, _) = stack_onto(&mut ids, 2, 0, 9, 1);
        assert_eq!(order, [0, 2, 1]);
        assert_eq!(ids, [Some(9), Some(9), None]);
    }

    #[test]
    fn unstacking_moves_out_of_the_run() {
        let mut ids = vec![Some(4), Some(4), Some(4), None];
        let (order, active) = unstack(&mut ids, 0, 0);
        assert_eq!(order, [1, 2, 0, 3], "쌓기 뒤로 나간다");
        assert_eq!(ids, [Some(4), Some(4), None, None]);
        assert_eq!(active, 2);
    }

    #[test]
    fn moving_keeps_the_active_tab() {
        let mut v = vec!['a', 'b', 'c', 'd'];
        assert_eq!(move_item(&mut v, 0, 2, 0), 2, "옮긴 탭이 지금 탭");
        assert_eq!(v, ['b', 'c', 'a', 'd']);
        let mut v = vec!['a', 'b', 'c', 'd'];
        assert_eq!(move_item(&mut v, 3, 0, 1), 2, "지금 탭이 한 칸 밀림");
        assert_eq!(v, ['d', 'a', 'b', 'c']);
        let mut v = vec!['a', 'b', 'c'];
        assert_eq!(move_item(&mut v, 0, 2, 2), 1, "지금 탭이 한 칸 당겨짐");
        let mut v = vec!['a', 'b'];
        assert_eq!(move_item(&mut v, 0, 9, 0), 0, "범위 밖은 그대로");
        assert_eq!(v, ['a', 'b']);
    }

    #[test]
    fn os_engine_tab_is_not_asleep() {
        let mut t = Tab::asleep(1, "https://www.netflix.com/".into(), String::new());
        assert!(t.is_asleep());
        t.os_live = true;
        assert!(!t.is_asleep());
    }

    use super::*;

    #[test]
    fn archiving_an_os_engine_tab_keeps_its_engine() {
        let mut t = Tab::asleep(1, "https://www.netflix.com/".into(), "넷플릭스".into());
        t.os_live = true;
        let a = t.archived(17).unwrap();
        assert!(a.os && a.at == 17 && a.url == "https://www.netflix.com/");
        let plain = Tab::asleep(2, "https://a.test/".into(), "A".into());
        assert!(!plain.archived(1).unwrap().os);
        assert!(Tab::asleep(3, "about:blank".into(), String::new()).archived(1).is_none());
    }

    #[test]
    fn probe_reads_muted_video_playback() {
        let p = parse_probe("0,0,0,0,0,1").unwrap();
        assert!(p.video && !p.audio);
        assert!(!parse_probe("0,0,0,0,0").unwrap().video, "예전 형식은 영상 없음");
        assert!(guards_of(&PageState::default(), &p, false).playing_video);
        assert!(PROBE_JS.contains("querySelectorAll('video')"));
    }

    #[test]
    fn background_sound_shows_on_the_tab() {
        let s = PageState { audio: true, ..Default::default() };
        assert!(audible(&s, None));
        assert!(!audible(&PageState::default(), None));
        let p = parse_probe("1,0,0,0,0,0").unwrap();
        assert!(audible(&PageState::default(), Some(&p)));
    }
    use crate::window::PageState;

    #[test]
    fn probe_parsing() {
        assert_eq!(
            parse_probe("1,0,0,1200"),
            Some(Probe { audio: true, form: false, scroll: (0, 1200), heap: 0, video: false })
        );
        assert_eq!(
            parse_probe("\"0,1,5,6\""),
            Some(Probe { audio: false, form: true, scroll: (5, 6), heap: 0, video: false })
        );
        assert_eq!(
            parse_probe("0,0,-3,99999999999"),
            Some(Probe { audio: false, form: false, scroll: (0, 1 << 24), heap: 0, video: false })
        );
        assert_eq!(parse_probe("oops"), None);
        assert_eq!(parse_probe("1,2,3"), None);
    }

    #[test]
    fn probe_parsing_reads_heap() {
        assert_eq!(parse_probe("1,0,0,1200,52428800").map(|p| p.heap), Some(52_428_800));
        assert_eq!(parse_probe("0,0,0,0,-5").map(|p| p.heap), Some(0));
        assert!(PROBE_JS.contains("usedJSHeapSize"));
    }

    #[test]
    fn audio_or_fullscreen_tab_is_never_slept() {
        let mut s = PageState::default();
        let p = Probe::default();
        assert!(!guards_of(&s, &p, false).any());
        s.audio = true;
        assert!(guards_of(&s, &p, false).playing_audio);
        s.audio = false;
        s.fullscreen = true;
        assert!(guards_of(&s, &p, false).any(), "전체 화면");
        s.fullscreen = false;
        assert!(
            guards_of(&s, &Probe { audio: true, ..Probe::default() }, false).playing_audio,
            "페이지가 알려 준 소리"
        );
        assert!(guards_of(&s, &Probe { form: true, ..Probe::default() }, false).form_dirty);
        assert!(guards_of(&s, &p, true).pinned_awake);
    }

    #[test]
    fn thumbnail_round_trip() {
        let mut img = image::RgbaImage::new(1280, 800);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]);
        }
        let jpg = encode_thumb(&img).expect("썸네일");
        assert!(jpg.len() < 120_000, "작아야 한다: {}", jpg.len());
        let back = decode_thumb(&jpg).expect("읽기");
        assert_eq!(back.size, [480, 300]);
    }

    #[test]
    fn blank_screens_are_not_saved() {
        let img = image::RgbaImage::from_pixel(640, 400, image::Rgba([255, 255, 255, 255]));
        assert!(encode_thumb(&img).is_none());
    }
}
