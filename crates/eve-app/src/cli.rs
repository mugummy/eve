use std::path::PathBuf;

use eve_engine::normalize_url;

pub const USAGE: &str = "사용법:
  eve [주소]                              창을 열고 페이지를 보여줍니다
  eve --screenshot <파일.png> [옵션] <주소>  창 없이 페이지를 그려 PNG로 저장합니다
  eve --measure [옵션] <주소>               창 없이 페이지를 열고 프로세스별 메모리를 잽니다
  eve --smoke <주소>                        창을 열어 페이지가 그려지는지 확인하고 끝냅니다 (시험용)
  eve --video <주소>                        창을 열어 측정 페이지가 끝났다고 알릴 때까지 둡니다 (영상 측정용)
  eve --os-probe                            OS 엔진(WebView2·WKWebView)이 지원하는 영상 저작권 보호(DRM)를 확인합니다

옵션:
  --size <가로>x<세로>    렌더링 크기 (기본 1280x800)
  --timeout <초>          페이지를 기다리는 최대 시간 (기본 30)
  --profile <폴더>        설정·세션·기록을 저장할 폴더 (기본: OS 설정 폴더)
  --version               버전을 보여줍니다";

#[derive(Debug, PartialEq)]
pub enum Command {
    /// 주소가 없으면 지난 세션을 이어서 연다
    Window {
        url: Option<String>,
    },
    Screenshot {
        url: String,
        out: PathBuf,
    },
    Measure {
        url: String,
    },
    /// 창을 열어 페이지가 그려지는지 보고 끝낸다 (CI)
    Smoke {
        url: String,
    },
    /// 창을 열어 측정 페이지가 제목으로 끝났다고 알릴 때까지 둔다 (tools/bench/compare.py: 실제 앱의 영상 재생)
    Video {
        url: String,
    },
    /// OS 엔진이 지원하는 DRM을 확인하고 끝낸다 (CI)
    OsProbe,
    Help,
    Version,
}

#[derive(Debug, PartialEq)]
pub struct Args {
    pub command: Command,
    pub size: (u32, u32),
    pub timeout_secs: u64,
    pub profile: Option<PathBuf>,
}

/// 열 탭이 없을 때: 새 탭 (대시보드)
pub const DEFAULT_URL: &str = "about:blank";

/// 0.1.0(Servo)에만 있던 옵션: 알려 주고 끝낸다
const REMOVED: &[&str] = &["--single-process", "--lean", "--report"];

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut it = args.into_iter();
    let (mut screenshot, mut measure, mut help, mut smoke, mut video) = (None, false, false, false, false);
    let (mut version, mut os_probe) = (false, false);
    let (mut size, mut timeout_secs) = ((1280, 800), 30);
    let mut url = None;
    let mut profile = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => help = true,
            "-V" | "--version" => version = true,
            "--screenshot" => {
                screenshot = Some(PathBuf::from(it.next().ok_or("--screenshot 뒤에 저장할 파일 이름이 필요합니다")?))
            }
            "--measure" => measure = true,
            "--smoke" => smoke = true,
            "--video" => video = true,
            "--os-probe" => os_probe = true,
            s if REMOVED.contains(&s) => return Err(format!("{s}는 예전 엔진(Servo)의 옵션이라 더는 없습니다")),
            "--profile" => profile = Some(PathBuf::from(it.next().ok_or("--profile 뒤에 폴더가 필요합니다")?)),
            "--size" => {
                let v = it.next().ok_or("--size 뒤에 1280x800 같은 크기가 필요합니다")?;
                let (w, h) = v.split_once('x').ok_or(format!("크기 형식이 잘못됐습니다: {v}"))?;
                size = (
                    w.parse().map_err(|_| format!("가로 크기가 잘못됐습니다: {w}"))?,
                    h.parse().map_err(|_| format!("세로 크기가 잘못됐습니다: {h}"))?,
                );
                if size.0 == 0 || size.1 == 0 || size.0 > 8192 || size.1 > 8192 {
                    return Err(format!("크기는 1~8192 사이여야 합니다: {v}"));
                }
            }
            "--timeout" => {
                let v = it.next().ok_or("--timeout 뒤에 초가 필요합니다")?;
                timeout_secs = v.parse().map_err(|_| format!("시간이 잘못됐습니다: {v}"))?;
            }
            s if s.starts_with("--") => return Err(format!("모르는 옵션입니다: {s}")),
            _ if url.is_some() => return Err(format!("주소는 하나만 줄 수 있습니다: {a}")),
            _ => url = Some(normalize_url(&a).map_err(|e| e.to_string())?),
        }
    }
    let command = if help {
        Command::Help
    } else if version {
        Command::Version
    } else if os_probe {
        if url.is_some() || smoke || video || measure || screenshot.is_some() {
            return Err("--os-probe는 주소나 다른 모드와 함께 쓸 수 없습니다".into());
        }
        Command::OsProbe
    } else if let Some(out) = screenshot {
        Command::Screenshot { url: url.ok_or("--screenshot에는 주소가 필요합니다")?, out }
    } else if measure {
        Command::Measure { url: url.ok_or("--measure에는 주소가 필요합니다")? }
    } else if video {
        Command::Video { url: url.ok_or("--video에는 주소가 필요합니다")? }
    } else if smoke {
        Command::Smoke { url: url.ok_or("--smoke에는 주소가 필요합니다")? }
    } else {
        Command::Window { url }
    };
    Ok(Args { command, size, timeout_secs, profile })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Args, String> {
        parse(s.split_whitespace().map(String::from))
    }

    #[test]
    fn video_mode_opens_a_window_on_the_page() {
        assert_eq!(
            p("--video http://127.0.0.1:1/video.html").unwrap().command,
            Command::Video { url: "http://127.0.0.1:1/video.html".into() }
        );
        assert!(p("--video").is_err());
    }

    #[test]
    fn window_is_default() {
        assert_eq!(p("").unwrap().command, Command::Window { url: None });
        assert_eq!(p("example.com").unwrap().command, Command::Window { url: Some("https://example.com".into()) });
        assert_eq!(p("--profile /tmp/x").unwrap().profile, Some(PathBuf::from("/tmp/x")));
    }

    #[test]
    fn screenshot_with_options() {
        let a = p("--screenshot a.png --size 800x600 --timeout 5 file:///x.html").unwrap();
        assert_eq!(a.command, Command::Screenshot { url: "file:///x.html".into(), out: "a.png".into() });
        assert_eq!((a.size, a.timeout_secs), ((800, 600), 5));
        assert_eq!(p("--smoke file:///x.html").unwrap().command, Command::Smoke { url: "file:///x.html".into() });
        assert!(p("--smoke").is_err());
    }

    #[test]
    fn os_probe_takes_no_address() {
        assert_eq!(p("--os-probe").unwrap().command, Command::OsProbe);
        assert_eq!(p("--os-probe --profile /tmp/x").unwrap().profile, Some(PathBuf::from("/tmp/x")));
        assert!(p("--os-probe a.com").is_err());
        assert!(p("--os-probe --smoke a.com").is_err());
    }

    #[test]
    fn removed_servo_flags_are_errors() {
        for f in ["--lean", "--single-process", "--report"] {
            let e = p(&format!("{f} a.com")).unwrap_err();
            assert!(e.contains(f) && e.contains("Servo"), "{e}");
        }
    }

    #[test]
    fn reports_bad_input() {
        assert!(p("--screenshot a.png").is_err());
        assert!(p("--size 0x10 a.com").is_err());
        assert!(p("--bogus").is_err());
        assert_eq!(p("--version").unwrap().command, Command::Version);
        assert!(p("a.com b.com").is_err());
    }
}
