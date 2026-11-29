//! Eve 자동 업데이트 (`docs/phase6.md`).
//!
//! 1. [`check`]: GitHub 릴리스 API에서 최신 릴리스를 읽고 지금 버전보다 새것인지 본다
//! 2. [`download_verified`]: `SHA256SUMS`와 그 서명 `SHA256SUMS.sig`(Ed25519, 16진수)를 받아
//!    **앱에 넣어 둔 공개 키로 서명을 확인**하고, 설치 파일을 받아 SHA-256이 목록과 같은지 본다.
//!    하나라도 어긋나면 파일을 쓰지 않는다
//! 3. [`launch`]: OS에 맞게 설치를 시작한다 (Windows: 설치 프로그램을 조용히, macOS: dmg 열기)
//!
//! 공개 키는 빌드할 때 `EVE_UPDATE_PUBKEY`(16진수 32바이트)로 넣는다. 없으면 자동 설치는 하지 않고
//! 릴리스 페이지만 알려 준다 ([`can_install`]).

use std::path::{Path, PathBuf};
use std::time::Duration;

use aws_lc_rs::{digest, signature};
use serde_json::Value;

/// 이 저장소의 최신 릴리스 API
pub const LATEST_URL: &str = "https://api.github.com/repos/mugummy/eve/releases/latest";
/// 설치 파일 최대 크기
const MAX_ASSET: usize = 400 * 1024 * 1024;

/// 빌드할 때 넣은 업데이트 서명 공개 키 (없으면 자동 설치를 하지 않는다)
pub fn public_key() -> Option<[u8; 32]> {
    let hex = option_env!("EVE_UPDATE_PUBKEY")?;
    let v = from_hex(hex.trim())?;
    v.try_into().ok()
}

pub fn can_install() -> bool {
    public_key().is_some() && installer_kind().is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// "v1.2.3", "1.2.3", "1.2.3-beta" (뒤의 꼬리는 무시)
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim().trim_start_matches('v');
        let core = s.split(['-', '+']).next()?;
        let mut it = core.split('.').map(|p| p.parse::<u32>());
        let v = Version(it.next()?.ok()?, it.next().unwrap_or(Ok(0)).ok()?, it.next().unwrap_or(Ok(0)).ok()?);
        Some(v)
    }

    pub fn current() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// 릴리스 설명 (바뀐 점)
    pub notes: String,
    /// 릴리스 페이지
    pub page: String,
    pub assets: Vec<Asset>,
}

/// GitHub 릴리스 JSON 하나. 초안·사전 공개는 건너뛴다
pub fn parse_release(v: &Value) -> Option<Release> {
    if v.get("draft").and_then(Value::as_bool).unwrap_or(false)
        || v.get("prerelease").and_then(Value::as_bool).unwrap_or(false)
    {
        return None;
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let version = Version::parse(&s("tag_name"))?;
    let assets = v
        .get("assets")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    Some(Asset {
                        name: x.get("name")?.as_str()?.to_string(),
                        url: x.get("browser_download_url")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Release { version, notes: s("body"), page: s("html_url"), assets })
}

/// 어떤 설치 파일을 쓰나 (이 OS에서)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallerKind {
    /// Windows 설치 프로그램 (`-windows-x64-setup.exe`)
    WindowsSetup,
    /// macOS 디스크 이미지 (`-macos-arm64.dmg`)
    MacDmg,
}

impl InstallerKind {
    pub fn suffix(self) -> &'static str {
        match self {
            InstallerKind::WindowsSetup => "-windows-x64-setup.exe",
            InstallerKind::MacDmg => "-macos-arm64.dmg",
        }
    }
}

pub fn installer_kind() -> Option<InstallerKind> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some(InstallerKind::WindowsSetup)
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(InstallerKind::MacDmg)
    } else {
        None
    }
}

impl Release {
    pub fn asset(&self, kind: InstallerKind) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name.ends_with(kind.suffix()))
    }

    fn named(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }

    /// 바뀐 점의 첫 줄 (알림 카드용)
    pub fn summary(&self) -> String {
        self.notes
            .lines()
            .map(|l| l.trim().trim_start_matches(['#', '-', '*', ' ']))
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .chars()
            .take(80)
            .collect()
    }
}

/// 최신 릴리스가 지금보다 새로우면 돌려준다. 저장소가 비공개이거나 릴리스가 없으면 `Ok(None)`
pub fn check(url: &str, current: Version) -> Result<Option<Release>, String> {
    let req = eve_net::Request::get(url, Duration::from_secs(20)).header("accept", "application/vnd.github+json");
    let mut buf = Vec::new();
    match eve_net::send(req, |c| {
        buf.extend_from_slice(c);
        buf.len() < 4 * 1024 * 1024
    }) {
        Ok(()) => {}
        Err(eve_net::NetError::Status { status: 404, .. }) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    }
    let v: Value = serde_json::from_slice(&buf).map_err(|e| format!("릴리스 정보 해석: {e}"))?;
    Ok(parse_release(&v).filter(|r| r.version > current))
}

pub fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn from_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// `SHA256SUMS` 한 줄: `<16진수>  <파일 이름>` (가운데 `*`가 붙어도 된다)
pub fn sum_for(sums: &str, name: &str) -> Option<[u8; 32]> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.trim().split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| from_hex(hash)?.try_into().ok())?
    })
}

/// `SHA256SUMS`의 서명(16진수 64바이트)을 공개 키로 확인한다
pub fn verify_sums(sums: &[u8], sig_hex: &str, public_key: &[u8; 32]) -> bool {
    let Some(sig) = from_hex(sig_hex) else { return false };
    signature::UnparsedPublicKey::new(&signature::ED25519, public_key).verify(sums, &sig).is_ok()
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let d = digest::digest(&digest::SHA256, data);
    d.as_ref().try_into().expect("SHA-256은 32바이트")
}

/// 설치 파일을 받아 검증하고 `dir`에 쓴다. 검증에 실패하면 아무것도 쓰지 않는다
pub fn download_verified(
    rel: &Release,
    kind: InstallerKind,
    dir: &Path,
    public_key: &[u8; 32],
) -> Result<PathBuf, String> {
    let asset = rel.asset(kind).ok_or("이 OS용 설치 파일이 릴리스에 없습니다")?;
    let sums_a = rel.named("SHA256SUMS").ok_or("릴리스에 SHA256SUMS가 없습니다")?;
    let sig_a = rel.named("SHA256SUMS.sig").ok_or("릴리스에 서명(SHA256SUMS.sig)이 없습니다")?;
    let t = Duration::from_secs(60);
    let sums = eve_net::get_bytes(&sums_a.url, t, 1024 * 1024).map_err(|e| e.to_string())?;
    let sig = eve_net::get_bytes(&sig_a.url, t, 4096).map_err(|e| e.to_string())?;
    if !verify_sums(&sums, &String::from_utf8_lossy(&sig), public_key) {
        return Err("업데이트 서명이 맞지 않습니다. 설치하지 않았습니다".into());
    }
    let want = sum_for(&String::from_utf8_lossy(&sums), &asset.name).ok_or("SHA256SUMS에 이 파일이 없습니다")?;
    let data = eve_net::get_bytes(&asset.url, Duration::from_secs(120), MAX_ASSET).map_err(|e| e.to_string())?;
    if sha256(&data) != want {
        return Err("받은 파일이 목록과 다릅니다(SHA-256). 설치하지 않았습니다".into());
    }
    // 파일 이름에 경로가 섞여 있으면 거절 (릴리스 정보는 밖에서 온 것)
    if asset.name.contains(['/', '\\']) || asset.name.starts_with('.') {
        return Err("설치 파일 이름이 이상합니다".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(&asset.name);
    std::fs::write(&path, &data).map_err(|e| format!("파일 쓰기: {e}"))?;
    Ok(path)
}

/// 설치를 시작한다. Windows는 설치 프로그램을 조용히 실행한다(끝나면 Eve를 다시 켠다) — 부른 쪽은 바로 Eve를 끈다
pub fn launch(path: &Path, kind: InstallerKind) -> Result<(), String> {
    let r = match kind {
        InstallerKind::WindowsSetup => std::process::Command::new(path)
            .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
            .spawn(),
        InstallerKind::MacDmg => std::process::Command::new("open").arg(path).spawn(),
    };
    r.map(|_| ()).map_err(|e| format!("설치를 시작하지 못했습니다: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::json;

    #[test]
    fn versions_compare() {
        assert_eq!(Version::parse("v0.2.0"), Some(Version(0, 2, 0)));
        assert_eq!(Version::parse("1.2"), Some(Version(1, 2, 0)));
        assert_eq!(Version::parse("1.2.3-beta.1"), Some(Version(1, 2, 3)));
        assert!(Version::parse("abc").is_none());
        assert!(Version(0, 10, 0) > Version(0, 9, 9));
        assert_eq!(Version::current(), Version::parse(env!("CARGO_PKG_VERSION")).unwrap());
    }

    fn release_json(tag: &str) -> Value {
        json!({
            "tag_name": tag, "html_url": "https://github.com/mugummy/eve/releases/tag/v0.2.0",
            "body": "## 바뀐 점\n- 탭이 더 빨라졌습니다\n- 기타",
            "draft": false, "prerelease": false,
            "assets": [
                {"name": "Eve-0.2.0-windows-x64-setup.exe", "browser_download_url": "https://x/setup.exe"},
                {"name": "Eve-0.2.0-macos-arm64.dmg", "browser_download_url": "https://x/a.dmg"},
                {"name": "SHA256SUMS", "browser_download_url": "https://x/SHA256SUMS"}
            ]
        })
    }

    #[test]
    fn release_parsing_and_assets() {
        let r = parse_release(&release_json("v0.2.0")).unwrap();
        assert_eq!(r.version, Version(0, 2, 0));
        assert_eq!(r.summary(), "바뀐 점");
        assert_eq!(r.asset(InstallerKind::WindowsSetup).unwrap().url, "https://x/setup.exe");
        assert_eq!(r.asset(InstallerKind::MacDmg).unwrap().name, "Eve-0.2.0-macos-arm64.dmg");
        let mut draft = release_json("v0.2.0");
        draft["prerelease"] = json!(true);
        assert!(parse_release(&draft).is_none());
    }

    #[test]
    fn sums_and_signature() {
        let rng = aws_lc_rs::rand::SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pk: [u8; 32] = kp.public_key().as_ref().try_into().unwrap();
        let file = b"installer bytes";
        let sums = format!("{}  Eve-0.2.0-windows-x64-setup.exe\n{}  other\n", to_hex(&sha256(file)), to_hex(&[0; 32]));
        let sig = to_hex(kp.sign(sums.as_bytes()).as_ref());
        assert!(verify_sums(sums.as_bytes(), &sig, &pk));
        // 목록을 한 글자라도 바꾸면 서명이 안 맞는다
        let tampered = sums.replace("other", "evil!");
        assert!(!verify_sums(tampered.as_bytes(), &sig, &pk));
        assert!(!verify_sums(sums.as_bytes(), "zz", &pk));
        assert_eq!(sum_for(&sums, "Eve-0.2.0-windows-x64-setup.exe"), Some(sha256(file)));
        assert_eq!(sum_for("abcd *x.dmg", "x.dmg"), None, "길이가 틀린 해시는 무시");
        assert_eq!(sum_for(&sums, "nope"), None);
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(from_hex(&to_hex(&[0, 1, 254, 255])).unwrap(), vec![0, 1, 254, 255]);
        assert!(from_hex("abc").is_none());
        assert!(from_hex("zz").is_none());
    }

    /// 흉내 GitHub 서버: 릴리스 JSON → 새 버전 알림, 404 → 조용히 없음
    #[test]
    fn check_against_mock_server() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        let serve = |status: &'static str, body: String| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = l.local_addr().unwrap();
            let h = std::thread::spawn(move || {
                let (s, _) = l.accept().unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut s = s;
                let _ = write!(s, "HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n{body}", body.len());
            });
            (format!("http://{addr}/releases/latest"), h)
        };
        let (url, h) = serve("200 OK", release_json("v9.0.0").to_string());
        let r = check(&url, Version(0, 1, 0)).unwrap().unwrap();
        assert_eq!(r.version, Version(9, 0, 0));
        h.join().unwrap();
        let (url, h) = serve("200 OK", release_json("v0.1.0").to_string());
        assert_eq!(check(&url, Version(0, 1, 0)).unwrap(), None, "같은 버전이면 알리지 않음");
        h.join().unwrap();
        let (url, h) = serve("404 Not Found", "{}".into());
        assert_eq!(check(&url, Version(0, 1, 0)).unwrap(), None);
        h.join().unwrap();
    }
}
