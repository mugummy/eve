//! 받은 파일 열기와 폴더에서 보기: OS의 기본 프로그램에 맡긴다 (새 의존성 없이 OS 명령으로).

use std::path::Path;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

impl Os {
    pub fn this() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

fn text(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// 파일을 기본 프로그램으로 여는 명령
pub fn open_cmd(os: Os, path: &Path) -> (String, Vec<String>) {
    let prog = match os {
        Os::Windows => "explorer",
        Os::Mac => "open",
        Os::Linux => "xdg-open",
    };
    (prog.into(), vec![text(path)])
}

/// 파일 관리자에서 그 파일을 보이는 명령 (Linux는 파일을 고를 표준 방법이 없어 폴더를 연다)
pub fn reveal_cmd(os: Os, path: &Path) -> (String, Vec<String>) {
    match os {
        Os::Windows => ("explorer".into(), vec![format!("/select,{}", text(path))]),
        Os::Mac => ("open".into(), vec!["-R".into(), text(path)]),
        Os::Linux => ("xdg-open".into(), vec![text(path.parent().unwrap_or(path))]),
    }
}

/// 웹 주소를 기본 브라우저로 여는 명령. http(s) 주소만 (파일·프로그램을 열지 않게)
pub fn url_cmd(os: Os, url: &str) -> Option<(String, Vec<String>)> {
    let u = url::Url::parse(url).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let (prog, _) = open_cmd(os, Path::new(""));
    Some((prog, vec![u.to_string()]))
}

fn spawn((prog, args): (String, Vec<String>)) -> std::io::Result<()> {
    // 브라우저는 기다리지 않는다. 끝난 프로세스가 좀비로 남지 않게 다른 스레드에서 거둔다
    let mut child = Command::new(prog).args(args).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn open(path: &Path) -> std::io::Result<()> {
    spawn(open_cmd(Os::this(), path))
}

/// 기본 브라우저로 연다 (저작권 보호 영상을 Eve에서 재생할 수 없을 때)
pub fn open_url(url: &str) -> std::io::Result<()> {
    let cmd = url_cmd(Os::this(), url).ok_or_else(|| std::io::Error::other("웹 주소가 아닙니다"))?;
    spawn(cmd)
}

pub fn reveal(path: &Path) -> std::io::Result<()> {
    spawn(reveal_cmd(Os::this(), path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_web_addresses_in_default_browser() {
        assert_eq!(
            url_cmd(Os::Windows, "https://www.netflix.com/"),
            Some(("explorer".into(), s(&["https://www.netflix.com/"])))
        );
        assert_eq!(url_cmd(Os::Mac, "http://a.test/x").map(|c| c.0), Some("open".into()));
        assert_eq!(url_cmd(Os::Linux, "file:///etc/passwd"), None);
        assert_eq!(url_cmd(Os::Linux, "-a calc"), None);
        assert_eq!(url_cmd(Os::Linux, "about:blank"), None);
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn commands_per_os() {
        let p = Path::new("/dl/a b.pdf");
        assert_eq!(open_cmd(Os::Windows, p), ("explorer".into(), s(&["/dl/a b.pdf"])));
        assert_eq!(reveal_cmd(Os::Windows, p), ("explorer".into(), s(&["/select,/dl/a b.pdf"])));
        assert_eq!(open_cmd(Os::Mac, p), ("open".into(), s(&["/dl/a b.pdf"])));
        assert_eq!(reveal_cmd(Os::Mac, p), ("open".into(), s(&["-R", "/dl/a b.pdf"])));
        assert_eq!(open_cmd(Os::Linux, p), ("xdg-open".into(), s(&["/dl/a b.pdf"])));
        assert_eq!(reveal_cmd(Os::Linux, p), ("xdg-open".into(), s(&["/dl"])));
        // 폴더 자체를 보이면 그 폴더를 연다
        assert_eq!(reveal_cmd(Os::Linux, Path::new("/")), ("xdg-open".into(), s(&["/"])));
    }
}
