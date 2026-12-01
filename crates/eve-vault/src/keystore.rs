//! 보관함 키를 OS에 맡긴다.
//!
//! | OS | 방법 |
//! |---|---|
//! | Windows | DPAPI `CryptProtectData`로 감싼 키를 `vault.key`에 (그 Windows 사용자만 풀 수 있다) |
//! | macOS | 키체인의 일반 암호 항목 (서비스 "Eve Browser", 계정 "vault-key:<프로필 경로>") |
//! | 그 밖 | `vault.key` 파일 (권한 600) |

use std::path::Path;

fn new_key() -> Result<[u8; 32], String> {
    let mut k = [0u8; 32];
    aws_lc_rs::rand::fill(&mut k).map_err(|_| "난수를 만들 수 없습니다".to_string())?;
    Ok(k)
}

fn to_key(bytes: &[u8]) -> Result<[u8; 32], String> {
    bytes.try_into().map_err(|_| "키 길이가 다릅니다".to_string())
}

#[cfg(windows)]
pub fn load_or_create(dir: &Path) -> Result<[u8; 32], String> {
    let path = dir.join("vault.key");
    if let Ok(wrapped) = std::fs::read(&path) {
        return to_key(&dpapi(&wrapped, false)?);
    }
    let key = new_key()?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(&path, dpapi(&key, true)?).map_err(|e| e.to_string())?;
    Ok(key)
}

#[cfg(windows)]
fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::{HLOCAL, LocalFree};
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: 입력 버퍼는 이 함수 동안 살아 있고, 출력은 LocalFree로 해제한다
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 || out.pbData.is_null() {
            return Err("DPAPI 실패".into());
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as HLOCAL);
        Ok(v)
    }
}

#[cfg(target_os = "macos")]
pub fn load_or_create(dir: &Path) -> Result<[u8; 32], String> {
    use security_framework::passwords::{get_generic_password, set_generic_password};
    const SERVICE: &str = "Eve Browser";
    let account = format!("vault-key:{}", dir.display());
    if let Ok(bytes) = get_generic_password(SERVICE, &account) {
        return to_key(&bytes);
    }
    let key = new_key()?;
    set_generic_password(SERVICE, &account, &key).map_err(|e| format!("키체인: {e}"))?;
    Ok(key)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn load_or_create(dir: &Path) -> Result<[u8; 32], String> {
    let path = dir.join("vault.key");
    if let Ok(bytes) = std::fs::read(&path) {
        return to_key(&bytes);
    }
    let key = new_key()?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| e.to_string())?;
        f.write_all(&key).map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    std::fs::write(&path, key).map_err(|e| e.to_string())?;
    Ok(key)
}
