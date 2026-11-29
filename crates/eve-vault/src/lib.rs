//! Eve 비밀번호 보관함 (`docs/plan.md` 5장).
//!
//! - 저장 파일 `vault.bin` = 머리 `EVV1` + nonce 12바이트 + AES-256-GCM 암호문(+태그)
//! - 암호화 키(32바이트)는 OS가 보호한다: Windows는 DPAPI(로그인한 사용자만 풀 수 있음),
//!   macOS는 키체인. 그 밖의 OS는 권한 600 파일 (Eve의 대상 OS가 아님)
//! - 비밀번호는 메모리에서만 풀린 채로 있고, 디스크에는 늘 암호화된 채로 쓴다
//! - 키를 잃으면(다른 PC로 파일만 옮기는 등) 열 수 없다. 이때 보관함은 비어 보이며 기존 파일은 `.bak`으로 남긴다

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};

mod keystore;

const MAGIC: &[u8; 4] = b"EVV1";
const AAD: &[u8] = b"eve-vault-v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// `https://example.com` 처럼 스킴·호스트·(포트)까지
    pub origin: String,
    pub username: String,
    pub password: String,
    /// 마지막으로 저장한 시각 (유닉스 초)
    pub updated: u64,
}

pub struct Vault {
    key: [u8; 32],
    path: PathBuf,
    entries: Vec<Entry>,
    /// 로그인이 아닌 비밀 값 (AI API 키 등). 비밀번호 목록에는 보이지 않는다
    secrets: Vec<Entry>,
}

/// 파일 안에서 비밀 값을 로그인과 구분하는 출처 머리
const SECRET: &str = "eve-secret:";

#[derive(Debug)]
pub enum VaultError {
    Key(String),
    Io(std::io::Error),
    Crypto,
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::Key(e) => write!(f, "보관함 키: {e}"),
            VaultError::Io(e) => write!(f, "보관함 파일: {e}"),
            VaultError::Crypto => write!(f, "보관함을 풀 수 없습니다 (키가 다르거나 파일이 손상됨)"),
        }
    }
}

impl std::error::Error for VaultError {}

/// 페이지 주소 → 보관함에 쓰는 출처 (`https://host[:port]`)
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "https" && scheme != "http" {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?;
    (!host.is_empty()).then(|| format!("{scheme}://{}", host.to_ascii_lowercase()))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Vault {
    /// 프로필 폴더의 보관함을 연다 (없으면 새로 만든다)
    pub fn open(dir: &Path) -> Result<Vault, VaultError> {
        let key = keystore::load_or_create(dir).map_err(VaultError::Key)?;
        Vault::open_with_key(dir, key)
    }

    /// 키를 직접 주고 연다 (시험용)
    pub fn open_with_key(dir: &Path, key: [u8; 32]) -> Result<Vault, VaultError> {
        let path = dir.join("vault.bin");
        let all = match std::fs::read(&path) {
            Ok(bytes) => match decrypt(&key, &bytes) {
                Some(text) => parse(&text),
                None => {
                    // 풀 수 없으면 지우지 말고 옆에 남겨 둔다
                    let _ = std::fs::rename(&path, dir.join("vault.bin.bak"));
                    Vec::new()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(VaultError::Io(e)),
        };
        let (secrets, entries) = all.into_iter().partition(|e| e.origin.starts_with(SECRET));
        Ok(Vault { key, path, entries, secrets })
    }

    /// 이름으로 저장한 비밀 값
    pub fn secret(&self, name: &str) -> Option<&str> {
        let origin = format!("{SECRET}{name}");
        self.secrets.iter().find(|e| e.origin == origin).map(|e| e.password.as_str())
    }

    /// 비밀 값을 저장한다 (빈 값이면 지운다). 바로 파일에 쓴다
    pub fn set_secret(&mut self, name: &str, value: &str) -> Result<(), VaultError> {
        let origin = format!("{SECRET}{name}");
        self.secrets.retain(|e| e.origin != origin);
        if !value.is_empty() {
            self.secrets.push(Entry { origin, username: String::new(), password: value.into(), updated: now() });
        }
        self.write()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// 이 출처에 저장된 로그인
    pub fn find(&self, origin: &str) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.origin == origin).collect()
    }

    /// 같은 출처·아이디가 있으면 비밀번호를 바꾸고, 없으면 더한다. 바로 파일에 쓴다
    pub fn save(&mut self, origin: &str, username: &str, password: &str) -> Result<(), VaultError> {
        match self.entries.iter_mut().find(|e| e.origin == origin && e.username == username) {
            Some(e) => {
                e.password = password.to_string();
                e.updated = now();
            }
            None => self.entries.push(Entry {
                origin: origin.into(),
                username: username.into(),
                password: password.into(),
                updated: now(),
            }),
        }
        self.write()
    }

    /// 이미 같은 값으로 저장되어 있는가 (저장 제안을 다시 띄우지 않으려고)
    pub fn has(&self, origin: &str, username: &str, password: &str) -> bool {
        self.entries.iter().any(|e| e.origin == origin && e.username == username && e.password == password)
    }

    pub fn remove(&mut self, index: usize) -> Result<(), VaultError> {
        if index < self.entries.len() {
            self.entries.remove(index);
            self.write()?;
        }
        Ok(())
    }

    fn write(&self) -> Result<(), VaultError> {
        let all: Vec<Entry> = self.entries.iter().chain(&self.secrets).cloned().collect();
        let bytes = encrypt(&self.key, serialize(&all).as_bytes()).ok_or(VaultError::Crypto)?;
        if let Some(p) = self.path.parent() {
            std::fs::create_dir_all(p).map_err(VaultError::Io)?;
        }
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, bytes).map_err(VaultError::Io)?;
        std::fs::rename(&tmp, &self.path).map_err(VaultError::Io)
    }
}

/// 강력한 비밀번호를 만든다: 대문자·소문자·숫자·기호를 하나 이상 포함하고, 헷갈리는 글자(0 O l 1 I)는 뺀다
pub fn generate_password(len: usize) -> String {
    const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    const DIGIT: &[u8] = b"23456789";
    const SYMBOL: &[u8] = b"!@#$%^&*-_=+?";
    let len = len.clamp(8, 64);
    let sets = [UPPER, LOWER, DIGIT, SYMBOL];
    let all: Vec<u8> = sets.concat();
    // 치우침 없는 난수 고르기 (거절 표본)
    let pick = |set: &[u8]| -> u8 {
        loop {
            let mut b = [0u8; 1];
            if aws_lc_rs::rand::fill(&mut b).is_err() {
                continue;
            }
            let limit = 256 - (256 % set.len());
            if (b[0] as usize) < limit {
                return set[b[0] as usize % set.len()];
            }
        }
    };
    let mut out: Vec<u8> = sets.iter().map(|s| pick(s)).collect();
    while out.len() < len {
        out.push(pick(&all));
    }
    // 섞기 (Fisher–Yates)
    for i in (1..out.len()).rev() {
        let j = loop {
            let mut b = [0u8; 1];
            if aws_lc_rs::rand::fill(&mut b).is_ok() {
                let n = i + 1;
                if (b[0] as usize) < 256 - (256 % n) {
                    break b[0] as usize % n;
                }
            }
        };
        out.swap(i, j);
    }
    String::from_utf8(out).unwrap_or_default()
}

fn encrypt(key: &[u8; 32], plain: &[u8]) -> Option<Vec<u8>> {
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?);
    let mut nonce = [0u8; 12];
    aws_lc_rs::rand::fill(&mut nonce).ok()?;
    let mut buf = plain.to_vec();
    k.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(AAD), &mut buf).ok()?;
    let mut out = Vec::with_capacity(4 + 12 + buf.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&buf);
    Some(out)
}

fn decrypt(key: &[u8; 32], data: &[u8]) -> Option<String> {
    if data.len() < 4 + 12 + 16 || &data[..4] != MAGIC {
        return None;
    }
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?);
    let nonce: [u8; 12] = data[4..16].try_into().ok()?;
    let mut buf = data[16..].to_vec();
    let plain = k.open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(AAD), &mut buf).ok()?;
    String::from_utf8(plain.to_vec()).ok()
}

/// 줄마다 `출처<탭>아이디<탭>비밀번호<탭>시각`. 탭·줄바꿈·역슬래시는 이스케이프
fn serialize(entries: &[Entry]) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r");
    entries
        .iter()
        .map(|e| format!("{}\t{}\t{}\t{}\n", esc(&e.origin), esc(&e.username), esc(&e.password), e.updated))
        .collect()
}

fn unesc(s: &str) -> String {
    let mut o = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('t') => o.push('\t'),
                Some('n') => o.push('\n'),
                Some('r') => o.push('\r'),
                Some(x) => o.push(x),
                None => {}
            }
        } else {
            o.push(c);
        }
    }
    o
}

fn parse(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split('\t').collect();
            let [o, u, pw, t] = p[..] else { return None };
            Some(Entry { origin: unesc(o), username: unesc(u), password: unesc(pw), updated: t.parse().unwrap_or(0) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_kept_apart_from_logins() {
        let d = dir("secret");
        let key = [9u8; 32];
        let mut v = Vault::open_with_key(&d, key).unwrap();
        v.save("https://a.com", "me", "pw").unwrap();
        v.set_secret("ai/claude", "sk-ant-123").unwrap();
        let v = Vault::open_with_key(&d, key).unwrap();
        assert_eq!(v.entries().len(), 1);
        assert_eq!(v.secret("ai/claude"), Some("sk-ant-123"));
        assert_eq!(v.secret("ai/openai"), None);
        let mut v = v;
        v.set_secret("ai/claude", "").unwrap();
        let v = Vault::open_with_key(&d, key).unwrap();
        assert_eq!(v.secret("ai/claude"), None);
        assert_eq!(v.entries().len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("eve-vault-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn generated_passwords() {
        let a = generate_password(16);
        let b = generate_password(16);
        assert_eq!(a.len(), 16);
        assert_ne!(a, b);
        assert!(a.chars().any(|c| c.is_ascii_uppercase()) && a.chars().any(|c| c.is_ascii_lowercase()));
        assert!(a.chars().any(|c| c.is_ascii_digit()) && a.chars().any(|c| !c.is_ascii_alphanumeric()));
        assert!(!a.contains(['0', 'O', 'l', '1', 'I']));
        assert_eq!(generate_password(3).len(), 8, "너무 짧으면 8자");
    }

    #[test]
    fn origins() {
        assert_eq!(origin_of("https://Login.Example.com:8443/a?b").as_deref(), Some("https://login.example.com:8443"));
        assert_eq!(origin_of("http://u:p@site.test/"), Some("http://site.test".into()));
        assert_eq!(origin_of("file:///x"), None);
        assert_eq!(origin_of("about:blank"), None);
    }

    #[test]
    fn save_reopen_and_tamper() {
        let d = dir("roundtrip");
        let key = [7u8; 32];
        let mut v = Vault::open_with_key(&d, key).unwrap();
        v.save("https://a.test", "me@a.test", "p\tw\nd\\x").unwrap();
        v.save("https://b.test", "bob", "1234").unwrap();
        v.save("https://a.test", "me@a.test", "new-pass").unwrap();
        assert_eq!(v.entries().len(), 2, "같은 출처·아이디는 바꾼다");
        assert!(v.has("https://a.test", "me@a.test", "new-pass"));

        let raw = std::fs::read(d.join("vault.bin")).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("new-pass"), "디스크에는 암호문만");

        let v2 = Vault::open_with_key(&d, key).unwrap();
        assert_eq!(v2.find("https://a.test")[0].password, "new-pass");
        assert_eq!(v2.find("https://b.test")[0].username, "bob");

        // 다른 키로 열면 비어 보이고 원래 파일은 .bak으로 남는다
        let v3 = Vault::open_with_key(&d, [9u8; 32]).unwrap();
        assert!(v3.entries().is_empty());
        assert!(d.join("vault.bin.bak").exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn special_characters_survive() {
        let e =
            vec![Entry { origin: "https://x".into(), username: "a\tb".into(), password: "\\n\n".into(), updated: 5 }];
        assert_eq!(parse(&serialize(&e)), e);
    }

    #[test]
    fn keystore_round_trip() {
        let d = dir("keystore");
        let k1 = keystore::load_or_create(&d).expect("키 만들기");
        let k2 = keystore::load_or_create(&d).expect("키 읽기");
        assert_eq!(k1, k2);
        assert_ne!(k1, [0u8; 32]);
        let _ = std::fs::remove_dir_all(d);
    }
}
