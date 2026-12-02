//! 영상 조작: 페이지의 `<video>`에 보내는 짧은 스크립트 (재생·건너뛰기·속도·음량). 단축키(`window/input.rs`)가 쓴다.
//! 조작 대상은 재생 중인 영상, 없으면 화면에서 가장 큰 영상. 영상이 없으면 아무것도 하지 않는다.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaCommand {
    TogglePlay,
    /// 초 (뒤로는 음수)
    Seek(f64),
    /// 배 단위 (0.25씩)
    RateStep(f64),
    /// 음량 단위 (0.1 = 10%)
    VolumeStep(f64),
    TogglePip,
}

/// 재생 속도 범위 (배)
pub const RATE_RANGE: (f64, f64) = (0.25, 4.0);
/// 음량 최대 (1.0 = 100%)
pub const VOLUME_MAX: f64 = 3.0;

/// 조작할 영상 `v`를 고른다: 재생 중인 것, 없으면 화면에서 가장 큰 것. `cl`은 범위 제한
const PICK: &str = "function cl(x,lo,hi){return Math.min(hi,Math.max(lo,x))}\
var vs=[].slice.call(document.querySelectorAll('video'));\
var area=function(x){var r=x.getBoundingClientRect();return r.width*r.height};\
var v=vs.filter(function(x){return !x.paused})[0]||vs.sort(function(a,b){return area(b)-area(a)})[0];";

/// 조작할 영상의 화면 위치: `"x,y,w,h,페이지 가로,페이지 세로"` (CSS 픽셀). 영상이 없으면 `""` (화면 속 화면이 쓴다)
pub const VIDEO_RECT_JS: &str = "(function(){var vs=[].slice.call(document.querySelectorAll('video'));\
var area=function(x){var r=x.getBoundingClientRect();return r.width*r.height};\
var v=vs.filter(function(x){return !x.paused})[0]||vs.sort(function(a,b){return area(b)-area(a)})[0];\
if(!v)return '';var r=v.getBoundingClientRect();\
return [r.left,r.top,r.width,r.height,innerWidth,innerHeight].map(Math.round).join(',')})()";

/// 페이지에서 실행할 스크립트. 결과는 상태 줄에 띄울 글 (영상이 없으면 `""`). 화면 속 화면은 앱이 한다 (`None`)
pub fn script(cmd: &MediaCommand) -> Option<String> {
    let body = match *cmd {
        MediaCommand::TogglePlay => "if(v.paused){v.play();return '재생'}v.pause();return '멈춤'".to_string(),
        MediaCommand::Seek(s) => {
            let label = if s >= 0.0 { format!("+{s}초") } else { format!("{s}초") };
            format!("v.currentTime=Math.max(0,v.currentTime+({s}));return '{label}'")
        }
        MediaCommand::RateStep(s) => format!(
            "var r=Math.round(cl(v.playbackRate+({s}),{},{})*100)/100;v.playbackRate=r;return r+'배'",
            RATE_RANGE.0, RATE_RANGE.1
        ),
        // 100%까지는 영상 음량, 넘으면 소리 증폭(GainNode)을 한 번 연결해 그 값으로 (연결한 뒤에는 증폭으로만)
        MediaCommand::VolumeStep(s) => format!(
            "var g=v.__eveGain;var cur=g?g.gain.value:(v.muted?0:v.volume);var n=Math.round(cl(cur+({s}),0,{VOLUME_MAX})*100)/100;\
if(n>1&&!g){{var ctx=new AudioContext();var src=ctx.createMediaElementSource(v);g=ctx.createGain();src.connect(g);g.connect(ctx.destination);v.__eveGain=g;v.volume=1}}\
if(g){{g.gain.value=n}}else{{v.volume=n}}if(n>0)v.muted=false;return '음량 '+Math.round(n*100)+'%'"
        ),
        MediaCommand::TogglePip => return None,
    };
    Some(format!("(function(){{{PICK}if(!v)return '';{body}}})()"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_do_nothing_without_a_video() {
        for c in [
            MediaCommand::TogglePlay,
            MediaCommand::Seek(10.0),
            MediaCommand::RateStep(0.25),
            MediaCommand::VolumeStep(0.1),
        ] {
            let js = script(&c).unwrap();
            assert!(js.contains("if(!v)return ''"), "{js}");
        }
        assert!(script(&MediaCommand::TogglePip).is_none());
    }

    #[test]
    fn script_targets_the_playing_or_largest_video() {
        let js = script(&MediaCommand::TogglePlay).unwrap();
        assert!(js.contains("!x.paused"));
        assert!(js.contains("getBoundingClientRect"));
        assert!(VIDEO_RECT_JS.contains("getBoundingClientRect"));
    }

    #[test]
    fn rate_and_volume_are_clamped() {
        let r = script(&MediaCommand::RateStep(0.25)).unwrap();
        assert!(r.contains("cl(v.playbackRate+(0.25),0.25,4)"), "{r}");
        let v = script(&MediaCommand::VolumeStep(0.1)).unwrap();
        assert!(v.contains("createGain") && v.contains(",0,3)"), "{v}");
    }
}
